//! The MCP server (docs/spec/actions.md 12), behind the cargo feature `mcp`.
//!
//! An agent reaches Oxleaf's actions and reads as MCP tools: over streamable HTTP at `/mcp` on
//! the admin origin with an agent token as the bearer, and over standard input and output through
//! `oxleaf:mcp`. Both serve the same `McpServer`.
//!
//! - `server`: `McpServer`, the one type that implements `rmcp`'s server handler (12.1, 12.3). It
//!   holds the two registries and the dispatcher, and per request the framework context it runs
//!   the request in (12.7).
//! - `tools`: the tool set of a principal and the tool definitions (12.5), computed from the
//!   registries for every `tools/list` and `tools/call`.
//! - `call`: calling a tool (12.6): the dispatch or the read, and the result shapes.
//! - `http`: the endpoint `/mcp` (12.2): the one `rmcp` streamable HTTP service built at boot and
//!   the bridge handler that hands it each request.
//! - [`AgentTokenAuth`]: the route middleware that turns `Authorization: Bearer <secret>` into a
//!   principal, or answers 401 (12.4).
//! - `limits`: the body limit, the origin check and the rate limit of `/mcp`, and the time limit
//!   of one call (12.8 to 12.10).
//! - `stdio`: the command `oxleaf:mcp`, which serves the same `McpServer` over standard input and
//!   output as the agent token of `OXLEAF_TOKEN` (12.11).
//!
//! No `rmcp` type appears in a public signature: the public surface of this module is
//! [`AgentTokenAuth`] alone. `OxleafServiceProvider` registers the endpoint and the command
//! (starter-hosting.md 3.1), and without the feature `mcp` neither this module nor `rmcp` is
//! compiled.

mod auth;
mod call;
mod http;
mod limits;
mod server;
mod stdio;
mod tools;

use std::sync::Arc;

use laravel::container::Registrar;

pub use self::auth::AgentTokenAuth;
pub(crate) use self::http::McpHttp;
pub(crate) use self::limits::RateLimiter;
pub(crate) use self::stdio::refuses_to_start;
use crate::install::OxleafConfig;

/// Registers the MCP server (actions.md 12): the route `/mcp` with its streamable HTTP service,
/// and the command `oxleaf:mcp`. `config` is the app's parsed environment; `limiter` holds the
/// app's rate-limit counters of `/mcp`.
pub(crate) fn register(app: &mut Registrar, config: &OxleafConfig, limiter: Arc<RateLimiter>) {
    http::register(app, config, limiter);
    app.commands().add::<stdio::McpCommand>();
}
