//! The limits of `/mcp` (docs/spec/actions.md 12.8 to 12.10): the stages 2, 3 and 5 of 12.2 and
//! the time limit of one `tools/list` or `tools/call`.
//!
//! - [`BodyLimit`], stage 2: a body over 2 MiB is answered 413 and never reaches `rmcp`. The
//!   route also carries the framework's own body limit of the same size, which answers a
//!   `Content-Length` over it as soon as the request is routed ("Framework assumptions to
//!   verify" #3); a body sent without a length is held to the limit here, while it is read.
//! - [`OriginCheck`], stage 3: a request without `Origin` passes; one with `Origin` passes only
//!   when it is the admin origin or one of `OXLEAF_MCP_ALLOWED_ORIGINS`; anything else, `null`
//!   included, is answered 403 with kind `permission_denied`. No CORS headers are added.
//! - [`RateLimit`], stage 5: per agent token, `OXLEAF_MCP_RATE_LIMIT` requests per window of 60
//!   seconds on the app clock ([`RateLimiter`]); over the limit, 429 with `Retry-After` and kind
//!   `rate_limited`, and nothing is dispatched. The counters live in memory, one set per app; a
//!   test-mode reset empties them (docs/spec/harness.md 5.2 rule 4).
//! - The time limit (`OXLEAF_MCP_TIMEOUT_MS`, real time) is applied by `McpServer` around every
//!   `tools/list` and `tools/call`, over HTTP and over stdio; [`backstop`] is the route's
//!   framework timeout, five seconds above it.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use laravel::axum;
use laravel::axum::body::{Body, Bytes, HttpBody};
use laravel::http::{Middleware, Next, Request, Response, header};
use laravel::time::{SignedDuration, Timestamp};

use super::auth::{McpPrincipal, error_response};
use crate::action::{Actor, Error, ErrorData, ErrorKind};
use crate::id::TokenId;
use crate::install::OxleafConfig;

/// The largest request body: 2 MiB (12.8, TC-ACTIONS-10).
pub(crate) const BODY_LIMIT: usize = 2_097_152;

/// The length of a rate-limit window (12.9).
const WINDOW: SignedDuration = SignedDuration::from_secs(60);

/// How far the route's framework timeout lies above the time limit (12.8).
const BACKSTOP_MARGIN: Duration = Duration::from_secs(5);

