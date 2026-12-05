//! The limits of `/mcp` (docs/spec/actions.md 12.8 to 12.10): the stages 2, 3 and 5 of 12.2,
//! boot check 9 and the time limit of one `tools/list` or `tools/call`.
//!
//! - [`BodyLimit`], stage 2: a body over 2 MiB is answered 413 and never reaches `rmcp`. The
//!   route also carries the framework's `LimitBody` of the same size, which answers a
//!   `Content-Length` over it as soon as the request is routed, but holds a body without one to
//!   the limit only around the handler, after the route's middleware; stage 2 reads that body
//!   through a `Limited` of its own and answers the limit's read error 413, as the framework's
//!   own body reading does.
//! - [`OriginCheck`], stage 3: a request without `Origin` passes; one with `Origin` passes only
//!   when it is the admin origin or one of `OXLEAF_MCP_ALLOWED_ORIGINS`; anything else, `null`
//!   included, is answered 403 with kind `permission_denied`. No CORS headers are added.
//! - [`RateLimit`], stage 5: per agent token, `OXLEAF_MCP_RATE_LIMIT` requests per 60 seconds,
//!   counted by `laravel::rate_limit` (a token bucket in the app's default cache store, on the
//!   framework clock); over the limit, 429 with `Retry-After` and kind `rate_limited`, and nothing
//!   is dispatched. [`check_cache_store`] is boot check 9: it refuses the `discard` store, which
//!   would let every request past.
//! - The time limit (`OXLEAF_MCP_TIMEOUT_MS`, real time) is applied by `McpServer` around every
//!   `tools/list` and `tools/call`, over HTTP and over stdio; [`backstop`] is the route's
//!   framework timeout, five seconds above it.

use std::error::Error as StdError;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::LengthLimitError;
use laravel::axum;
use laravel::axum::body::{Body, Bytes};
use laravel::config::cache::{Cache, StoreConfig};
use laravel::http::{Middleware, Next, Request, Response, header};
use laravel::rate_limit::{self, Limit};

use super::auth::McpPrincipal;
use crate::action::{Actor, Error, ErrorData, ErrorKind};
use crate::id::TokenId;
use crate::install::{OxleafConfig, error_response};

/// The largest request body: 2 MiB (12.8, TC-ACTIONS-10).
pub(crate) const BODY_LIMIT: usize = 2_097_152;

/// How far the route's framework timeout lies above the time limit (12.8).
const BACKSTOP_MARGIN: Duration = Duration::from_secs(5);

/// The time one `tools/list` or `tools/call` may take: `OXLEAF_MCP_TIMEOUT_MS` (12.8).
pub(crate) fn time_limit(config: &OxleafConfig) -> Duration {
    Duration::from_millis(config.mcp_timeout_ms)
}

/// The route's own framework timeout: five seconds above the time limit, as a backstop (12.8).
pub(crate) fn backstop(time_limit: Duration) -> Duration {
    time_limit.saturating_add(BACKSTOP_MARGIN)
}

/// The error of a call that hit the time limit: kind `unavailable` (12.8, actions.md 4.5).
pub(crate) fn timed_out(time_limit: Duration) -> Error {
    Error::new(
        ErrorKind::Unavailable,
        format!(
            "The call did not finish within the time limit of {} ms and was cancelled.",
            time_limit.as_millis()
        ),
        ErrorData::None,
    )
}

// --- Stage 2: the body limit ---------------------------------------------------------------------

/// Stage 2 of `/mcp` (12.2, 12.8): the body is read here, up to [`BODY_LIMIT`] bytes, and handed
/// on whole. A body over the limit is answered 413, as the framework answers one whose
/// `Content-Length` is over it, and the request goes no further.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct BodyLimit;

impl Middleware for BodyLimit {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let (parts, body) = request.into_http().into_parts();
        let bytes = read_limited(body, BODY_LIMIT).await?;
        let request = axum::http::Request::from_parts(parts, Body::from(bytes));
        Ok(next.run(Request::from_http(request)).await)
    }
}

/// The whole body, when it has at most `limit` bytes.
///
/// # Errors
///
/// 413 when the body has more than `limit` bytes, or the route's `LimitBody` stopped it; 400 when
/// it cannot be read.
async fn read_limited(body: Body, limit: usize) -> laravel::Result<Bytes> {
    axum::body::to_bytes(body, limit).await.map_err(|error| {
        if is_over_limit(&error) {
            too_large()
        } else {
            laravel::abort_with(400, "The request body cannot be read.")
        }
    })
}

