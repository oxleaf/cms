//! `McpServer`: the one type that implements `rmcp`'s server handler (docs/spec/actions.md 12.1,
//! 12.3, 12.7).
//!
//! It implements `list_tools` and `call_tool` by hand over the two registries, without `rmcp`'s
//! tool macros or tool router, which model one fixed tool set. It holds the registries and the
//! dispatcher, and the framework context of the request (or console command) it serves: `rmcp`
//! runs each request's handler in a spawned task, which the framework's context does not follow
//! into, so the body of every `tools/list` and `tools/call` runs inside `Context::scope` of the
//! captured context. Storage, the database layer, configuration and the clock then work exactly
//! as in an admin request. Over HTTP the handler object is created per request, in the request's
//! task, and holds nothing from an earlier request; `oxleaf:mcp` creates one for the command, in
//! the command's context, with the command's token as the principal of every request (12.11).
//!
//! Every `tools/list` and `tools/call` runs for at most `OXLEAF_MCP_TIMEOUT_MS` of real time
//! (12.8). When the limit passes, its future is dropped, which cancels the dispatch and rolls its
//! transaction back (3.4 "Cancellation"): a `tools/call` then answers a tool result with
//! `isError: true` and kind `unavailable`, a `tools/list` the JSON-RPC error -32603 whose `data`
//! is that error's `Error::to_json()`.
//!
//! The capabilities are `tools` only, with `listChanged` false. Resources, prompts, completions,
//! logging and subscriptions answer the JSON-RPC error -32601 (method not found).

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use laravel::axum::http::request::Parts;
use laravel::container::Container;
use laravel::context::Context;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CompleteRequestMethod,
    CompleteRequestParams, CompleteResult, Implementation, ListPromptsRequestMethod,
    ListPromptsResult, ListResourceTemplatesRequestMethod, ListResourceTemplatesResult,
    ListResourcesRequestMethod, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ServerCapabilities, ServerConfig, ToolsCapability,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};

use super::auth::McpPrincipal;
use super::call::{self, Registries};
use super::limits;
use super::tools::{ToolEntry, tool_set};
use crate::action::{ActionRegistry, Dispatcher, Principal, ReadRegistry};

/// The name of the server in `serverInfo` (12.3).
pub(crate) const SERVER_NAME: &str = "oxleaf";

/// The version of the server in `serverInfo`: the crate's version.
pub(crate) const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The instructions of `server/discover` and `initialize`, verbatim (12.3).
pub(crate) const INSTRUCTIONS: &str = "Oxleaf CMS. Call schema_describe first: it lists the sites you may work on, what you may do there, and every content type with its fields. Find content with leaf_search and tree_list, and read it with leaf_get. Find files with asset_list and read one with asset_get. Every write goes to a working draft; nothing is live until leaf_publish. A write that takes base_version needs the version from leaf_get or from the result of your previous write. On a stale_version error, read the leaf again and retry. Deleting moves an item to the trash; leaf_restore brings it back.";

/// The protocol revisions the server supports, exactly (12.3): `2025-11-25` for legacy clients,
/// `2026-07-28` for modern requests.
const SUPPORTED_VERSIONS: &[ProtocolVersion] =
    &[ProtocolVersion::V_2025_11_25, ProtocolVersion::V_2026_07_28];

/// What every handler object shares: the registries and the dispatcher of the app, built once at
/// boot, and the time limit of one `tools/list` or `tools/call` (12.8).
#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) actions: Arc<ActionRegistry>,
    pub(crate) reads: Arc<ReadRegistry>,
    pub(crate) dispatcher: Arc<Dispatcher>,
    pub(crate) time_limit: Duration,
}

impl Shared {
    /// The registries and the dispatcher of the app's container, with `time_limit`
    /// (`OXLEAF_MCP_TIMEOUT_MS`, `limits::time_limit`).
    ///
    /// # Errors
    ///
    /// When the container cannot build one of them.
    pub(crate) async fn resolve(
        container: &Container,
        time_limit: Duration,
    ) -> laravel::Result<Shared> {
        Ok(Shared {
            actions: container.resolve::<ActionRegistry>().await?,
            reads: container.resolve::<ReadRegistry>().await?,
            dispatcher: container.resolve::<Dispatcher>().await?,
            time_limit,
        })
    }

    /// The same, from the container of the current framework context: what a console command
    /// such as `oxleaf:mcp` resolves.
    ///
    /// # Errors
    ///
    /// When the container cannot build one of them.
    pub(crate) async fn current(time_limit: Duration) -> laravel::Result<Shared> {
        Ok(Shared {
            actions: laravel::resolve::<ActionRegistry>().await?.into(),
            reads: laravel::resolve::<ReadRegistry>().await?.into(),
            dispatcher: laravel::resolve::<Dispatcher>().await?.into(),
            time_limit,
        })
    }
}

/// The MCP handler over the registries. Over HTTP one is created per request; `oxleaf:mcp`
/// creates one for the command (12.11).
pub(crate) struct McpServer {
    shared: Shared,
    /// The framework context of the request (or command) that created the handler: `None` only
    /// outside the application, where nothing can be served.
    context: Option<Context>,
    /// The principal of every request over standard input and output: the token of
    /// `OXLEAF_TOKEN` (12.11 rule 2). `None` over HTTP, where each request carries its own.
    stdio_principal: Option<Principal>,
}

