//! The MCP server, behind the cargo feature `mcp`.
//!
//! An agent reaches Oxleaf's actions and reads as MCP tools: over streamable HTTP at `/mcp` on
//! the admin origin with an agent token as the bearer, and over standard input and output through
//! `oxleaf:mcp`. Both serve the same `McpServer`.
//!
//! - `server`: `McpServer`, the one type that implements `rmcp`'s server handler. It holds the two
//!   registries and the dispatcher, and per request the framework context it runs the request in.
//! - `tools`: the tool set of a principal and the tool definitions, computed from the registries
//!   for every `tools/list` and `tools/call`.
//! - `call`: calling a tool: the dispatch or the read, and the result shapes.
//! - `http`: the endpoint `/mcp`: the one `rmcp` streamable HTTP service built at boot and the
//!   bridge handler that hands it each request.
//! - [`AgentTokenAuth`]: the route middleware that turns `Authorization: Bearer <secret>` into a
//!   principal, or answers 401.
//! - `limits`: the body limit, the origin check and the rate limit of `/mcp`, boot check 9 on the
//!   cache store the rate limit counts in, and the time limit of one call.
//! - `stdio`: the command `oxleaf:mcp`, which serves the same `McpServer` over standard input and
//!   output as the agent token of `OXLEAF_TOKEN`.
//!
//! No `rmcp` type appears in a public signature: the public surface of this module is
//! [`AgentTokenAuth`] alone. `OxleafServiceProvider` registers the endpoint and the command, and
//! without the feature `mcp` neither this module nor `rmcp` is compiled.

mod auth;
mod call;
mod http;
mod limits;
mod server;
mod stdio;
mod tools;

use laravel::container::Registrar;

pub use self::auth::AgentTokenAuth;
pub(crate) use self::http::McpHttp;
pub(crate) use self::limits::check_cache_store;
pub(crate) use self::stdio::refuses_to_start;

/// Registers the MCP server: the route `/mcp`, whose streamable HTTP service is a discovered
/// singleton, and the command `oxleaf:mcp`. `admin_origin` is the site registry's.
pub(crate) fn register(app: &mut Registrar, admin_origin: &str) {
    http::register(app, admin_origin);
    app.commands().add::<stdio::McpCommand>();
}