/// Whether a body read failed on a length limit, wherever in the error's source chain the
/// `LengthLimitError` sits (the framework's own check is crate-private).
fn is_over_limit(error: &(dyn StdError + 'static)) -> bool {
    std::iter::successors(Some(error), |&error| error.source())
        .any(<dyn StdError>::is::<LengthLimitError>)
}

/// The answer to a body over the limit: the framework's own 413.
fn too_large() -> laravel::Error {
    laravel::abort_with(413, "The POST data is too large.")
}

// --- Stage 3: the origin check -------------------------------------------------------------------

/// Stage 3 of `/mcp` (12.2, 12.10, TC-ACTIONS-12): the `Origin` header.
///
/// A request without one passes (agents and command-line clients send none). A request with one
/// passes only when it is the admin origin or one of `OXLEAF_MCP_ALLOWED_ORIGINS`, compared in
/// the canonical form of an origin (multisite.md 2.3). Any other value, `null` included, is
/// answered 403 with `Error::to_json()` of kind `permission_denied`. No CORS headers are added,
/// whatever the answer.
#[derive(Clone, Debug)]
pub(crate) struct OriginCheck {
    /// The admin origin, then the allowed origins, each canonical.
    allowed: Arc<[String]>,
}

impl OriginCheck {
    /// The check of the site registry's admin origin, the one every other admin-origin rule
    /// enforces (multisite.md 2.3), and the allowed origins of the app's configuration.
    pub(crate) fn new(admin_origin: &str, config: &OxleafConfig) -> OriginCheck {
        let allowed: Vec<String> = std::iter::once(admin_origin.to_owned())
            .chain(config.mcp_allowed_origins.iter().cloned())
            .filter(|origin| !origin.is_empty())
            .collect();
        OriginCheck {
            allowed: allowed.into(),
        }
    }

    /// Whether a request with this `Origin` header value (`None`: no header) may go on. A value
    /// that is not visible ASCII is never an origin.
    fn allows(&self, origin: Option<&[u8]>) -> bool {
        let Some(origin) = origin else {
            return true;
        };
        let Ok(origin) = std::str::from_utf8(origin) else {
            return false;
        };
        match crate::site::parse_origin(origin, crate::site::PathRule::Forbidden) {
            Ok(Some(parsed)) => self.allowed.contains(&parsed.origin),
            // `null`, an empty value or anything that is no origin.
            Ok(None) | Err(_) => false,
        }
    }
}

impl Middleware for OriginCheck {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let origin = request
            .headers()
            .get(header::ORIGIN)
            .map(axum::http::HeaderValue::as_bytes);
        if self.allows(origin) {
            Ok(next.run(request).await)
        } else {
            Ok(error_response(&origin_denied()))
        }
    }
}

/// The error of a request whose `Origin` may not call `/mcp` (12.10).
fn origin_denied() -> Error {
    Error::new(
        ErrorKind::PermissionDenied,
        "The request's Origin may not call /mcp.",
        ErrorData::PermissionDenied {
            permission: None,
            site: None,
            reason: None,
        },
    )
}

// --- Stage 5: the rate limit ---------------------------------------------------------------------

/// Stage 5 of `/mcp` (12.2, 12.9, D-FIT-14): every request that `AgentTokenAuth` let through
/// takes one attempt from its token's bucket, whatever its method. Over the limit it is answered
/// 429 with `Retry-After` and `Error::to_json()` of kind `rate_limited`; when the cache store
/// fails, 503 with kind `unavailable`. Either way it is not dispatched.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RateLimit {
    /// `OXLEAF_MCP_RATE_LIMIT` requests per minute; `None` for 0, which is off.
    limit: Option<Limit>,
}

impl RateLimit {
    /// The stage for `OXLEAF_MCP_RATE_LIMIT` requests per minute.
    pub(crate) fn per_minute(requests: u32) -> RateLimit {
        // A `Limit` of 0 panics, so 0 means no limiter at all...
        RateLimit {
            limit: (requests > 0).then(|| Limit::per_minute(requests)),
        }
    }
}

