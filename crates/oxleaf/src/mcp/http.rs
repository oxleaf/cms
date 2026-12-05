//! The endpoint `/mcp` (docs/spec/actions.md 12.2, 12.3, 12.10).
//!
//! The route is registered without a middleware group, so it has no session and no CSRF check,
//! for GET, POST and DELETE. A request passes these stages in order, and the first that rejects
//! it ends it:
//!
//! 1. `HostResolver`, the global middleware, and [`AdminOrigin`] on the route: on any host but the
//!    admin origin `/mcp` is an ordinary site path (multisite.md 3.6);
//! 2. the body limit of 2 MiB (12.8);
//! 3. the origin check (12.10);
//! 4. [`AgentTokenAuth`] (12.4);
//! 5. the rate limit (12.9);
//! 6. the bridge handler, which hands the raw request to `rmcp`'s streamable HTTP service and
//!    returns the response it produced; `rmcp` answers GET and DELETE with 405;
//! 7. [`McpServer`](super::server::McpServer): `tools/list`, `tools/call`, `server/discover`,
//!    `initialize`.
//!
//! The stages 2, 3 and 5 are in `limits`. The route also carries the framework's body limit of
//! 2 MiB, which answers a `Content-Length` over it once the request is routed, and the
//! framework's timeout, five seconds above the time limit of a call, as a backstop (12.8).
//!
//! The service is built once, at boot: no session manager and legacy session mode off, so both
//! protocol revisions are served statelessly and `Mcp-Session-Id` is never sent; JSON responses
//! only, so a notification is answered 202 and no event stream is opened; `rmcp`'s own host
//! allow-list off, because `HostResolver` checks the host; and `rmcp`'s body limit at the same
//! 2 MiB. An unsupported protocol version in a modern request is answered by `rmcp` with 400 and
//! the JSON-RPC error -32022, whose `data.supported` lists the two revisions.

use std::sync::Arc;

use laravel::axum;
use laravel::axum::http::Method;
use laravel::config::Section;
use laravel::container::{Inject, Registrar, singleton};
use laravel::http::Response;
use laravel::http::middleware::{LimitBody, Timeout};
use laravel::routing::Router;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use super::auth::AgentTokenAuth;
use super::limits::{self, BODY_LIMIT, BodyLimit, OriginCheck, RateLimit};
use super::server::{McpServer, Shared};
use crate::action::{ActionRegistry, Dispatcher, ReadRegistry};
use crate::install::OxleafConfig;
use crate::site::AdminOrigin;

/// The path of the endpoint (docs/spec/architecture.md 5.9).
pub(crate) const PATH: &str = "/mcp";

/// The response header of a session, which this server never sends (12.3).
const SESSION_HEADER: &str = "mcp-session-id";

/// The one streamable HTTP service of the app, built at boot: a singleton of the app's container.
pub(crate) struct McpHttp {
    service: StreamableHttpService<McpServer, NeverSessionManager>,
}

impl McpHttp {
    /// The service over the app's registries and dispatcher. It creates the handler object per
    /// request, in the request's task, where the handler captures the request's context.
    fn new(shared: Shared) -> McpHttp {
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .disable_allowed_hosts()
            .with_max_request_body_bytes(BODY_LIMIT);
        let service = StreamableHttpService::new(
            move || Ok(McpServer::new(shared.clone())),
            Arc::new(NeverSessionManager::default()),
            config,
        );
        McpHttp { service }
    }
}

/// The one streamable HTTP service of the app, over its registries and dispatcher, with the
/// time limit of one call from the app's configuration.
#[singleton]
async fn mcp_http(
    actions: Arc<ActionRegistry>,
    reads: Arc<ReadRegistry>,
    dispatcher: Arc<Dispatcher>,
    config: Section<OxleafConfig>,
) -> laravel::Result<McpHttp> {
    Ok(McpHttp::new(Shared {
        actions,
        reads,
        dispatcher,
        time_limit: limits::time_limit(&config),
    }))
}

/// Registers the route `/mcp` (starter-hosting.md 3.1): only with the cargo feature `mcp`, from
/// the `register` phase of a configured provider. Its stages read the app's configuration and,
/// like stage 1, the site registry's admin origin.
pub(crate) fn register(app: &mut Registrar, admin_origin: &str) {
    let config = app.config().section::<OxleafConfig>();
    let time_limit = limits::time_limit(config);
    let stages = Stages {
        origin: OriginCheck::new(admin_origin, config),
        rate: RateLimit::per_minute(config.mcp_rate_limit),
        timeout: Timeout::after(limits::backstop(time_limit)),
    };
    app.routing().routes(move |router| routes(router, stages));
}

/// The stages of the route that depend on the app's configuration.
struct Stages {
    origin: OriginCheck,
    rate: RateLimit,
    timeout: Timeout,
}

/// The route: GET, POST and DELETE on `/mcp`, without a middleware group, with the stages of
/// 12.2 as its middleware, in order. The framework's limits are no pipeline middleware: routing
/// reads them wherever they stand.
fn routes(router: &mut Router, stages: Stages) {
    router
        .on(&[Method::GET, Method::POST, Method::DELETE], PATH, bridge)
        .middleware((
            // The framework's limits of the route (12.8, "Framework assumptions to verify" #3):
            // a `Content-Length` over 2 MiB is answered 413 once the request is routed; the
            // bridge gets the time limit of a call plus five seconds.
            (LimitBody::bytes(BODY_LIMIT), stages.timeout),
            // Stage 1: the admin origin only (multisite.md 3.6).
            AdminOrigin,
            // Stage 2: the body limit, also for a body sent without a length (12.8).
            BodyLimit,
            // Stage 3: the origin check (12.10).
            stages.origin,
            // Stage 4: the agent token (12.4).
            AgentTokenAuth,
            // Stage 5: the rate limit, on the framework's rate limiter (12.9).
            stages.rate,
        ));
}

/// The bridge handler (12.2 stage 6): the raw request in, `rmcp`'s response out. The body
/// reaches `rmcp` as the client sent it, untouched by any input layer ("Framework assumptions
/// to verify" #1, #2).
async fn bridge(http: Inject<McpHttp>, request: axum::extract::Request) -> Response {
    let mut response = http
        .service
        .handle(request)
        .await
        .map(axum::body::Body::new);
    // Stateless in both eras: never a session identifier (12.3).
    response.headers_mut().remove(SESSION_HEADER);
    Response::from_http(response)
}