impl McpServer {
    /// The handler of one HTTP request: it captures the current framework context.
    pub(crate) fn new(shared: Shared) -> McpServer {
        McpServer {
            shared,
            context: Context::current(),
            stdio_principal: None,
        }
    }

    /// The handler of `oxleaf:mcp` (12.11): it captures the command's framework context and acts
    /// as `principal` for every request.
    pub(crate) fn stdio(shared: Shared, principal: Principal) -> McpServer {
        McpServer {
            shared,
            context: Context::current(),
            stdio_principal: Some(principal),
        }
    }

    /// Runs `future` inside the captured framework context (12.7), without a time limit.
    ///
    /// # Errors
    ///
    /// The JSON-RPC error -32603 when no context was captured.
    pub(crate) async fn scoped<F: Future>(&self, future: F) -> Result<F::Output, McpError> {
        let context = self
            .context
            .clone()
            .ok_or_else(|| McpError::internal_error("Internal error.", None))?;
        Ok(context.scope(future).await)
    }

    /// Runs `future` inside the captured framework context (12.7), for at most the time limit of
    /// 12.8, measured in real time. `None` when the limit passed: the future, and with it a
    /// dispatch and its transaction, has been dropped.
    async fn in_context<F: Future>(&self, future: F) -> Result<Option<F::Output>, McpError> {
        match tokio::time::timeout(self.shared.time_limit, self.scoped(future)).await {
            Ok(output) => output.map(Some),
            Err(_elapsed) => Ok(None),
        }
    }

    /// The error of a call that hit the time limit (12.8): kind `unavailable`.
    fn timed_out(&self) -> crate::action::Error {
        limits::timed_out(self.shared.time_limit)
    }

    /// The principal of the request. Over standard input and output it is the command's token;
    /// over HTTP it is what `AgentTokenAuth` put into the request's extensions, which `rmcp`
    /// hands over with the request's `Parts`.
    fn principal(&self, ctx: &RequestContext<RoleServer>) -> Result<Principal, McpError> {
        if let Some(principal) = &self.stdio_principal {
            return Ok(principal.clone());
        }
        ctx.extensions
            .get::<Parts>()
            .and_then(|parts| parts.extensions.get::<McpPrincipal>())
            .map(|principal| principal.0.clone())
            .ok_or_else(|| McpError::internal_error("Internal error.", None))
    }

    fn registries(&self) -> Registries<'_> {
        Registries {
            actions: &self.shared.actions,
            reads: &self.shared.reads,
            dispatcher: &self.shared.dispatcher,
        }
    }
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        let mut tools = ToolsCapability::default();
        tools.list_changed = Some(false);
        let mut capabilities = ServerCapabilities::default();
        capabilities.tools = Some(tools);
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new(SERVER_NAME, SERVER_VERSION))
            .with_instructions(INSTRUCTIONS)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(SUPPORTED_VERSIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let principal = self.principal(&ctx)?;
        let shared = &self.shared;
        let tools = self
            .in_context(async {
                tool_set(
                    &shared.actions,
                    &shared.reads,
                    shared.dispatcher.access(),
                    &principal,
                )
                .await
                .iter()
                .map(ToolEntry::definition)
                .collect::<Vec<_>>()
            })
            .await?
            .ok_or_else(|| {
                // A `tools/list` has no tool result to carry the error: the JSON-RPC error
                // -32603 carries its JSON form instead.
                let error = self.timed_out();
                McpError::internal_error(error.message.clone(), Some(error.to_json()))
            })?;
        // One page: a cursor is ignored and no `nextCursor` is returned. The list differs per
        // token, so a modern request gets `ttlMs: 0` and `cacheScope: "private"`; `rmcp` strips
        // both for a legacy client.
        Ok(ListToolsResult::with_all_items(tools)
            .with_ttl_ms(0)
            .with_cache_scope(CacheScope::Private))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let principal = self.principal(&ctx)?;
        let registries = self.registries();
        let result = match self
            .in_context(call::call(
                &registries,
                &principal,
                &request.name,
                request.arguments,
            ))
            .await?
        {
            Some(result) => result?,
            // The time limit passed: the dispatch was cancelled (12.8, actions.md 4.5).
            None => call::tool_result(Err(self.timed_out())),
        };
        Ok(result.into())
    }

    // Tools only (12.3): these answer -32601 whatever the capabilities say. `rmcp`'s own
    // defaults for `logging/setLevel`, `prompts/get`, `resources/read` and the subscriptions
    // already answer -32601 unconditionally; these four would answer otherwise if a capability
    // were declared.

    async fn complete(
        &self,
        _request: CompleteRequestParams,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<CompleteResult, McpError> {
        Err(McpError::method_not_found::<CompleteRequestMethod>())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        Err(McpError::method_not_found::<ListPromptsRequestMethod>())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Err(McpError::method_not_found::<ListResourcesRequestMethod>())
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _ctx: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        Err(McpError::method_not_found::<
            ListResourceTemplatesRequestMethod,
        >())
    }
}