impl Middleware for RateLimit {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(limit) = self.limit else {
            return Ok(next.run(request).await);
        };
        // `AgentTokenAuth` runs before this stage and puts the principal of every request it
        // lets through into the request.
        let Some(Actor::Token { token, .. }) = request
            .extension::<McpPrincipal>()
            .map(|principal| *principal.0.actor())
        else {
            return Ok(error_response(&Error::internal()));
        };
        match rate_limit::attempt(&bucket_key(token), limit).await {
            Ok(Ok(_quota)) => Ok(next.run(request).await),
            Ok(Err(over)) => Ok(rate_limited(whole_seconds_up(*over.retry_after()))),
            Err(cause) => {
                laravel::report(laravel::Error::msg(format!(
                    "oxleaf: the /mcp rate limit could not be counted: {cause:#}"
                )));
                Ok(error_response(&cache_unavailable()))
            }
        }
    }
}

/// The key of a token's bucket (12.9).
fn bucket_key(token: TokenId) -> String {
    format!("oxleaf:mcp:{token}")
}

/// The whole seconds of `duration`, rounded up, and at least 1 (12.9).
fn whole_seconds_up(duration: Duration) -> u32 {
    u32::try_from(duration.as_nanos().div_ceil(1_000_000_000))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// The answer to a request over the limit (12.9, actions.md 4.5): 429, `Retry-After` and the
/// same number as `retry_after_seconds`.
fn rate_limited(seconds: u32) -> Response {
    let error = Error::new(
        ErrorKind::RateLimited,
        format!("Too many requests for this agent token; retry after {seconds} seconds."),
        ErrorData::RateLimited {
            retry_after_seconds: seconds,
        },
    );
    error_response(&error).with_header(header::RETRY_AFTER, seconds.to_string())
}

/// The error of a request whose attempt the cache store could not count (12.9): the limit never
/// fails open.
fn cache_unavailable() -> Error {
    Error::new(
        ErrorKind::Unavailable,
        "The rate limit could not be checked; try again.",
        ErrorData::None,
    )
}

/// Boot check 9 (docs/spec/starter-hosting.md 3.2, actions.md 12.9): with the limit on, the
/// app's default cache store must keep values, because the `discard` store would let every
/// request past. It reads the store's configuration, never the store.
///
/// # Errors
///
/// The message of the boot when the default store uses the `discard` driver while
/// `requests_per_minute` (`OXLEAF_MCP_RATE_LIMIT`) is above 0.
pub(crate) fn check_cache_store(cache: &Cache, requests_per_minute: u32) -> laravel::Result<()> {
    if requests_per_minute == 0 {
        return Ok(());
    }
    match cache.stores.get(&cache.default) {
        Some(StoreConfig::Discard) => Err(laravel::Error::msg(format!(
            "oxleaf: OXLEAF_MCP_RATE_LIMIT is above 0, but the default cache store `{}` keeps \
             nothing; set CACHE_STORE to a store that keeps values, such as database or redis, \
             or set OXLEAF_MCP_RATE_LIMIT=0",
            cache.default
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin_check(allowed: &[&str]) -> OriginCheck {
        OriginCheck {
            allowed: allowed.iter().map(|origin| (*origin).to_owned()).collect(),
        }
    }

    fn cache_on(store: &str) -> Cache {
        Cache {
            default: store.to_owned(),
            ..Cache::default()
        }
    }

    #[test]
    fn retry_after_is_the_whole_seconds_rounded_up_and_at_least_1() {
        assert_eq!(whole_seconds_up(Duration::ZERO), 1);
        assert_eq!(whole_seconds_up(Duration::from_nanos(1)), 1);
        assert_eq!(whole_seconds_up(Duration::from_millis(100)), 1);
        assert_eq!(whole_seconds_up(Duration::from_secs(20)), 20);
        assert_eq!(whole_seconds_up(Duration::new(20, 1)), 21);
        assert_eq!(whole_seconds_up(Duration::from_secs(60)), 60);
        assert_eq!(whole_seconds_up(Duration::MAX), u32::MAX);
    }

    #[test]
    fn every_token_has_a_bucket_of_its_own() {
        let (first, second) = (TokenId::new(), TokenId::new());

        assert_eq!(bucket_key(first), format!("oxleaf:mcp:{first}"));
        assert_ne!(bucket_key(first), bucket_key(second));
    }

    #[test]
    fn a_rate_limit_of_0_has_no_limiter() {
        assert_eq!(RateLimit::per_minute(0).limit, None);
        assert_eq!(
            RateLimit::per_minute(600).limit,
            Some(Limit::per_minute(600))
        );
    }

    #[test]
    fn boot_check_9_refuses_the_discard_store_only_while_the_limit_is_on() {
        let refused = check_cache_store(&cache_on("discard"), 3).expect_err("discard with a limit");
        let message = refused.to_string();

        assert!(message.starts_with("oxleaf: "), "{message}");
        assert!(message.contains("CACHE_STORE"), "{message}");
        assert!(message.contains("`discard`"), "{message}");
        assert!(check_cache_store(&cache_on("discard"), 0).is_ok());
        for store in ["memory", "database", "redis", "failover"] {
            assert!(check_cache_store(&cache_on(store), 3).is_ok(), "{store}");
        }
    }

    #[test]
    fn the_origin_check_passes_no_origin_the_admin_origin_and_the_allowed_ones() {
        let check = origin_check(&["http://localhost:8000", "https://agent.example"]);
        let allows = |origin: &str| check.allows(Some(origin.as_bytes()));

        assert!(check.allows(None));
        assert!(allows("http://localhost:8000"));
        assert!(allows("HTTP://LOCALHOST:8000/"));
        assert!(allows("https://agent.example"));
        assert!(allows("https://agent.example:443"));
        assert!(!allows("null"));
        assert!(!allows(""));
        assert!(!allows("https://evil.example"));
        assert!(!allows("http://localhost:8001"));
        assert!(!allows("https://localhost:8000"));
        assert!(!allows("http://agent.example"));
        assert!(!allows("https://agent.example/path"));
        assert!(!check.allows(Some(b"https://agent.example\xff")));
    }

    /// The admin entry is the site registry's admin origin, as for every other admin-origin rule,
    /// whatever the section holds: an app that sets the whole section (its admin origin then
    /// empty) changes nothing about it.
    #[test]
    fn the_origin_check_takes_the_admin_origin_it_is_given() {
        let config = OxleafConfig {
            mcp_allowed_origins: vec!["https://agent.example".to_owned()],
            ..OxleafConfig::default()
        };

        let check = OriginCheck::new("http://localhost:8000", &config);

        assert_eq!(
            &*check.allowed,
            ["http://localhost:8000", "https://agent.example"]
        );
        assert_eq!(
            &*OriginCheck::new("", &config).allowed,
            ["https://agent.example"]
        );
    }

    #[test]
    fn the_backstop_is_five_seconds_above_the_time_limit() {
        assert_eq!(
            backstop(Duration::from_millis(30_000)),
            Duration::from_millis(35_000)
        );
        assert_eq!(
            backstop(Duration::from_millis(100)),
            Duration::from_millis(5_100)
        );
        assert_eq!(backstop(Duration::MAX), Duration::MAX);
    }

    #[test]
    fn a_timed_out_call_is_unavailable() {
        let error = timed_out(Duration::from_millis(100));

        assert_eq!(error.kind, ErrorKind::Unavailable);
        assert_eq!(error.to_json()["error"]["kind"], "unavailable");
        assert!(error.message.contains("100 ms"), "{}", error.message);
    }

    #[laravel::test]
    async fn a_body_over_the_limit_is_too_large_and_one_at_the_limit_comes_back_whole() {
        let at_limit = vec![b'a'; 16];

        let read = read_limited(Body::from(at_limit.clone()), 16)
            .await
            .expect("at the limit");
        let over = read_limited(Body::from(vec![b'a'; 17]), 16).await;

        assert_eq!(read.as_ref(), at_limit.as_slice());
        let error = over.expect_err("over the limit");
        assert_eq!(laravel::Error::status(&error).as_u16(), 413);
    }

    /// A length error that arrives inside the body's own error, as from a body the framework
    /// already wrapped in `Limited`, is a 413 too, not a 400.
    #[laravel::test]
    async fn a_body_an_inner_limit_stopped_is_too_large() {
        let routed = Body::new(http_body_util::Limited::new(Body::from(vec![b'a'; 17]), 16));

        let error = read_limited(routed, 1024)
            .await
            .expect_err("over the inner limit");

        assert_eq!(laravel::Error::status(&error).as_u16(), 413);
    }
}