/// From this many counters on, the counters of ended windows are dropped, so a long-running app
/// keeps only the tokens that are calling.
const PRUNE_AT: usize = 1024;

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
/// 413 when the body has more than `limit` bytes; 400 when it cannot be read.
async fn read_limited(mut body: Body, limit: usize) -> laravel::Result<Bytes> {
    let expected = usize::try_from(body.size_hint().lower()).unwrap_or(limit);
    let mut buffer = Vec::with_capacity(expected.min(limit));
    while let Some(frame) = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        let frame =
            frame.map_err(|_| laravel::abort_with(400, "The request body cannot be read."))?;
        let Ok(data) = frame.into_data() else {
            // Trailers carry no body bytes.
            continue;
        };
        if data.len() > limit.saturating_sub(buffer.len()) {
            return Err(too_large());
        }
        buffer.extend_from_slice(&data);
    }
    Ok(Bytes::from(buffer))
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
    /// The check of the app's configuration.
    pub(crate) fn new(config: &OxleafConfig) -> OriginCheck {
        let allowed: Vec<String> = std::iter::once(config.admin_origin.clone())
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

/// The rate-limit counters of one app (12.9, TC-ACTIONS-11): per agent token, the window it is
/// in and how many requests it made there. They live in memory only, so with several app
/// instances the effective limit is the limit times the number of instances.
#[derive(Default, Debug)]
pub(crate) struct RateLimiter {
    windows: Mutex<HashMap<TokenId, Window>>,
}

/// One token's window: when it started, and the requests counted in it.
#[derive(Clone, Copy, Debug)]
struct Window {
    start: Timestamp,
    count: u32,
}

impl Window {
    fn end(self) -> Timestamp {
        self.start + WINDOW
    }
}

impl RateLimiter {
    /// Counts a request of `token` at `now` against `limit` requests per window.
    ///
    /// A window starts with the token's first request after its previous window ended, and ends
    /// 60 seconds later. `limit` 0 switches the limit off: nothing is counted.
    ///
    /// # Errors
    ///
    /// When the token already made `limit` requests in its window: the seconds until the window
    /// ends, rounded up and at least 1. The request is not counted.
    pub(crate) fn hit(&self, token: TokenId, now: Timestamp, limit: u32) -> Result<(), u32> {
        if limit == 0 {
            return Ok(());
        }
        let mut windows = self.lock();
        if windows.len() >= PRUNE_AT {
            windows.retain(|_, window| now < window.end());
        }
        let window = windows.entry(token).or_insert(Window {
            start: now,
            count: 0,
        });
        if now >= window.end() {
            *window = Window {
                start: now,
                count: 0,
            };
        }
        if window.count < limit {
            window.count += 1;
            return Ok(());
        }
        Err(seconds_until(window.end(), now))
    }

    /// Empties every counter: a test-mode reset (docs/spec/harness.md 5.2 rule 4).
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<TokenId, Window>> {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The whole seconds from `now` until `end`, rounded up, and at least 1.
fn seconds_until(end: Timestamp, now: Timestamp) -> u32 {
    let millis = u64::try_from(end.duration_since(now).as_millis()).unwrap_or(0);
    u32::try_from(millis.div_ceil(1000))
        .unwrap_or(u32::MAX)
        .max(1)
}

/// Stage 5 of `/mcp` (12.2, 12.9): every request that `AgentTokenAuth` let through counts
/// against its token's window, whatever its method. Over the limit it is answered 429 with
/// `Retry-After` and `Error::to_json()` of kind `rate_limited`, and it is not dispatched.
#[derive(Clone, Debug)]
pub(crate) struct RateLimit {
    limiter: Arc<RateLimiter>,
    /// `OXLEAF_MCP_RATE_LIMIT`: requests per token per window; 0 is off.
    limit: u32,
}

impl RateLimit {
    pub(crate) fn new(limiter: Arc<RateLimiter>, config: &OxleafConfig) -> RateLimit {
        RateLimit {
            limiter,
            limit: config.mcp_rate_limit,
        }
    }
}

impl Middleware for RateLimit {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if self.limit == 0 {
            return Ok(next.run(request).await);
        }
        // `AgentTokenAuth` runs before this stage and puts the principal of every request it
        // lets through into the request.
        let Some(Actor::Token { token, .. }) = request
            .extension::<McpPrincipal>()
            .map(|principal| *principal.0.actor())
        else {
            return Ok(error_response(&Error::internal()));
        };
        match self.limiter.hit(token, crate::clock::now(), self.limit) {
            Ok(()) => Ok(next.run(request).await),
            Err(seconds) => Ok(rate_limited(seconds)),
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("an RFC 3339 time")
    }

    fn origin_check(allowed: &[&str]) -> OriginCheck {
        OriginCheck {
            allowed: allowed.iter().map(|origin| (*origin).to_owned()).collect(),
        }
    }

    #[test]
    fn a_token_gets_limit_requests_per_window_and_then_the_seconds_until_it_ends() {
        let limiter = RateLimiter::default();
        let token = TokenId::new();
        let start = at("2026-12-01T12:00:00Z");

        assert_eq!(limiter.hit(token, start, 3), Ok(()));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:00:10Z"), 3), Ok(()));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:00:20Z"), 3), Ok(()));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:00:20Z"), 3), Err(40));
        assert_eq!(
            limiter.hit(token, at("2026-12-01T12:00:59.001Z"), 3),
            Err(1)
        );
        assert_eq!(
            limiter.hit(token, at("2026-12-01T12:00:59.999Z"), 3),
            Err(1)
        );
        assert_eq!(limiter.hit(token, at("2026-12-01T12:00:00.5Z"), 3), Err(60));
        // The window ends 60 seconds after its first request; the next request starts a new one.
        assert_eq!(limiter.hit(token, at("2026-12-01T12:01:00Z"), 3), Ok(()));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:01:30Z"), 3), Ok(()));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:01:59Z"), 3), Ok(()));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:01:59Z"), 3), Err(1));
    }

    #[test]
    fn a_window_starts_with_the_first_request_after_the_previous_one_ended() {
        let limiter = RateLimiter::default();
        let token = TokenId::new();

        assert_eq!(limiter.hit(token, at("2026-12-01T12:00:00Z"), 1), Ok(()));
        // Long after the first window: the new window starts at 12:05:00, not at 12:05:00 minus
        // a whole number of windows.
        assert_eq!(limiter.hit(token, at("2026-12-01T12:05:00Z"), 1), Ok(()));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:05:59Z"), 1), Err(1));
        assert_eq!(limiter.hit(token, at("2026-12-01T12:06:00Z"), 1), Ok(()));
    }

    #[test]
    fn tokens_count_apart_zero_is_off_and_clear_empties_every_counter() {
        let limiter = RateLimiter::default();
        let (first, second) = (TokenId::new(), TokenId::new());
        let now = at("2026-12-01T12:00:00Z");

        assert_eq!(limiter.hit(first, now, 1), Ok(()));
        assert_eq!(limiter.hit(first, now, 1), Err(60));
        assert_eq!(limiter.hit(second, now, 1), Ok(()));
        for _ in 0..100 {
            assert_eq!(limiter.hit(first, now, 0), Ok(()));
        }
        limiter.clear();
        assert_eq!(limiter.hit(first, now, 1), Ok(()));
    }

    #[test]
    fn ended_windows_are_dropped_once_there_are_many_counters() {
        let limiter = RateLimiter::default();
        let start = at("2026-12-01T12:00:00Z");
        for _ in 0..PRUNE_AT {
            limiter
                .hit(TokenId::new(), start, 5)
                .expect("under the limit");
        }
        let calling = TokenId::new();

        limiter
            .hit(calling, at("2026-12-01T12:01:00Z"), 5)
            .expect("a new window");

        assert_eq!(limiter.lock().len(), 1);
        assert_eq!(limiter.hit(calling, at("2026-12-01T12:01:00Z"), 1), Err(60));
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
}
