//! MCP: the MCP server.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: a modern round trip through the app, the tool definitions, calling a tool, a legacy
//! client, and the order of the stages of `/mcp`; they carry no AC ID. Every request goes through `TestApp::mcp` or `TestApp::request`, so it passes the app's
//! whole HTTP layer. The checks of `oxleaf:mcp` run the `starter` binary through `TestApp::bin` on
//! the test's database, which the gate `build` builds. Every test runs on both databases.

use std::time::{Duration, Instant};

use oxleaf::action::{Action, ActionRegistry, Actor, Source, WriteLog};
use oxleaf::audit::{AuditList, AuditLog};
use oxleaf::auth::{CreateToken, DeactivateUser, RevokeToken, SignIn};
use oxleaf::id::{LeafId, TokenId, UserId};
use oxleaf::testing::ux::{FIXTURE_AGENT_TOKEN, FIXTURE_PASSWORD};
use oxleaf::testing::{
    CommandOutput, Fixture, LEGACY_VERSION, META_CLIENT_CAPABILITIES, META_PROTOCOL_VERSION,
    MODERN_VERSION, McpResponse, StdioProcess, TestApp, TestResponse,
};
use serde_json::{Value, json};

use crate::assets_support::{file, put};
use crate::schemas::action_lab::{self, LAB_TOKEN, TouchNote};
use crate::schemas::action_lab_ext;
use crate::schemas::harness_mini;

/// The server's instructions, verbatim.
const INSTRUCTIONS: &str = "Oxleaf CMS. Call schema_describe first: it lists the sites you may work on, what you may do there, and every content type with its fields. Find content with leaf_search and tree_list, and read it with leaf_get. Find files with asset_list and read one with asset_get. To upload a file, call upload_url with its name and exact size in bytes, send its bytes with one HTTP PUT to the returned url with the header Content-Type set to the returned media_type, then call asset_create with the returned upload; asset_update sets the alt text of an image. Every write goes to a working draft; nothing is live until leaf_publish. A write that takes base_version needs the version from leaf_get or from the result of your previous write. On a stale_version error, read the leaf again and retry. Deleting moves an item to the trash; leaf_restore brings it back.";

/// The two protocol revisions the server supports, sorted.
const REVISIONS: [&str; 2] = ["2025-11-25", "2026-07-28"];

/// The `_meta` key under which `rmcp` 3.12.1 puts the `serverInfo` of a modern `server/discover`
/// (MCP 2026-07-28 has no top-level `serverInfo` in that result).
const SERVER_INFO_META: &str = "io.modelcontextprotocol/serverInfo";

/// The largest body `/mcp` takes: 2 MiB.
const BODY_LIMIT: usize = 2_097_152;

/// The `_meta` key of an action tool, which holds the action's struct name.
const META_ACTION: &str = "oxleaf/action";

async fn ux() -> TestApp {
    TestApp::fixture(Fixture::Ux).await
}

/// The UX fixture with environment values of its own.
async fn ux_with(env: &[(&str, &str)]) -> TestApp {
    let mut builder = TestApp::builder().fixture(Fixture::Ux);
    for (key, value) in env {
        builder = builder.env(key, value);
    }
    builder.build().await
}

fn user_id(app: &TestApp, name: &str) -> UserId {
    UserId::from_uuid(app.id(&format!("user.{name}"))).expect("never nil")
}

fn content_agent(app: &TestApp) -> TokenId {
    TokenId::from_uuid(app.id("token.contentAgent")).expect("never nil")
}

/// A modern `tools/list` with `FIXTURE_AGENT_TOKEN`.
async fn agent_tools_list(app: &TestApp) -> McpResponse {
    app.mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .call("tools/list", json!({}))
        .await
}

/// The `result` of a JSON-RPC answer.
pub(crate) fn result(response: &McpResponse) -> &Value {
    let result = &response.message["result"];
    assert!(
        result.is_object(),
        "a JSON-RPC result expected: status {:?}, message {:#}",
        response.http_status,
        response.message
    );
    result
}

/// The `error` of a JSON-RPC answer.
fn rpc_error(response: &McpResponse) -> &Value {
    assert_eq!(response.message["jsonrpc"], "2.0", "{:#}", response.message);
    let error = &response.message["error"];
    assert!(
        error.is_object(),
        "a JSON-RPC error expected: status {:?}, message {:#}",
        response.http_status,
        response.message
    );
    error
}

/// The tools of a `tools/list` result.
fn tools(response: &McpResponse) -> Vec<Value> {
    result(response)["tools"]
        .as_array()
        .expect("a tools array")
        .clone()
}

/// The names of the tools of a `tools/list` result, in the order listed.
pub(crate) fn names(response: &McpResponse) -> Vec<String> {
    tools(response)
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name").to_owned())
        .collect()
}

/// The tool of a `tools/list` result with this name.
fn tool(response: &McpResponse, name: &str) -> Value {
    tools(response)
        .into_iter()
        .find(|tool| tool["name"] == name)
        .unwrap_or_else(|| panic!("no tool {name}: {:#}", response.message))
}

/// The strings of a JSON array, sorted.
fn sorted_strings(value: &Value) -> Vec<String> {
    let mut strings: Vec<String> = value
        .as_array()
        .unwrap_or_else(|| panic!("an array expected: {value}"))
        .iter()
        .map(|item| item.as_str().expect("a string").to_owned())
        .collect();
    strings.sort();
    strings
}

/// `tools/call` of `name` with `arguments`, modern, with the token `secret`.
pub(crate) async fn call_tool(
    app: &TestApp,
    secret: &str,
    name: &str,
    arguments: Value,
) -> McpResponse {
    app.mcp()
        .token(secret)
        .call(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
        .await
}

/// The `structuredContent` of a tool result, after checking that `content[0].text` carries it.
pub(crate) fn structured(response: &McpResponse) -> Value {
    let result = result(response);
    let content = result["content"].as_array().expect("content");
    assert_eq!(content.len(), 1, "{result:#}");
    assert_eq!(content[0]["type"], "text", "{result:#}");
    result["structuredContent"].clone()
}

/// A 401 of `AgentTokenAuth`: the status, `WWW-Authenticate: Bearer` and the kind.
fn assert_unauthenticated(response: &McpResponse) {
    assert_eq!(response.http_status, Some(401), "{:#}", response.message);
    assert_eq!(response.header("www-authenticate"), Some("Bearer"));
    assert_eq!(response.message["error"]["kind"], "unauthenticated");
}

/// `session_id` never appears in a response.
fn assert_no_session(response: &McpResponse) {
    assert_eq!(response.header("mcp-session-id"), None);
}

/// The audit entries, newest first, through the audit log itself.
async fn audit(app: &TestApp) -> oxleaf::audit::Page<oxleaf::audit::AuditEntry> {
    app.resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page")
}

/// A modern `tools/call` of `name` with `arguments` as raw JSON, padded with spaces after the
/// message to exactly `len` bytes.
fn padded_tool_call(name: &str, arguments: Value, len: usize) -> Vec<u8> {
    let message = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments,
            "_meta": { META_PROTOCOL_VERSION: MODERN_VERSION, META_CLIENT_CAPABILITIES: {} },
        },
    });
    let mut body = message.to_string().into_bytes();
    assert!(body.len() <= len, "the message alone is longer than {len}");
    body.resize(len, b' ');
    body
}

/// A modern `tools/call` of `schema_describe` as raw JSON, padded to exactly `len` bytes.
fn padded_call(len: usize) -> Vec<u8> {
    padded_tool_call("schema_describe", json!({}), len)
}

/// POSTs `body` to `/mcp` as the modern `tools/call` of [`padded_call`], with `FIXTURE_AGENT_TOKEN`
/// unless `token` is `false`, with its `Content-Length` unless `with_length` is `false`, and with
/// the extra headers.
async fn post_body(
    app: &TestApp,
    body: Vec<u8>,
    token: bool,
    with_length: bool,
    headers: &[(&str, &str)],
) -> TestResponse {
    let secret = token.then_some(FIXTURE_AGENT_TOKEN);
    post_call(app, "schema_describe", body, secret, with_length, headers).await
}

/// POSTs `body` to `/mcp` as a modern `tools/call` of the tool `name`, with the token `secret` if
/// there is one, with its `Content-Length` unless `with_length` is `false`, and with the extra
/// headers.
async fn post_call(
    app: &TestApp,
    name: &str,
    body: Vec<u8>,
    secret: Option<&str>,
    with_length: bool,
    headers: &[(&str, &str)],
) -> TestResponse {
    let mut request = app
        .request("POST", "/mcp")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", MODERN_VERSION)
        .header("mcp-method", "tools/call")
        .header("mcp-name", name)
        .body("application/json", body);
    if let Some(secret) = secret {
        request = request.bearer(secret);
    }
    if !with_length {
        request = request.without_content_length();
    }
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request.send().await
}

/// A modern `tools/list` with `FIXTURE_AGENT_TOKEN` and the header `Origin: <origin>`.
async fn tools_list_from(app: &TestApp, origin: &str) -> McpResponse {
    app.mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .header("origin", origin)
        .call("tools/list", json!({}))
        .await
}

/// A 403 of the origin check: the status and the kind.
fn assert_origin_refused(response: &McpResponse) {
    assert_eq!(response.http_status, Some(403), "{:#}", response.message);
    assert_eq!(
        response.message["error"]["kind"], "permission_denied",
        "{:#}",
        response.message
    );
}

/// A 429 of the rate limit: the status, `Retry-After` from 1 to 60 and the body's kind and
/// `retry_after_seconds`, equal to it. Returns the seconds.
fn assert_rate_limited(response: &McpResponse) -> u64 {
    assert_eq!(response.http_status, Some(429), "{:#}", response.message);
    let seconds: u64 = response
        .header("retry-after")
        .expect("a Retry-After header")
        .parse()
        .expect("an integer");
    assert!((1..=60).contains(&seconds), "Retry-After: {seconds}");
    assert_eq!(response.message["error"]["kind"], "rate_limited");
    assert_eq!(
        response.message["error"]["retry_after_seconds"],
        json!(seconds)
    );
    seconds
}

/// `eddie` creates a token with the scopes `{ "demo-en": ["view"] }` and returns its secret.
async fn eddies_view_token(app: &TestApp) -> String {
    app.as_user("eddie")
        .dispatch(CreateToken {
            name: "Eddie's reader".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(json!({ "demo-en": ["view"] })).expect("scopes"),
        })
        .await
        .expect("eddie creates a token")
        .secret
}

/// The `serverInfo` of a `server/discover` or `initialize` result. MCP 2026-07-28 (as rmcp 3.12.1
/// implements it) carries it in the result's `_meta` for `server/discover`; a top-level
/// `serverInfo`, as `initialize` has it, is read the same way.
fn server_info(result: &Value) -> &Value {
    if result["serverInfo"].is_object() {
        &result["serverInfo"]
    } else {
        &result["_meta"][SERVER_INFO_META]
    }
}

/// How long a test waits for one line of `oxleaf:mcp`; the first includes the binary's boot.
const LINE_WAIT: Duration = Duration::from_secs(60);

/// `starter oxleaf:mcp` with `OXLEAF_TOKEN` set to `FIXTURE_AGENT_TOKEN`, started for a
/// conversation over its standard streams.
async fn agent_stdio(app: &TestApp) -> StdioProcess {
    app.bin("starter")
        .args(&["oxleaf:mcp"])
        .env("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)
        .spawn_stdio()
        .await
}

/// One modern JSON-RPC request as a line of standard input: over stdio the protocol version and
/// the client capabilities travel in `_meta` alone.
fn modern_line(id: u64, method: &str, mut params: Value) -> String {
    params["_meta"] =
        json!({ META_PROTOCOL_VERSION: MODERN_VERSION, META_CLIENT_CAPABILITIES: {} });
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
}

/// The next line `oxleaf:mcp` writes, as JSON.
async fn next_message(process: &mut StdioProcess) -> Value {
    let line = process.read_line(LINE_WAIT).await.unwrap_or_else(|| {
        panic!(
            "no line on standard output within {LINE_WAIT:?}; standard output: {:?}; standard \
             error: {:?}",
            process.stdout(),
            process.stderr()
        )
    });
    serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"))
}

/// Every line of `text` parses as a JSON-RPC 2.0 message; there is at least one.
fn assert_only_json_rpc_lines(text: &str) {
    let lines: Vec<&str> = text.lines().collect();
    assert!(!lines.is_empty(), "no line on standard output");
    for line in lines {
        let message: Value =
            serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
    }
}

/// A run of `starter oxleaf:mcp` with the environment values and one modern `tools/list` on
/// standard input.
async fn run_oxleaf_mcp(app: &TestApp, env: &[(&str, &str)]) -> CommandOutput {
    let mut command = app
        .bin("starter")
        .args(&["oxleaf:mcp"])
        .stdin(&format!("{}\n", modern_line(1, "tools/list", json!({}))));
    for (key, value) in env {
        command = command.env(key, value);
    }
    command.run().await
}

/// A line of standard error that is `Error::to_json()` of kind `unauthenticated`.
fn has_unauthenticated_line(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        serde_json::from_str::<Value>(line)
            .is_ok_and(|error| error["error"]["kind"] == "unauthenticated")
    })
}

#[laravel::test]
async fn ac_mcp_03_the_agent_token_lists_its_tools_sorted_with_leaf_translate_and_no_withheld_tool()
{
    let app = ux().await;

    let response = agent_tools_list(&app).await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert!(
        response
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")),
        "{:?}",
        response.headers
    );
    let result = result(&response);
    assert_eq!(result["cacheScope"], "private", "{result:#}");
    assert_eq!(result["ttlMs"], 0, "{result:#}");
    assert!(result.get("nextCursor").is_none(), "{result:#}");
    let listed = names(&response);
    let mut sorted = listed.clone();
    sorted.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    assert_eq!(listed, sorted, "sorted ascending in byte order");
    for included in [
        "asset_create",
        "asset_get",
        "asset_list",
        "embed_resolve",
        "leaf_create",
        "leaf_get",
        "leaf_search",
        "leaf_translate",
        "leaf_update",
        "revision_restore",
        "schema_describe",
        "strings_missing",
        "tree_list",
        "upload_url",
    ] {
        assert!(
            listed.contains(&included.to_owned()),
            "{included}: {listed:?}"
        );
    }
    for withheld in [
        "leaf_publish",
        "leaf_unpublish",
        "leaf_schedule",
        "leaf_delete",
        "leaf_restore",
        "trash_empty",
        "user_invite",
        "token_create",
        "token_revoke",
        "account_update",
        "password_change",
    ] {
        assert!(
            !listed.contains(&withheld.to_owned()),
            "{withheld}: {listed:?}"
        );
    }
}

#[laravel::test]
async fn ac_mcp_04_a_token_with_view_only_lists_the_reads_of_leaves_and_no_leaf_write() {
    let app = ux().await;
    let secret = eddies_view_token(&app).await;

    let response = app.mcp().token(&secret).call("tools/list", json!({})).await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    let listed = names(&response);
    for read in [
        "leaf_get",
        "leaf_search",
        "schema_describe",
        "strings_missing",
        "tree_list",
    ] {
        assert!(listed.contains(&read.to_owned()), "{read}: {listed:?}");
    }
    let actions: Vec<Value> = tools(&response)
        .iter()
        .map(|tool| tool["_meta"][META_ACTION].clone())
        .collect();
    for action in [
        "CreateLeaf",
        "UpdateLeaf",
        "TranslateLeaf",
        "RestoreRevision",
        "PublishLeaf",
        "DeleteLeaf",
    ] {
        assert!(!actions.contains(&json!(action)), "{action}: {listed:?}");
    }
}

#[laravel::test]
async fn ac_mcp_06_the_test_action_touch_note_is_the_tool_note_touch() {
    let app = action_lab::app().await;

    let response = app
        .mcp()
        .token(LAB_TOKEN)
        .call("tools/list", json!({}))
        .await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    let note_touch = tool(&response, "note_touch");
    assert_eq!(note_touch["_meta"]["oxleaf/action"], "TouchNote");
    let mut keys: Vec<&str> = note_touch["inputSchema"]["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["leaf", "mode", "site"]);
}

#[laravel::test]
async fn ac_mcp_08_get_and_delete_answer_405() {
    let app = ux().await;

    let get = app
        .request("GET", "/mcp")
        .bearer(FIXTURE_AGENT_TOKEN)
        .header("accept", "text/event-stream")
        .send()
        .await;
    let delete = app
        .request("DELETE", "/mcp")
        .bearer(FIXTURE_AGENT_TOKEN)
        .send()
        .await;

    assert_eq!(get.status, 405, "{}", get.text());
    assert_eq!(delete.status, 405, "{}", delete.text());
}

#[laravel::test]
async fn ac_mcp_09_server_discover_names_oxleaf_its_tools_capability_revisions_and_instructions() {
    let app = ux().await;

    let response = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .call("server/discover", json!({}))
        .await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    let result = result(&response);
    let server_info = server_info(result);
    assert_eq!(server_info["name"], "oxleaf", "{result:#}");
    assert_eq!(server_info["version"], env!("CARGO_PKG_VERSION"));
    let capabilities = result["capabilities"].as_object().expect("capabilities");
    assert!(capabilities.contains_key("tools"), "{result:#}");
    for absent in ["resources", "prompts", "logging"] {
        assert!(!capabilities.contains_key(absent), "{absent}: {result:#}");
    }
    assert_eq!(sorted_strings(&result["supportedVersions"]), REVISIONS);
    assert_eq!(result["instructions"], INSTRUCTIONS);
}

#[laravel::test]
async fn ac_mcp_10_an_unsupported_protocol_version_answers_400_with_32022() {
    let app = ux().await;

    let response = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .header("MCP-Protocol-Version", "2024-11-05")
        .call(
            "tools/list",
            json!({ "_meta": { META_PROTOCOL_VERSION: "2024-11-05" } }),
        )
        .await;

    assert_eq!(response.http_status, Some(400), "{:#}", response.message);
    let error = rpc_error(&response);
    assert_eq!(error["code"], -32022);
    assert_eq!(sorted_strings(&error["data"]["supported"]), REVISIONS);
}

#[laravel::test]
async fn ac_mcp_12_an_unknown_tool_is_the_json_rpc_error_32602() {
    let app = ux().await;

    let response = call_tool(&app, FIXTURE_AGENT_TOKEN, "does_not_exist", json!({})).await;

    let error = rpc_error(&response);
    assert_eq!(error["code"], -32602);
    assert_eq!(error["message"], "Unknown tool: does_not_exist");
    assert!(response.message.get("result").is_none());
}

#[laravel::test]
async fn ac_mcp_13_a_request_without_authorization_answers_401_with_www_authenticate_bearer() {
    let app = ux().await;

    let response = app.mcp().call("tools/list", json!({})).await;

    assert_unauthenticated(&response);
}

#[laravel::test]
async fn ac_mcp_14_only_a_bearer_header_authenticates_and_every_refusal_is_the_same() {
    let app = ux().await;
    let started = app
        .scope(async || {
            oxleaf::auth::sign_in(SignIn {
                email: "ada@oxleaf.test".to_owned(),
                password: FIXTURE_PASSWORD.into(),
            })
            .await
        })
        .await
        .expect("ada signs in");
    let ada_cookie = started
        .cookie
        .split(';')
        .next()
        .expect("a cookie pair")
        .to_owned();

    let unknown = app
        .mcp()
        .token("oxl_not_a_token")
        .call("tools/list", json!({}))
        .await;
    let basic = app
        .mcp()
        .header("authorization", &format!("Basic {FIXTURE_AGENT_TOKEN}"))
        .call("tools/list", json!({}))
        .await;
    let query = app
        .mcp()
        .path(&format!("/mcp?token={FIXTURE_AGENT_TOKEN}"))
        .call("tools/list", json!({}))
        .await;
    let cookie = app
        .mcp()
        .header("cookie", &ada_cookie)
        .call("tools/list", json!({}))
        .await;

    for response in [&unknown, &basic, &query, &cookie] {
        assert_unauthenticated(response);
        assert_eq!(response.message, unknown.message);
    }
    // The fixture token itself does authenticate, so the four refusals are about the transport.
    assert_eq!(agent_tools_list(&app).await.http_status, Some(200));
}

#[laravel::test]
async fn ac_mcp_15_an_expired_token_answers_401() {
    let app = ux().await;
    assert_eq!(agent_tools_list(&app).await.http_status, Some(200));

    app.clock()
        .set("2026-12-26T12:00:01Z".parse().expect("a time"));
    let response = agent_tools_list(&app).await;

    assert_unauthenticated(&response);
}

#[laravel::test]
async fn ac_mcp_16_a_revoked_token_answers_401() {
    let app = ux().await;
    assert_eq!(agent_tools_list(&app).await.http_status, Some(200));

    app.as_user("paula")
        .dispatch(RevokeToken {
            token: content_agent(&app),
        })
        .await
        .expect("paula revokes her token");
    let response = agent_tools_list(&app).await;

    assert_unauthenticated(&response);
}

#[laravel::test]
async fn ac_mcp_17_a_token_whose_owner_is_deactivated_answers_401() {
    let app = ux().await;
    assert_eq!(agent_tools_list(&app).await.http_status, Some(200));

    app.as_user("ada")
        .dispatch(DeactivateUser {
            user: user_id(&app, "paula"),
        })
        .await
        .expect("ada deactivates paula");
    let response = agent_tools_list(&app).await;

    assert_unauthenticated(&response);
}

#[laravel::test]
async fn ac_mcp_18_there_is_no_oauth_protected_resource_document() {
    let app = ux().await;

    let root = app
        .request("GET", "/.well-known/oauth-protected-resource")
        .admin_origin()
        .send()
        .await;
    let mcp = app
        .request("GET", "/.well-known/oauth-protected-resource/mcp")
        .admin_origin()
        .send()
        .await;

    assert_eq!(root.status, 404, "{}", root.text());
    assert_eq!(mcp.status, 404, "{}", mcp.text());
}

#[laravel::test]
async fn ac_mcp_26_schema_describe_shows_the_agent_demo_with_view_and_edit() {
    let app = ux().await;

    let response = call_tool(&app, FIXTURE_AGENT_TOKEN, "schema_describe", json!({})).await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert_eq!(result(&response)["isError"], false);
    let view = structured(&response);
    let groups = view["site_groups"].as_array().expect("site_groups");
    assert_eq!(groups.len(), 1, "{view:#}");
    assert_eq!(groups[0]["handle"], "demo");
    let sites = groups[0]["sites"].as_array().expect("sites");
    let handles: Vec<&str> = sites
        .iter()
        .map(|site| site["handle"].as_str().expect("a handle"))
        .collect();
    assert_eq!(handles, ["demo-en", "demo-nl"]);
    for site in sites {
        assert_eq!(sorted_strings(&site["can"]), ["edit", "view"], "{site:#}");
    }
    let content_types: Vec<&str> = view["schema"]["content_types"]
        .as_array()
        .expect("content_types")
        .iter()
        .map(|content_type| content_type["handle"].as_str().expect("a handle"))
        .collect();
    for expected in ["article", "category", "menu", "page", "settings"] {
        assert!(
            content_types.contains(&expected),
            "{expected}: {content_types:?}"
        );
    }
}

/// The oversized body is a write the agent may make: the `leaf_update` of AC-MCP-19 on
/// `leaf.helloOxleaf` (`demo-en`) with the current version, so a dispatch would show in the write
/// log; `a_write_over_the_body_limit_is_never_dispatched` shows the same on `ActionLab`.
/// It is sent (a) with its `Content-Length`, which the framework's `LimitBody` answers once the
/// request is routed, and (b) with `Transfer-Encoding: chunked` and no `Content-Length`, which
/// stage 2 answers while it reads the body.
#[laravel::test]
async fn ac_mcp_30_a_body_over_2_mib_answers_413_and_dispatches_nothing() {
    let app = ux().await;
    let hello = LeafId::from_uuid(app.id("leaf.helloOxleaf")).expect("never nil");
    let version = app
        .storage()
        .head(hello, "demo-en")
        .await
        .expect("a read")
        .expect("leaf.helloOxleaf exists on demo-en")
        .version
        .expect("leaf.helloOxleaf has a working draft on demo-en");
    let arguments = json!({
        "leaf": hello,
        "site": "demo-en",
        "base_version": version.get(),
        "fields": { "summary": "Oversized edit" },
    });
    let body = padded_tool_call("leaf_update", arguments, BODY_LIMIT + 1);

    let with_length = post_call(
        &app,
        "leaf_update",
        body.clone(),
        Some(FIXTURE_AGENT_TOKEN),
        true,
        &[],
    )
    .await;
    let chunked = post_call(
        &app,
        "leaf_update",
        body,
        Some(FIXTURE_AGENT_TOKEN),
        false,
        &[("transfer-encoding", "chunked")],
    )
    .await;

    assert_eq!(with_length.status, 413, "{}", with_length.text());
    assert_eq!(chunked.status, 413, "{}", chunked.text());
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

#[laravel::test]
async fn ac_mcp_31_a_token_gets_its_rate_limit_per_window_of_60_seconds_on_the_app_clock() {
    let app = ux_with(&[("OXLEAF_MCP_RATE_LIMIT", "3")]).await;

    let mut responses = Vec::new();
    for _ in 0..4 {
        responses.push(agent_tools_list(&app).await);
    }
    app.clock().advance(Duration::from_secs(60));
    let fifth = agent_tools_list(&app).await;

    for response in &responses[..3] {
        assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    }
    assert_rate_limited(&responses[3]);
    assert_eq!(fifth.http_status, Some(200), "{:#}", fifth.message);
}

#[laravel::test]
async fn ac_mcp_32_each_token_has_its_own_rate_limit() {
    let app = ux_with(&[("OXLEAF_MCP_RATE_LIMIT", "3")]).await;
    let eddies = eddies_view_token(&app).await;
    let mut fourth = None;
    for _ in 0..4 {
        fourth = Some(agent_tools_list(&app).await);
    }
    // The Given holds: the fixture token is over its limit now.
    assert_rate_limited(&fourth.expect("four requests"));

    let response = app.mcp().token(&eddies).call("tools/list", json!({})).await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
}

#[laravel::test]
async fn ac_mcp_34_only_the_admin_origin_or_no_origin_passes_the_origin_check() {
    let app = ux().await;
    let admin_origin = app.config().admin_origin().to_owned();

    let evil = tools_list_from(&app, "https://evil.example").await;
    let null = tools_list_from(&app, "null").await;
    let none = agent_tools_list(&app).await;
    let admin = tools_list_from(&app, &admin_origin).await;

    assert_origin_refused(&evil);
    assert_origin_refused(&null);
    assert_eq!(none.http_status, Some(200), "{:#}", none.message);
    assert_eq!(admin.http_status, Some(200), "{:#}", admin.message);
}

#[laravel::test]
async fn ac_mcp_35_an_origin_of_oxleaf_mcp_allowed_origins_passes_and_another_does_not() {
    let app = ux_with(&[("OXLEAF_MCP_ALLOWED_ORIGINS", "https://agent.example")]).await;

    let agent = tools_list_from(&app, "https://agent.example").await;
    let other = tools_list_from(&app, "https://other.example").await;

    assert_eq!(agent.http_status, Some(200), "{:#}", agent.message);
    assert_eq!(other.http_status, Some(403), "{:#}", other.message);
}

#[laravel::test]
async fn ac_mcp_36_on_a_host_that_is_not_the_admin_origin_mcp_is_a_site_path() {
    let app = ux().await;

    let response = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .site("brand-b-en")
        .call("tools/list", json!({}))
        .await;

    assert_ne!(response.http_status, Some(200), "{:#}", response.message);
    assert_eq!(response.header("www-authenticate"), None);
    assert!(
        response.message.get("jsonrpc").is_none(),
        "{:#}",
        response.message
    );
}

#[laravel::test]
async fn ac_mcp_38_oxleaf_mcp_answers_server_discover_on_stdout_and_exits_0_when_stdin_closes() {
    let app = ux().await;
    let mut process = agent_stdio(&app).await;

    process
        .write_line(&modern_line(1, "server/discover", json!({})))
        .await;
    let answer = next_message(&mut process).await;
    process.close_stdin();
    let exit_code = process.wait().await;

    assert_eq!(answer["jsonrpc"], "2.0", "{answer:#}");
    assert_eq!(answer["id"], 1, "{answer:#}");
    let result = &answer["result"];
    assert!(result.is_object(), "a JSON-RPC result expected: {answer:#}");
    assert_eq!(server_info(result)["name"], "oxleaf", "{result:#}");
    assert_only_json_rpc_lines(&process.stdout());
    assert_eq!(exit_code, 0, "standard error: {}", process.stderr());
}

#[laravel::test]
async fn ac_mcp_39_oxleaf_mcp_without_a_valid_token_exits_3_with_the_error_on_stderr() {
    let app = ux().await;

    let unset = run_oxleaf_mcp(&app, &[]).await;
    let invalid = run_oxleaf_mcp(&app, &[("OXLEAF_TOKEN", "oxl_not_a_token")]).await;

    for output in [&unset, &invalid] {
        assert_eq!(output.exit_code, 3, "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(has_unauthenticated_line(&output.stderr), "{output:?}");
    }
}

#[laravel::test]
async fn ac_mcp_41_tools_list_over_stdio_equals_tools_list_over_http() {
    let app = ux().await;
    let over_stdio = app.mcp().token(FIXTURE_AGENT_TOKEN).stdio("starter");

    let from_stdio = over_stdio.call("tools/list", json!({})).await;
    let from_http = agent_tools_list(&app).await;

    assert_eq!(from_stdio.http_status, None);
    assert_eq!(from_http.http_status, Some(200), "{:#}", from_http.message);
    let listed = tools(&from_http);
    assert!(
        listed.iter().any(|tool| tool["name"] == "schema_describe"),
        "{listed:#?}"
    );
    assert_eq!(tools(&from_stdio), listed);
}

#[laravel::test]
async fn ac_mcp_42_with_the_log_channel_on_stdout_oxleaf_mcp_exits_10_and_writes_nothing_there() {
    let app = ux().await;

    let output = run_oxleaf_mcp(
        &app,
        &[
            ("LOG_CHANNEL", "stdout"),
            ("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN),
        ],
    )
    .await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    // The refusal names its reason on standard error.
    assert!(output.stderr.contains("standard output"), "{output:?}");
}

#[laravel::test]
async fn ac_mcp_44_a_token_revoked_while_oxleaf_mcp_runs_gets_32001_and_the_process_exits_3() {
    let app = ux().await;
    let mut process = agent_stdio(&app).await;
    process
        .write_line(&modern_line(1, "tools/list", json!({})))
        .await;
    let first = next_message(&mut process).await;
    assert_eq!(first["id"], 1, "{first:#}");
    assert!(first["result"]["tools"].is_array(), "{first:#}");

    app.as_user("paula")
        .dispatch(RevokeToken {
            token: content_agent(&app),
        })
        .await
        .expect("paula revokes her token");
    process
        .write_line(&modern_line(2, "tools/list", json!({})))
        .await;
    let second = next_message(&mut process).await;

    assert_eq!(second["jsonrpc"], "2.0", "{second:#}");
    assert_eq!(second["id"], 2, "{second:#}");
    assert_eq!(second["error"]["code"], -32001, "{second:#}");
    assert_eq!(second["error"]["message"], "unauthenticated", "{second:#}");
    assert!(second.get("result").is_none(), "{second:#}");
    // Standard input stays open: the process ends by itself.
    let exit_code = process.wait().await;
    assert_eq!(exit_code, 3, "standard error: {}", process.stderr());
}

#[laravel::test]
async fn ac_mcp_45_resources_prompts_and_logging_answer_32601() {
    let app = ux().await;
    let client = app.mcp().token(FIXTURE_AGENT_TOKEN);

    let resources = client.call("resources/list", json!({})).await;
    let prompts = client.call("prompts/list", json!({})).await;
    let logging = client
        .call("logging/setLevel", json!({ "level": "info" }))
        .await;

    for (method, response) in [
        ("resources/list", &resources),
        ("prompts/list", &prompts),
        ("logging/setLevel", &logging),
    ] {
        assert_eq!(rpc_error(response)["code"], -32601, "{method}");
    }
}

#[laravel::test]
async fn ac_mcp_46_a_notification_of_a_legacy_client_answers_202_without_a_message() {
    let app = ux().await;
    let client = app.mcp().token(FIXTURE_AGENT_TOKEN).legacy();
    let initialized = client
        .call(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "kit", "version": "1.0.0" },
            }),
        )
        .await;
    assert_eq!(initialized.http_status, Some(200));
    assert_eq!(result(&initialized)["protocolVersion"], "2025-11-25");

    let response = client.call("notifications/initialized", Value::Null).await;

    assert_eq!(response.http_status, Some(202), "{:#}", response.message);
    assert!(
        response.message.get("jsonrpc").is_none(),
        "{:#}",
        response.message
    );
}

#[laravel::test]
async fn ac_mcp_47_a_rate_limit_of_0_switches_the_limit_off() {
    let app = ux_with(&[("OXLEAF_MCP_RATE_LIMIT", "0")]).await;

    let mut statuses = Vec::new();
    for _ in 0..20 {
        statuses.push(agent_tools_list(&app).await.http_status);
    }

    assert_eq!(statuses, vec![Some(200); 20]);
}

#[laravel::test]
async fn ac_mcp_49_with_the_rate_limit_on_the_boot_refuses_the_discard_cache_store() {
    let refused = harness_mini::builder()
        .env("CACHE_STORE", "discard")
        .env("OXLEAF_MCP_RATE_LIMIT", "3")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");
    let off = harness_mini::builder()
        .env("CACHE_STORE", "discard")
        .env("OXLEAF_MCP_RATE_LIMIT", "0")
        .try_build()
        .await;

    assert!(
        refused.message.starts_with("oxleaf: "),
        "{}",
        refused.message
    );
    assert!(
        refused.message.contains("CACHE_STORE"),
        "{}",
        refused.message
    );
    if let Err(failure) = off {
        panic!(
            "with OXLEAF_MCP_RATE_LIMIT=0 the app does not boot: {}",
            failure.message
        );
    }
}

/// Through the real app, a modern `tools/list` with the fixture token reaches `rmcp` through the
/// bridge handler and comes back as one JSON body.
#[laravel::test]
async fn a_modern_tools_list_through_the_app_answers_json_with_the_tools_sorted() {
    let app = ux().await;

    let response = agent_tools_list(&app).await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert!(
        response
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")),
        "{:?}",
        response.headers
    );
    assert_no_session(&response);
    let result = result(&response);
    assert_eq!(result["cacheScope"], "private");
    assert_eq!(result["ttlMs"], 0);
    assert!(result.get("nextCursor").is_none(), "{result:#}");
    let listed = names(&response);
    let mut sorted = listed.clone();
    sorted.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    assert_eq!(listed, sorted);
    assert!(listed.contains(&"schema_describe".to_owned()), "{listed:?}");
    // The content agent's owner edits on demo, so the token lists the tools that create a leaf,
    // save its working draft and restore a revision into it, and the reads of a leaf, the search
    // and the tree; `leaf_usages`, `leaf_list`, the reads of revisions and the presence poll have
    // no tool.
    for tool in [
        "leaf_create",
        "leaf_get",
        "leaf_search",
        "leaf_update",
        "revision_restore",
        "tree_list",
    ] {
        assert!(listed.contains(&tool.to_owned()), "{tool}: {listed:?}");
    }
    for read in [
        "leaf_usages",
        "leaf_list",
        "revision_list",
        "revision_get",
        "presence_poll",
    ] {
        assert!(!listed.contains(&read.to_owned()), "{read}: {listed:?}");
    }
    // No user-only tool for a token.
    for withheld in [
        "token_create",
        "token_revoke",
        "user_invite",
        "account_update",
        "password_change",
    ] {
        assert!(!listed.contains(&withheld.to_owned()), "{withheld}");
    }

    // With a test action beside the reads, the list is still in byte order.
    let lab = action_lab::app().await;
    let lab_list = lab
        .mcp()
        .token(LAB_TOKEN)
        .call("tools/list", json!({}))
        .await;
    assert_eq!(
        names(&lab_list),
        [
            "embed_resolve",
            "extension_list",
            "leaf_create",
            "leaf_get",
            "leaf_search",
            "leaf_translate",
            "leaf_update",
            "note_touch",
            "revision_restore",
            "schema_describe",
            "strings_missing",
            "tree_list"
        ]
    );
}

#[laravel::test]
async fn the_tool_definitions_carry_title_description_schema_annotations_and_meta() {
    let app = action_lab::app().await;

    let response = app
        .mcp()
        .token(LAB_TOKEN)
        .call("tools/list", json!({}))
        .await;

    let note_touch = tool(&response, "note_touch");
    let meta = <TouchNote as Action>::META;
    assert_eq!(note_touch["title"], meta.title);
    assert_eq!(note_touch["description"], meta.description);
    let registry = app.resolve::<ActionRegistry>();
    assert_eq!(
        note_touch["inputSchema"],
        registry.get("note_touch").expect("note_touch").input_schema
    );
    assert_eq!(
        note_touch["annotations"],
        json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false })
    );
    assert_eq!(note_touch["_meta"], json!({ "oxleaf/action": "TouchNote" }));
    assert!(note_touch.get("outputSchema").is_none(), "{note_touch:#}");

    let describe = tool(&response, "schema_describe");
    assert_eq!(describe["annotations"], json!({ "readOnlyHint": true }));
    assert_eq!(
        describe["_meta"],
        json!({ "oxleaf/read": "schema_describe" })
    );
    assert!(describe.get("outputSchema").is_none(), "{describe:#}");
}

/// A tool call dispatches as the token with the source `mcp`, inside the request's framework
/// context: the write and its audit entry go through the database layer.
#[laravel::test]
async fn calling_note_touch_dispatches_as_the_token_with_the_source_mcp() {
    let app = action_lab::app().await;
    let version = action_lab::version(&app).await;
    let before = audit(&app).await.total;

    let response = call_tool(
        &app,
        LAB_TOKEN,
        "note_touch",
        json!({ "leaf": action_lab::note(), "site": "lab-en" }),
    )
    .await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    let output = structured(&response);
    assert_eq!(output["version"], json!(version.get() + 1));
    let text = result(&response)["content"][0]["text"]
        .as_str()
        .expect("a text item");
    assert_eq!(
        serde_json::from_str::<Value>(text).expect("compact JSON"),
        output
    );
    assert_eq!(action_lab::version(&app).await.get(), version.get() + 1);
    let entries = audit(&app).await;
    assert_eq!(entries.total, before + 1);
    let newest = &entries.items[0];
    assert_eq!(newest.source, Source::Mcp);
    assert_eq!(newest.action, "TouchNote");
    let lab_token = TokenId::from_uuid(app.id("lab.token")).expect("never nil");
    assert_eq!(newest.actor.token, Some(lab_token));
    assert_eq!(
        app.as_token("lab.token").principal().actor(),
        &Actor::Token {
            token: lab_token,
            owner: user_id(&app, "lab"),
        }
    );
}

#[laravel::test]
async fn a_failed_call_is_a_tool_result_with_the_error_json_after_its_message() {
    let app = action_lab::app().await;
    let version = action_lab::version(&app).await;
    let before = audit(&app).await.total;

    let failed = call_tool(
        &app,
        LAB_TOKEN,
        "note_touch",
        json!({ "leaf": action_lab::note(), "site": "lab-en", "mode": "fail_after_write" }),
    )
    .await;
    let invalid = call_tool(
        &app,
        LAB_TOKEN,
        "note_touch",
        json!({ "leaf": action_lab::note(), "site": "lab-en", "colour": "red" }),
    )
    .await;

    assert_eq!(result(&failed)["isError"], true, "{:#}", failed.message);
    let error = structured(&failed);
    assert_eq!(
        error,
        json!({ "error": { "kind": "internal", "message": "Internal error." } })
    );
    assert_eq!(
        result(&failed)["content"][0]["text"],
        format!("Internal error.\n{error}")
    );
    assert_eq!(result(&invalid)["isError"], true, "{:#}", invalid.message);
    let error = structured(&invalid);
    assert_eq!(error["error"]["kind"], "invalid_input");
    assert_eq!(error["error"]["issues"][0]["pointer"], "/colour");
    let message = error["error"]["message"].as_str().expect("a message");
    assert_eq!(
        result(&invalid)["content"][0]["text"],
        format!("{message}\n{error}")
    );
    // Neither call changed anything.
    assert_eq!(action_lab::version(&app).await, version);
    assert_eq!(audit(&app).await.total, before);
}

#[laravel::test]
async fn a_user_only_tool_is_unknown_to_a_token() {
    let app = ux().await;

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "token_create",
        json!({ "name": "Sneaky", "scopes": { "demo-en": ["view"] } }),
    )
    .await;

    let error = rpc_error(&response);
    assert_eq!(error["code"], -32602);
    assert_eq!(error["message"], "Unknown tool: token_create");
}

#[laravel::test]
async fn ac_mcp_07_a_legacy_client_initializes_and_lists_tools_without_a_session() {
    let app = ux().await;
    let client = app.mcp().token(FIXTURE_AGENT_TOKEN).legacy();

    let initialized = client
        .call(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "kit", "version": "1.0.0" },
            }),
        )
        .await;
    let listed = client.call("tools/list", json!({})).await;

    assert_eq!(
        initialized.http_status,
        Some(200),
        "{:#}",
        initialized.message
    );
    assert_no_session(&initialized);
    let info = result(&initialized);
    assert_eq!(info["protocolVersion"], "2025-11-25");
    assert_eq!(info["serverInfo"]["name"], "oxleaf");
    assert_eq!(info["instructions"], INSTRUCTIONS);
    // Tools only, with `listChanged` false.
    assert_eq!(
        info["capabilities"],
        json!({ "tools": { "listChanged": false } })
    );
    assert_eq!(listed.http_status, Some(200), "{:#}", listed.message);
    assert_no_session(&listed);
    assert!(names(&listed).contains(&"schema_describe".to_owned()));
    assert!(names(&listed).contains(&"leaf_update".to_owned()));
    assert!(result(&listed).get("cacheScope").is_none());
    assert!(result(&listed).get("ttlMs").is_none());
}

/// `/mcp` sits in the route domain of the admin's host: on another host name it is an unrouted
/// path of the site, so the request never reaches `AgentTokenAuth` and even without a token there
/// is no 401. A fallback route receives only `GET` and `HEAD`, so the framework answers a `POST`,
/// cross-site or same-origin, with its 404 before the `web` group runs.
#[laravel::test]
async fn on_another_host_mcp_answers_before_the_token_is_checked() {
    let app = ux().await;

    let response = app
        .mcp()
        .site("brand-b-en")
        .call("tools/list", json!({}))
        .await;
    let same_origin = app
        .mcp()
        .site("brand-b-en")
        .header("sec-fetch-site", "same-origin")
        .call("tools/list", json!({}))
        .await;

    assert_eq!(response.http_status, Some(404), "{:#}", response.message);
    assert_eq!(response.header("www-authenticate"), None);
    assert_eq!(
        same_origin.http_status,
        Some(404),
        "{:#}",
        same_origin.message
    );
    assert_eq!(same_origin.header("www-authenticate"), None);
}

#[laravel::test]
async fn a_session_id_the_client_sends_is_ignored() {
    let app = ux().await;

    let response = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .header("Mcp-Session-Id", "not-a-session")
        .call("tools/list", json!({}))
        .await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert_no_session(&response);
}

/// The body limit of `/mcp` at its edge, with and without a `Content-Length`: 2 MiB reaches `rmcp`
/// whole, one byte more is answered 413 before `rmcp`, also when the client declares no length
/// (the framework checks only a declared length; stage 2 holds the rest to the limit).
#[laravel::test]
async fn the_body_limit_holds_without_a_content_length_and_lets_exactly_2_mib_through() {
    let app = ux().await;

    let at_limit = post_body(&app, padded_call(BODY_LIMIT), true, true, &[]).await;
    let at_limit_chunked = post_body(&app, padded_call(BODY_LIMIT), true, false, &[]).await;
    let over_chunked = post_body(&app, padded_call(BODY_LIMIT + 1), true, false, &[]).await;

    for response in [&at_limit, &at_limit_chunked] {
        assert_eq!(response.status, 200, "{}", response.text());
        let message = response.json();
        assert_eq!(message["jsonrpc"], "2.0", "{message:#}");
        assert_eq!(message["result"]["isError"], false, "{message:#}");
    }
    assert_eq!(over_chunked.status, 413, "{}", over_chunked.text());
    assert!(
        serde_json::from_slice::<Value>(&over_chunked.body)
            .map_or(true, |message| message.get("jsonrpc").is_none()),
        "{}",
        over_chunked.text()
    );
}

/// A write over the body limit is never dispatched, with and without a `Content-Length`: the padded
/// `note_touch` of `LAB_TOKEN` changes no version, writes no audit entry and records nothing in the
/// write log. The same call padded to exactly 2 MiB is dispatched and recorded, which shows that
/// the oversized body would have written had it reached `rmcp`.
#[laravel::test]
async fn a_write_over_the_body_limit_is_never_dispatched() {
    let app = action_lab::app().await;
    let version = action_lab::version(&app).await;
    let before = audit(&app).await.total;
    let arguments = json!({ "leaf": action_lab::note(), "site": "lab-en" });
    let padded = |len| padded_tool_call("note_touch", arguments.clone(), len);
    let post =
        |body, with_length| post_call(&app, "note_touch", body, Some(LAB_TOKEN), with_length, &[]);

    let over = post(padded(BODY_LIMIT + 1), true).await;
    let over_chunked = post(padded(BODY_LIMIT + 1), false).await;

    assert_eq!(over.status, 413, "{}", over.text());
    assert_eq!(over_chunked.status, 413, "{}", over_chunked.text());
    assert_eq!(action_lab::version(&app).await, version);
    assert_eq!(audit(&app).await.total, before);
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());

    let at_limit = post(padded(BODY_LIMIT), true).await;

    assert_eq!(at_limit.status, 200, "{}", at_limit.text());
    let message = at_limit.json();
    assert_eq!(message["result"]["isError"], false, "{message:#}");
    assert_eq!(action_lab::version(&app).await.get(), version.get() + 1);
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "TouchNote");
    assert_eq!(log[0].source, Source::Mcp);
}

/// The stages of `/mcp` run in order: the body limit (2) before the origin check (3), the origin
/// check before the token (4), and the token before the rate limit (5), so a request that
/// does not authenticate never counts.
#[laravel::test]
async fn the_stages_run_in_order_body_origin_token_then_rate() {
    let app = ux_with(&[("OXLEAF_MCP_RATE_LIMIT", "1")]).await;
    let evil = [("origin", "https://evil.example")];

    let too_large = post_body(&app, padded_call(BODY_LIMIT + 1), false, false, &evil).await;
    let bad_origin = post_body(&app, padded_call(1024), false, true, &evil).await;
    let mut unauthenticated = Vec::new();
    for _ in 0..3 {
        unauthenticated.push(app.mcp().call("tools/list", json!({})).await);
    }
    let first = agent_tools_list(&app).await;
    let over_limit_from_evil = tools_list_from(&app, "https://evil.example").await;
    let over_limit = agent_tools_list(&app).await;

    assert_eq!(too_large.status, 413, "{}", too_large.text());
    assert_eq!(bad_origin.status, 403, "{}", bad_origin.text());
    assert_eq!(bad_origin.json()["error"]["kind"], "permission_denied");
    assert_eq!(bad_origin.header("www-authenticate"), None);
    for response in &unauthenticated {
        assert_unauthenticated(response);
    }
    assert_eq!(first.http_status, Some(200), "{:#}", first.message);
    assert_origin_refused(&over_limit_from_evil);
    assert_rate_limited(&over_limit);
}

/// Every authenticated request counts against the rate limit, whatever its method: two GET and
/// DELETE requests answered 405 by `rmcp` use up a limit of 3 with one `tools/list`. The limit is a
/// token bucket, so the next request is allowed once one comes back: after 60/3 seconds.
#[laravel::test]
async fn every_authenticated_request_counts_against_the_rate_limit_whatever_its_method() {
    let app = ux_with(&[("OXLEAF_MCP_RATE_LIMIT", "3")]).await;

    let get = app
        .request("GET", "/mcp")
        .bearer(FIXTURE_AGENT_TOKEN)
        .send()
        .await;
    let delete = app
        .request("DELETE", "/mcp")
        .bearer(FIXTURE_AGENT_TOKEN)
        .send()
        .await;
    let listed = agent_tools_list(&app).await;
    let over = agent_tools_list(&app).await;

    assert_eq!(get.status, 405);
    assert_eq!(delete.status, 405);
    assert_eq!(listed.http_status, Some(200), "{:#}", listed.message);
    assert_eq!(assert_rate_limited(&over), 20);
    assert_eq!(over.header("content-type"), Some("application/json"));
}

/// A request over the rate limit is not dispatched: the call of `note_touch` changes no version,
/// writes no audit entry and records nothing in the write log.
#[laravel::test]
async fn a_request_over_the_rate_limit_dispatches_nothing() {
    let app = action_lab::app_from(action_lab::builder().env("OXLEAF_MCP_RATE_LIMIT", "1")).await;
    let version = action_lab::version(&app).await;
    let before = audit(&app).await.total;
    let listed = app
        .mcp()
        .token(LAB_TOKEN)
        .call("tools/list", json!({}))
        .await;
    assert_eq!(listed.http_status, Some(200), "{:#}", listed.message);

    let response = call_tool(
        &app,
        LAB_TOKEN,
        "note_touch",
        json!({ "leaf": action_lab::note(), "site": "lab-en" }),
    )
    .await;

    assert_rate_limited(&response);
    assert_eq!(action_lab::version(&app).await, version);
    assert_eq!(audit(&app).await.total, before);
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

/// When the cache store cannot count an attempt, the request is answered 503 with kind
/// `unavailable` and not dispatched: the limit never fails open. The kit's databases have no cache
/// table, so the `database` store fails on every read.
#[laravel::test]
async fn a_cache_store_that_fails_answers_unavailable_and_dispatches_nothing() {
    let app = action_lab::app_from(
        action_lab::builder()
            .env("CACHE_STORE", "database")
            .env("OXLEAF_MCP_RATE_LIMIT", "1"),
    )
    .await;
    let version = action_lab::version(&app).await;
    let before = audit(&app).await.total;

    let response = call_tool(
        &app,
        LAB_TOKEN,
        "note_touch",
        json!({ "leaf": action_lab::note(), "site": "lab-en" }),
    )
    .await;

    assert_eq!(response.http_status, Some(503), "{:#}", response.message);
    assert_eq!(
        response.message["error"]["kind"], "unavailable",
        "{:#}",
        response.message
    );
    assert_eq!(action_lab::version(&app).await, version);
    assert_eq!(audit(&app).await.total, before);
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

/// `POST /__oxleaf/test/reset` flushes the default cache store, which empties the rate-limit
/// buckets: the framework clock does not move, so without the flush the token's bucket would still
/// be empty.
#[laravel::test]
async fn a_test_mode_reset_empties_the_rate_limit_counters() {
    let app = ux_with(&[("OXLEAF_MCP_RATE_LIMIT", "1")]).await;
    assert_eq!(agent_tools_list(&app).await.http_status, Some(200));
    assert_rate_limited(&agent_tools_list(&app).await);

    let reset = app
        .request("POST", "/__oxleaf/test/reset")
        .json(json!({}))
        .send()
        .await;
    let after = agent_tools_list(&app).await;

    assert_eq!(reset.status, 204, "{}", reset.text());
    assert_eq!(after.http_status, Some(200), "{:#}", after.message);
}

/// Oxleaf adds no CORS headers to `/mcp`, neither to an answer for an allowed origin nor to a
/// refusal.
#[laravel::test]
async fn mcp_answers_carry_no_cors_headers() {
    let app = ux_with(&[("OXLEAF_MCP_ALLOWED_ORIGINS", "https://agent.example")]).await;

    let allowed = tools_list_from(&app, "https://agent.example").await;
    let refused = tools_list_from(&app, "https://evil.example").await;

    assert_eq!(allowed.http_status, Some(200), "{:#}", allowed.message);
    assert_origin_refused(&refused);
    for response in [&allowed, &refused] {
        assert!(
            response
                .headers
                .iter()
                .all(|(name, _)| !name.starts_with("access-control-")),
            "{:?}",
            response.headers
        );
    }
}

/// The version of `lab.note` (`lab-en`) that `lab-editor` reads with `leaf_get`.
async fn lab_version(app: &TestApp) -> Value {
    app.as_user("lab-editor")
        .read_json(
            "leaf_get",
            json!({ "leaf": action_lab::note(), "site": action_lab::SITE }),
        )
        .await
        .expect("lab-editor reads the note")["version"]
        .clone()
}

/// The `total` of `audit_list` as `lab-editor`, who holds `audit.view`.
async fn lab_audit_total(app: &TestApp) -> Value {
    app.as_user("lab-editor")
        .read_json("audit_list", json!({}))
        .await
        .expect("lab-editor reads the audit log")["total"]
        .clone()
}

/// With `OXLEAF_MCP_TIMEOUT_MS=100`, `note_touch` in mode `sleep` (a write, then 2000 ms of real
/// time) answers within 1500 ms with a tool result of kind `unavailable`, and its transaction is
/// rolled back: once the sleep would have ended, `leaf_get` and `audit_list` answer what they
/// answered before and the write log is empty.
#[laravel::test]
async fn ac_mcp_33_a_call_over_the_time_limit_is_cancelled_rolled_back_and_answers_unavailable() {
    let app = action_lab::app_from(action_lab::builder().env("OXLEAF_MCP_TIMEOUT_MS", "100")).await;
    let version = lab_version(&app).await;
    let before = lab_audit_total(&app).await;
    assert!(version.is_u64() && before.is_u64(), "{version} {before}");

    let started = Instant::now();
    let response = call_tool(
        &app,
        LAB_TOKEN,
        "note_touch",
        json!({ "leaf": action_lab::note(), "site": "lab-en", "mode": "sleep" }),
    )
    .await;
    let elapsed = started.elapsed();

    assert!(elapsed < Duration::from_millis(1500), "took {elapsed:?}");
    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert_eq!(result(&response)["isError"], true, "{:#}", response.message);
    let error = structured(&response);
    assert_eq!(error["error"]["kind"], "unavailable", "{error:#}");
    let message = error["error"]["message"].as_str().expect("a message");
    assert_eq!(
        result(&response)["content"][0]["text"],
        format!("{message}\n{error}")
    );
    // Past the end of the 2000 ms sleep: a dispatch that kept running would have committed by
    // now, so an unchanged state shows that it was dropped and rolled back.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(lab_version(&app).await, version);
    assert_eq!(lab_audit_total(&app).await, before);
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    // The app serves the next call normally.
    let listed = app
        .mcp()
        .token(LAB_TOKEN)
        .call("tools/list", json!({}))
        .await;
    assert_eq!(listed.http_status, Some(200), "{:#}", listed.message);
}

/// A legacy client over standard input and output: `initialize` with `2025-11-25`, the
/// notification `notifications/initialized`, then `tools/list`, all to one `oxleaf:mcp` process.
#[laravel::test]
async fn ac_mcp_43_a_legacy_client_initializes_and_lists_tools_over_stdio() {
    let app = ux().await;
    let client = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .legacy()
        .stdio("starter");

    let initialized = client
        .call(
            "initialize",
            json!({
                "protocolVersion": LEGACY_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "kit", "version": "1" },
            }),
        )
        .await;
    let notified = client.call("notifications/initialized", json!({})).await;
    let listed = client.call("tools/list", json!({})).await;

    let initialize = result(&initialized);
    assert_eq!(
        initialize["protocolVersion"], LEGACY_VERSION,
        "{initialize:#}"
    );
    assert_eq!(server_info(initialize)["name"], "oxleaf", "{initialize:#}");
    assert_eq!(initialize["instructions"], INSTRUCTIONS);
    assert_eq!(notified.message, Value::Null);
    assert!(names(&listed).contains(&"schema_describe".to_owned()));
    assert!(names(&listed).contains(&"leaf_update".to_owned()));
    let listed = result(&listed);
    assert!(listed.get("cacheScope").is_none(), "{listed:#}");
    assert!(listed.get("ttlMs").is_none(), "{listed:#}");
}

/// Over standard input and output a tool call reads through the command's framework context:
/// `schema_describe` answers what it answers over HTTP.
#[laravel::test]
async fn a_tool_call_over_stdio_answers_what_it_answers_over_http() {
    let app = ux().await;
    let over_stdio = app.mcp().token(FIXTURE_AGENT_TOKEN).stdio("starter");

    let from_stdio = over_stdio
        .call(
            "tools/call",
            json!({ "name": "schema_describe", "arguments": {} }),
        )
        .await;
    let from_http = call_tool(&app, FIXTURE_AGENT_TOKEN, "schema_describe", json!({})).await;

    assert_eq!(
        result(&from_stdio)["isError"],
        false,
        "{:#}",
        from_stdio.message
    );
    let described = structured(&from_stdio);
    assert_eq!(
        described["site_groups"][0]["handle"], "demo",
        "{described:#}"
    );
    assert_eq!(described, structured(&from_http));
    assert_eq!(
        result(&from_stdio)["content"],
        result(&from_http)["content"]
    );
}

/// `oxleaf:mcp` with a valid token and nothing on standard input exits 0 and writes nothing to
/// standard output.
#[laravel::test]
async fn oxleaf_mcp_exits_0_on_an_empty_standard_input() {
    let app = ux().await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:mcp"])
        .env("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
}

/// The token is checked again before a lifecycle starts too: a `server/discover` after the
/// revocation gets -32001, and the process exits 3.
#[laravel::test]
async fn a_token_revoked_before_a_lifecycle_starts_gets_32001_and_the_process_exits_3() {
    let app = ux().await;
    let mut process = agent_stdio(&app).await;
    process
        .write_line(&modern_line(1, "server/discover", json!({})))
        .await;
    let first = next_message(&mut process).await;
    assert!(first["result"].is_object(), "{first:#}");

    app.as_user("paula")
        .dispatch(RevokeToken {
            token: content_agent(&app),
        })
        .await
        .expect("paula revokes her token");
    process
        .write_line(&modern_line(2, "server/discover", json!({})))
        .await;
    let second = next_message(&mut process).await;

    assert_eq!(second["id"], 2, "{second:#}");
    assert_eq!(second["error"]["code"], -32001, "{second:#}");
    let exit_code = process.wait().await;
    assert_eq!(exit_code, 3, "standard error: {}", process.stderr());
}

/// What AC-MCP-42 rules out is real: with the log channel on standard output, another command of
/// the same binary in test mode writes the boot's test-mode warning there.
#[laravel::test]
async fn with_the_log_channel_on_stdout_another_command_logs_its_boot_warning_there() {
    let app = ux().await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:role:list", "--as", "ada@oxleaf.test"])
        .env("LOG_CHANNEL", "stdout")
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(
        output.stdout.contains("oxleaf: test mode is on"),
        "{output:?}"
    );
}

/// `oxleaf:mcp --help` needs no token.
#[laravel::test]
async fn oxleaf_mcp_help_needs_no_token() {
    let app = ux().await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:mcp", "--help"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stdout.contains("oxleaf:mcp"), "{output:?}");
}

// The leaf tools: `leaf_update`, `leaf_get` and `tree_list` over `/mcp` and over standard input
// and output, as `FIXTURE_AGENT_TOKEN`.

/// The UUID string of a symbolic name of the UX seed.
fn uid(app: &TestApp, name: &str) -> String {
    app.id(name).to_string()
}

/// The `structuredContent` of the tool `leaf_get` of a leaf of the UX fixture on a site, called
/// with the token `secret`; the call must succeed.
pub(crate) async fn tool_leaf_get(app: &TestApp, secret: &str, leaf: &str, site: &str) -> Value {
    let response = call_tool(
        app,
        secret,
        "leaf_get",
        json!({ "leaf": uid(app, leaf), "site": site }),
    )
    .await;
    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    structured(&response)
}

/// "The current version" for an agent: the `version` that the tool `leaf_get` returns to the token
/// `secret`.
pub(crate) async fn agent_version(app: &TestApp, secret: &str, leaf: &str, site: &str) -> u64 {
    tool_leaf_get(app, secret, leaf, site).await["version"]
        .as_u64()
        .expect("a version")
}

/// The arguments of `leaf_update` of a leaf of the UX fixture on a site at `v` with `fields`.
pub(crate) fn update_arguments(
    app: &TestApp,
    leaf: &str,
    site: &str,
    v: u64,
    fields: Value,
) -> Value {
    json!({ "leaf": uid(app, leaf), "site": site, "base_version": v, "fields": fields })
}

/// The tool result of a failed call: `isError` true and the `error` of its `structuredContent`,
/// after checking that the text item is the message and the error's JSON.
#[track_caller]
pub(crate) fn tool_error(response: &McpResponse) -> Value {
    let result = result(response);
    assert_eq!(result["isError"], true, "{result:#}");
    let error = structured(response);
    let message = error["error"]["message"].as_str().expect("a message");
    assert_eq!(result["content"][0]["text"], format!("{message}\n{error}"));
    error["error"].clone()
}

#[laravel::test]
async fn ac_mcp_19_leaf_update_as_the_agent_is_saved_audited_and_logged_with_the_source_mcp() {
    let app = ux().await;
    let v = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            v,
            json!({ "summary": "Agent edit" }),
        ),
    )
    .await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    let saved = structured(&response);
    assert_eq!(saved["version"], v + 1, "{saved:#}");
    let text = result(&response)["content"][0]["text"]
        .as_str()
        .expect("a text item");
    assert_eq!(
        serde_json::from_str::<Value>(text).expect("JSON text"),
        saved
    );
    let entries = audit(&app).await;
    let newest = serde_json::to_value(&entries.items[0]).expect("serializes");
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(newest["source"], "mcp");
    assert_eq!(newest["actor"]["kind"], "token");
    assert_eq!(newest["actor"]["token"], uid(&app, "token.contentAgent"));
    assert_eq!(newest["actor"]["user"], uid(&app, "user.paula"));
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "UpdateLeaf");
    assert_eq!(log[0].source, Source::Mcp);
}

#[laravel::test]
async fn ac_mcp_20_a_token_without_edit_on_the_site_is_denied_and_nothing_is_written() {
    let app = ux().await;
    let secret = app
        .as_user("eddie")
        .dispatch(CreateToken {
            name: "Dutch editor".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(json!({ "demo-nl": ["view", "edit"] })).expect("scopes"),
        })
        .await
        .expect("eddie creates a token")
        .secret;
    let v = crate::cli::current_version(&app, "ada", "leaf.helloOxleaf", "demo-en").await;
    let before = crate::revision::revision_count(&app, "leaf.helloOxleaf", "demo-en").await;
    // The log starts after the setup, whose `CreateToken` it recorded.
    app.resolve::<WriteLog>().clear();

    let response = call_tool(
        &app,
        &secret,
        "leaf_update",
        update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            v,
            json!({ "summary": "x" }),
        ),
    )
    .await;

    let error = tool_error(&response);
    assert_eq!(error["kind"], "permission_denied", "{error:#}");
    assert_eq!(error["site"], "demo-en", "{error:#}");
    let log = app.write_log();
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(
        crate::revision::revision_count(&app, "leaf.helloOxleaf", "demo-en").await,
        before
    );
}

#[laravel::test]
async fn ac_mcp_21_a_stale_leaf_update_says_how_to_retry_and_the_retry_succeeds() {
    let app = ux().await;
    let v = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            update_arguments(
                &app,
                "leaf.helloOxleaf",
                "demo-en",
                v,
                json!({ "title": "Hello again" }),
            ),
        )
        .await
        .expect("eddie saves the title");
    let agent_edit = |base: u64| {
        update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            base,
            json!({ "summary": "Agent edit" }),
        )
    };

    let stale = call_tool(&app, FIXTURE_AGENT_TOKEN, "leaf_update", agent_edit(v)).await;
    let read = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    let retried = call_tool(&app, FIXTURE_AGENT_TOKEN, "leaf_update", agent_edit(read)).await;

    let error = tool_error(&stale);
    assert_eq!(error["kind"], "stale_version", "{error:#}");
    assert_eq!(error["current_version"], v + 1, "{error:#}");
    assert_eq!(error["actor"]["name"], "Eddie Editor", "{error:#}");
    let text = result(&stale)["content"][0]["text"]
        .as_str()
        .expect("a text item");
    assert!(
        text.contains(&format!("retry with base_version {}", v + 1)),
        "{text}"
    );
    assert_eq!(read, v + 1);
    assert_eq!(result(&retried)["isError"], false, "{:#}", retried.message);
    assert_eq!(structured(&retried)["version"], v + 2);
}

#[laravel::test]
async fn ac_mcp_22_a_summary_too_long_is_a_tool_result_with_the_problem() {
    let app = ux().await;
    let v = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            v,
            json!({ "summary": "a".repeat(301) }),
        ),
    )
    .await;

    let error = tool_error(&response);
    assert_eq!(error["kind"], "validation_failed", "{error:#}");
    let problems = error["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{error:#}");
    assert_eq!(problems[0]["path"], "summary");
    assert_eq!(problems[0]["key"], "validation.maxLength");
    assert_eq!(problems[0]["args"], json!({ "max": 300 }));
    assert_eq!(
        agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn ac_mcp_23_leaf_update_without_a_site_is_invalid_input_at_site() {
    let app = ux().await;

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        json!({ "leaf": uid(&app, "leaf.helloOxleaf"), "base_version": 1 }),
    )
    .await;

    let error = tool_error(&response);
    assert_eq!(error["kind"], "invalid_input", "{error:#}");
    let issues = error["issues"].as_array().expect("issues");
    assert!(
        issues
            .iter()
            .any(|issue| issue["pointer"] == "/site" && issue["code"] == "missing"),
        "{error:#}"
    );
}

#[laravel::test]
async fn ac_mcp_27_leaf_get_returns_the_dutch_document_its_status_version_and_can() {
    let app = ux().await;

    let detail = tool_leaf_get(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-nl").await;

    assert_eq!(detail["fields"]["title"], "Hallo Oxleaf", "{detail:#}");
    assert_eq!(detail["status"], "published");
    assert!(
        detail["version"]
            .as_u64()
            .is_some_and(|version| version >= 1),
        "{detail:#}"
    );
    assert_eq!(sorted_strings(&detail["can"]), ["edit", "view"]);
}

#[laravel::test]
async fn ac_mcp_28_leaf_search_finds_what_the_token_may_view_and_nothing_in_the_trash() {
    let app = ux().await;

    let hello = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_search",
        json!({ "q": "hello" }),
    )
    .await;
    let brand = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_search",
        json!({ "q": "brand" }),
    )
    .await;

    for response in [&hello, &brand] {
        assert_eq!(result(response)["isError"], false, "{:#}", response.message);
    }
    let hello = structured(&hello);
    let brand = structured(&brand);
    let items = |page: &Value| page["items"].as_array().expect("items").clone();
    assert!(
        items(&hello).iter().any(|item| {
            item["leaf"] == uid(&app, "leaf.helloOxleaf") && item["site"] == "demo-en"
        }),
        "{hello:#}"
    );
    let old_promo = uid(&app, "leaf.oldPromo");
    for item in items(&hello).iter().chain(&items(&brand)) {
        assert_ne!(item["site"], "brand-b-en", "{item}");
        assert_ne!(item["leaf"], old_promo, "{item}");
    }
    // The same query finds Brand B for `ada`, who may view it: the token's scope left it out.
    let ada = app
        .as_user("ada")
        .read_json("leaf_search", json!({ "q": "brand" }))
        .await
        .expect("ada may search");
    assert!(
        items(&ada).iter().any(|item| item["site"] == "brand-b-en"),
        "{ada:#}"
    );
}

/// `leaf_search` over `/mcp` answers what the read answers the token; `leaf_list` has no tool.
#[laravel::test]
async fn leaf_search_is_a_tool_and_leaf_list_is_not() {
    let app = ux().await;
    let input = json!({ "q": "generated", "per_page": 5, "page": 2 });

    let found = call_tool(&app, FIXTURE_AGENT_TOKEN, "leaf_search", input.clone()).await;
    let listed = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_list",
        json!({ "site": "demo-en", "panel": "news" }),
    )
    .await;

    assert_eq!(result(&found)["isError"], false, "{:#}", found.message);
    let read = app
        .as_token("token.contentAgent")
        .read_json("leaf_search", input)
        .await
        .expect("the agent may search");
    assert_eq!(structured(&found), read);
    assert_eq!(read["total"], 22);
    let error = rpc_error(&listed);
    assert_eq!(error["code"], -32602);
    assert_eq!(error["message"], "Unknown tool: leaf_list");
    let definition = tool(&agent_tools_list(&app).await, "leaf_search");
    assert_eq!(definition["annotations"], json!({ "readOnlyHint": true }));
    assert_eq!(definition["_meta"], json!({ "oxleaf/read": "leaf_search" }));
}

#[laravel::test]
async fn ac_mcp_37_an_accept_that_names_an_event_stream_first_still_gets_json() {
    let app = ux().await;

    let response = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .header("accept", "text/event-stream, application/json")
        .call(
            "tools/call",
            json!({
                "name": "leaf_get",
                "arguments": { "leaf": uid(&app, "leaf.about"), "site": "demo-en" },
            }),
        )
        .await;

    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    assert!(
        response
            .header("content-type")
            .is_some_and(|value| value.starts_with("application/json")),
        "{:?}",
        response.headers
    );
    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    assert_eq!(structured(&response)["leaf"], uid(&app, "leaf.about"));
}

#[laravel::test]
async fn ac_mcp_40_leaf_update_over_stdio_is_saved_as_the_token_with_the_source_mcp() {
    let app = ux().await;
    let client = app.mcp().token(FIXTURE_AGENT_TOKEN).stdio("starter");
    let read = client
        .call(
            "tools/call",
            json!({
                "name": "leaf_get",
                "arguments": { "leaf": uid(&app, "leaf.helloOxleaf"), "site": "demo-en" },
            }),
        )
        .await;
    let v = structured(&read)["version"].as_u64().expect("a version");

    let response = client
        .call(
            "tools/call",
            json!({
                "name": "leaf_update",
                "arguments": update_arguments(
                    &app,
                    "leaf.helloOxleaf",
                    "demo-en",
                    v,
                    json!({ "summary": "Over stdio" }),
                ),
            }),
        )
        .await;

    assert_eq!(response.http_status, None);
    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    assert_eq!(structured(&response)["version"], v + 1);
    let entries = audit(&app).await;
    let newest = serde_json::to_value(&entries.items[0]).expect("serializes");
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(newest["source"], "mcp");
    assert_eq!(newest["actor"]["kind"], "token");
    assert_eq!(newest["actor"]["token"], uid(&app, "token.contentAgent"));
}

/// The global middleware that trims strings and turns empty strings into null leaves the body of
/// `/mcp` alone: a `leaf_update` whose `fields` hold `"  x  "` and `""` stores both as sent, and
/// `leaf_get` returns them unchanged.
#[laravel::test]
async fn a_tool_call_body_reaches_the_dispatcher_untouched_by_the_input_middleware() {
    let app = ux().await;
    let v = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    let before = tool_leaf_get(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(before["fields"]["title"], "Hello Oxleaf", "{before:#}");

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            v,
            json!({ "summary": "  x  ", "title": "" }),
        ),
    )
    .await;

    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    let after = tool_leaf_get(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(after["version"], v + 1);
    assert_eq!(after["fields"]["summary"], "  x  ");
    assert_eq!(after["fields"]["title"], "");
}

#[laravel::test]
async fn ac_mcp_48_the_token_lists_and_calls_the_two_asset_read_tools() {
    let app = ux().await;

    let listed = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .call("tools/list", json!({}))
        .await;
    let team = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "asset_list",
        json!({ "folder": "images/team" }),
    )
    .await;
    let hero = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "asset_get",
        json!({ "asset": app.id("asset.heroMountains") }),
    )
    .await;

    let tools = result(&listed)["tools"].as_array().expect("tools");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name"))
        .collect();
    for expected in ["asset_get", "asset_list"] {
        assert!(names.contains(&expected), "{expected}: {names:?}");
        let tool = tools
            .iter()
            .find(|tool| tool["name"] == expected)
            .expect("listed");
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool:#}");
    }
    assert!(!names.contains(&"asset_usages"), "{names:?}");
    assert_eq!(result(&team)["isError"], false, "{:#}", team.message);
    let team = structured(&team);
    assert_eq!(team["total"], 1, "{team:#}");
    assert_eq!(team["items"][0]["filename"], "ada.jpg");
    assert_eq!(result(&hero)["isError"], false, "{:#}", hero.message);
    let hero = structured(&hero);
    assert_eq!(hero["filename"], "hero-mountains.jpg", "{hero:#}");
    assert_eq!(hero["width"], 2400);
}

#[laravel::test]
async fn the_library_actions_are_tools_for_a_token_with_edit_scopes_only() {
    let app = ux().await;
    let reader = eddies_view_token(&app).await;

    let agent = agent_tools_list(&app).await;
    let viewer = app.mcp().token(&reader).call("tools/list", json!({})).await;
    let created = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "folder_create",
        json!({ "folder": "press" }),
    )
    .await;

    let agent_tools = tools(&agent);
    for name in [
        "asset_create",
        "asset_move",
        "asset_update",
        "folder_create",
        "folder_delete",
    ] {
        let tool = agent_tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {:?}", names(&agent)));
        assert_eq!(tool["annotations"]["readOnlyHint"], false, "{tool:#}");
        assert_eq!(
            tool["annotations"]["destructiveHint"],
            name == "folder_delete",
            "{tool:#}"
        );
        assert!(!names(&viewer).contains(&name.to_owned()), "{name}");
    }
    assert!(!names(&agent).contains(&"asset_usages".to_owned()));
    assert_eq!(result(&created)["isError"], false, "{:#}", created.message);
    assert_eq!(structured(&created)["folder"]["path"], "press");
}

/// The `structuredContent` of a tool call with `secret` that must succeed.
async fn tool_ok(app: &TestApp, secret: &str, name: &str, arguments: Value) -> Value {
    let response = call_tool(app, secret, name, arguments).await;
    assert_eq!(
        result(&response)["isError"],
        false,
        "{name}: {:#}",
        response.message
    );
    structured(&response)
}

/// `ada` creates a token with `view` and `edit` on `demo-en` and returns its secret.
async fn adas_edit_token(app: &TestApp, name: &str) -> String {
    app.as_user("ada")
        .dispatch(CreateToken {
            name: name.to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(json!({ "demo-en": ["view", "edit"] })).expect("scopes"),
        })
        .await
        .expect("ada creates a token")
        .secret
}

/// The admin has a host of its own, which is neither `APP_URL` nor the host of a site: the upload
/// URL is on the origin the agent reached `/mcp` on.
#[laravel::test]
async fn ac_mcp_54_an_agent_uploads_an_image_and_uses_it_over_mcp_alone() {
    let app = ux_with(&[("OXLEAF_ADMIN_URL", "https://admin.oxleaf.test")]).await;
    let bytes = file("quad.png");

    let ticket = tool_ok(
        &app,
        FIXTURE_AGENT_TOKEN,
        "upload_url",
        json!({ "filename": "Share image.png", "size": bytes.len(), "folder": "images" }),
    )
    .await;
    let sent = put(&app, &ticket, bytes.clone()).await;
    let created = tool_ok(
        &app,
        FIXTURE_AGENT_TOKEN,
        "asset_create",
        json!({ "upload": ticket["upload"] }),
    )
    .await;
    let uploaded = audit(&app).await.items.remove(0);
    let asset = &created["asset"]["id"];
    let updated = tool_ok(
        &app,
        FIXTURE_AGENT_TOKEN,
        "asset_update",
        json!({
            "asset": asset,
            "base_version": created["asset"]["version"],
            "meta": { "demo-en": { "alt": "Four coloured squares" } },
        }),
    )
    .await;
    let version = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    tool_ok(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        json!({
            "leaf": uid(&app, "leaf.helloOxleaf"),
            "site": "demo-en",
            "base_version": version,
            "fields": { "hero_image": asset },
        }),
    )
    .await;

    let url = ticket["url"].as_str().expect("a URL");
    assert!(
        url.starts_with("https://admin.oxleaf.test/__oxleaf/assets/upload/"),
        "{url}"
    );
    assert_eq!(ticket["method"], "PUT", "{ticket:#}");
    assert_eq!(ticket["media_type"], "image/png", "{ticket:#}");
    assert_eq!(sent.status, 204, "{}", sent.text());
    assert_eq!(asset, &ticket["upload"], "{created:#}");
    assert_eq!(created["asset"]["filename"], "share-image.png");
    assert_eq!(created["asset"]["folder"], "images");
    assert_eq!(created["asset"]["width"], 800);
    assert_eq!(uploaded.code.as_str(), "asset_uploaded");
    assert_eq!(uploaded.source, Source::Mcp);
    assert_eq!(
        updated["asset"]["meta"]["demo-en"]["alt"], "Four coloured squares",
        "{updated:#}"
    );
    let leaf = tool_leaf_get(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(&leaf["fields"]["hero_image"], asset, "{leaf:#}");
}

#[laravel::test]
async fn ac_mcp_55_the_upload_tools_need_assets_upload_and_are_not_read_only() {
    let app = ux().await;
    let reader = eddies_view_token(&app).await;

    let agent = agent_tools_list(&app).await;
    let viewer = app.mcp().token(&reader).call("tools/list", json!({})).await;
    let asked = call_tool(
        &app,
        &reader,
        "upload_url",
        json!({ "filename": "quad.png", "size": 10 }),
    )
    .await;
    let created = call_tool(
        &app,
        &reader,
        "asset_create",
        json!({ "upload": uuid::Uuid::from_u128(1) }),
    )
    .await;

    for name in ["asset_create", "upload_url"] {
        assert_eq!(
            tool(&agent, name)["annotations"],
            json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }),
            "{name}"
        );
        assert!(!names(&viewer).contains(&name.to_owned()), "{name}");
    }
    for (name, response) in [("upload_url", &asked), ("asset_create", &created)] {
        let error = rpc_error(response);
        assert_eq!(error["code"], -32602, "{error:#}");
        assert_eq!(error["message"], format!("Unknown tool: {name}"));
    }
    assert_eq!(app.database().count("oxleaf_asset_uploads").await, 0);
}

/// Both tokens belong to `ada`: the upload is the token's, not its owner's.
#[laravel::test]
async fn ac_mcp_56_an_upload_that_another_token_asked_for_is_not_found() {
    let app = ux().await;
    let first = adas_edit_token(&app, "First").await;
    let second = adas_edit_token(&app, "Second").await;
    let bytes = file("quad.png");
    let ticket = tool_ok(
        &app,
        &first,
        "upload_url",
        json!({ "filename": "quad.png", "size": bytes.len() }),
    )
    .await;
    let sent = put(&app, &ticket, bytes).await;
    assert_eq!(sent.status, 204, "{}", sent.text());
    let upload = json!({ "upload": ticket["upload"] });

    let refused = call_tool(&app, &second, "asset_create", upload.clone()).await;
    let created = tool_ok(&app, &first, "asset_create", upload).await;

    assert_eq!(result(&refused)["isError"], true, "{:#}", refused.message);
    assert_eq!(structured(&refused)["error"]["kind"], "not_found");
    assert_eq!(created["asset"]["id"], ticket["upload"], "{created:#}");
}

/// "Given `ActionLabExt`, and `lab-editor` dispatched `CreateToken` named "Reader" with the scopes
/// `{ "lab-en": ["view"] }`": the app and the secret of "Reader".
async fn lab_ext_with_reader() -> (TestApp, String) {
    let app = action_lab_ext::app().await;
    let secret = app
        .as_user("lab-editor")
        .dispatch(CreateToken {
            name: "Reader".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(json!({ "lab-en": ["view"] })).expect("scopes"),
        })
        .await
        .expect("lab-editor creates a token")
        .secret;
    (app, secret)
}

#[laravel::test]
async fn ac_mcp_50_an_extensions_actions_and_reads_are_tools_listed_by_needs() {
    let (app, reader) = lab_ext_with_reader().await;

    let lab = app
        .mcp()
        .token(LAB_TOKEN)
        .call("tools/list", json!({}))
        .await;
    let read_only = app.mcp().token(&reader).call("tools/list", json!({})).await;

    let lab_names = names(&lab);
    assert!(
        lab_names.contains(&"kit_stamp_create".to_owned()),
        "{lab_names:?}"
    );
    assert!(
        lab_names.contains(&"kit_stamp_list".to_owned()),
        "{lab_names:?}"
    );
    assert!(
        !lab_names.contains(&"kit_stamp_refund".to_owned()),
        "{lab_names:?}"
    );
    let create = tool(&lab, "kit_stamp_create");
    assert_eq!(
        create["_meta"]["oxleaf/action"], "CreateStamp",
        "{create:#}"
    );
    let list = tool(&lab, "kit_stamp_list");
    assert_eq!(list["_meta"]["oxleaf/read"], "kit_stamp_list", "{list:#}");
    assert_eq!(list["annotations"]["readOnlyHint"], true, "{list:#}");

    let reader_names = names(&read_only);
    assert!(
        reader_names.contains(&"kit_stamp_list".to_owned()),
        "{reader_names:?}"
    );
    assert!(
        !reader_names.contains(&"kit_stamp_create".to_owned()),
        "{reader_names:?}"
    );
    assert!(
        !reader_names.contains(&"kit_stamp_refund".to_owned()),
        "{reader_names:?}"
    );
}

#[laravel::test]
async fn ac_mcp_51_an_extension_action_tool_dispatches_and_a_user_only_one_is_unknown() {
    let app = action_lab_ext::app().await;

    let created = call_tool(
        &app,
        LAB_TOKEN,
        "kit_stamp_create",
        json!({ "label": "Via MCP" }),
    )
    .await;
    assert_eq!(result(&created)["isError"], false, "{:#}", created.message);
    let stamp = structured(&created)["stamp"]
        .as_str()
        .expect("the stamp's id")
        .to_owned();
    let entries = audit(&app).await;
    let newest = serde_json::to_value(&entries.items[0]).expect("serializes");
    assert_eq!(newest["code"], "kit.stamp_created", "{newest:#}");
    assert_eq!(newest["source"], "mcp", "{newest:#}");
    assert_eq!(newest["actor"]["kind"], "token", "{newest:#}");
    let log_before = app.write_log().len();

    let refund = call_tool(
        &app,
        LAB_TOKEN,
        "kit_stamp_refund",
        json!({ "stamp": stamp }),
    )
    .await;

    let error = rpc_error(&refund);
    assert_eq!(error["code"], -32602, "{error:#}");
    assert_eq!(
        error["message"], "Unknown tool: kit_stamp_refund",
        "{error:#}"
    );
    // Nothing was dispatched: no audit entry, no write log entry, the stamp is not refunded.
    assert_eq!(audit(&app).await.total, entries.total);
    assert_eq!(app.write_log().len(), log_before);
    let rows = app
        .database()
        .query("SELECT refunded FROM kit_stamps", &[])
        .await;
    assert_eq!(rows.len(), 1);
    assert!(
        matches!(&rows[0]["refunded"], Value::Bool(false)) || rows[0]["refunded"] == 0,
        "{rows:?}"
    );
}

#[laravel::test]
async fn ac_mcp_52_extension_list_is_a_read_tool_of_every_token() {
    let (app, reader) = lab_ext_with_reader().await;

    let listed = app.mcp().token(&reader).call("tools/list", json!({})).await;
    let called = call_tool(&app, &reader, "extension_list", json!({})).await;

    let definition = tool(&listed, "extension_list");
    assert_eq!(
        definition["annotations"]["readOnlyHint"], true,
        "{definition:#}"
    );
    assert_eq!(
        definition["_meta"]["oxleaf/read"], "extension_list",
        "{definition:#}"
    );
    assert_eq!(result(&called)["isError"], false, "{:#}", called.message);
    let items = structured(&called)["items"].clone();
    let items = items.as_array().expect("items");
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["namespace"], "kit");
    assert_eq!(items[0]["tables"], json!(["kit_stamps"]));
}

#[laravel::test]
async fn ac_mcp_11_a_token_without_publish_does_not_know_the_tool_leaf_publish() {
    let app = ux().await;
    let v = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.contact", "demo-en").await;

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_publish",
        json!({
            "leaf": app.id("leaf.contact").to_string(),
            "site": "demo-en",
            "base_version": v,
        }),
    )
    .await;

    let error = rpc_error(&response);
    assert_eq!(error["code"], -32602, "{error:#}");
    assert_eq!(error["message"], "Unknown tool: leaf_publish");
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    let contact = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": app.id("leaf.contact").to_string(), "site": "demo-en" }),
        )
        .await
        .expect("ada reads contact");
    assert_eq!(contact["status"], "draft", "{contact:#}");
}

#[laravel::test]
async fn the_content_agent_lists_no_publishing_tool_and_a_publisher_lists_all_four() {
    let app = ux().await;
    let publisher = app
        .as_user("paula")
        .dispatch(oxleaf::auth::CreateToken {
            name: "Publisher".to_owned(),
            expires_in_days: Some(30),
            scopes: serde_json::from_value(json!({ "demo-en": ["view", "edit", "publish"] }))
                .expect("scopes"),
        })
        .await
        .expect("paula creates a publishing token");

    let agent = names(&agent_tools_list(&app).await);
    let listed = names(
        &app.mcp()
            .token(&publisher.secret)
            .call("tools/list", json!({}))
            .await,
    );

    for tool in [
        "leaf_publish",
        "leaf_unpublish",
        "leaf_schedule",
        "leaf_unschedule",
    ] {
        assert!(!agent.contains(&tool.to_owned()), "{tool}: {agent:?}");
        assert!(listed.contains(&tool.to_owned()), "{tool}: {listed:?}");
    }
    let response = app
        .mcp()
        .token(&publisher.secret)
        .call("tools/list", json!({}))
        .await;
    assert_eq!(
        tool(&response, "leaf_unpublish")["annotations"]["destructiveHint"],
        true
    );
    assert_eq!(
        tool(&response, "leaf_publish")["annotations"]["destructiveHint"],
        false
    );
    assert_eq!(
        tool(&response, "leaf_schedule")["_meta"][META_ACTION],
        "ScheduleLeaf"
    );
}

/// The secret of the "Cleanup bot" of AC-ACTION-13: `ada`'s token with every scope on every site.
async fn cleanup_bot_secret(app: &TestApp) -> String {
    let all = json!(["view", "edit", "publish", "delete"]);
    let created = app
        .as_user("ada")
        .dispatch_json(
            "token_create",
            json!({
                "name": "Cleanup bot",
                "scopes": { "demo-en": all, "demo-nl": all, "brand-b-en": all },
            }),
        )
        .await
        .expect("ada creates the cleanup bot");
    created["secret"].as_str().expect("a secret").to_owned()
}

#[laravel::test]
async fn ac_mcp_05_every_listed_tool_follows_the_naming_and_schema_rules() {
    let app = ux().await;
    let secret = cleanup_bot_secret(&app).await;
    let registry = app.resolve::<ActionRegistry>();

    let listed = app.mcp().token(&secret).call("tools/list", json!({})).await;

    let all = tools(&listed);
    assert!(!all.is_empty());
    for tool in &all {
        let name = tool["name"].as_str().expect("a name");
        assert!(name.len() <= 128, "{name}");
        let mut parts = name.split('_');
        assert!(
            parts.clone().count() >= 2
                && parts
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase())),
            "{name}"
        );
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{name}");
        let meta = tool["_meta"].as_object().expect("_meta");
        let marks = ["oxleaf/action", "oxleaf/read"]
            .iter()
            .filter(|key| meta.contains_key(**key))
            .count();
        assert_eq!(marks, 1, "{name}: {meta:?}");
    }
    let update = all
        .iter()
        .find(|tool| tool["_meta"]["oxleaf/action"] == "UpdateLeaf")
        .expect("the tool of UpdateLeaf");
    assert_eq!(update["name"], "leaf_update");
    assert_eq!(
        update["inputSchema"],
        registry
            .get("leaf_update")
            .expect("leaf_update")
            .input_schema
    );
    assert_eq!(
        tool(&listed, "leaf_get")["annotations"]["readOnlyHint"],
        true
    );
    assert_eq!(
        tool(&listed, "leaf_delete")["annotations"]["destructiveHint"],
        true
    );
}

#[laravel::test]
async fn ac_mcp_24_an_agent_trashes_and_restores_a_leaf() {
    let app = ux().await;
    let secret = cleanup_bot_secret(&app).await;
    let leaf = app.id("leaf.generated05").to_string();
    let get = json!({ "leaf": leaf, "site": "demo-en" });

    let deleted = call_tool(&app, &secret, "leaf_delete", json!({ "leaf": leaf })).await;
    let gone = call_tool(&app, &secret, "leaf_get", get.clone()).await;
    let restored = call_tool(&app, &secret, "leaf_restore", json!({ "leaf": leaf })).await;
    let back = call_tool(&app, &secret, "leaf_get", get).await;

    assert_eq!(result(&deleted)["isError"], false, "{:#}", deleted.message);
    assert_eq!(tool_error(&gone)["kind"], "not_found", "{:#}", gone.message);
    assert_eq!(
        result(&restored)["isError"],
        false,
        "{:#}",
        restored.message
    );
    assert_eq!(result(&back)["isError"], false, "{:#}", back.message);
    assert_eq!(
        structured(&back)["status"],
        "published",
        "{:#}",
        back.message
    );
}

#[laravel::test]
async fn ac_mcp_25_no_agent_can_empty_or_purge_the_trash() {
    let app = ux().await;
    let secret = cleanup_bot_secret(&app).await;
    let logged = app.write_log().len();

    let listed = app.mcp().token(&secret).call("tools/list", json!({})).await;
    let empty = call_tool(&app, &secret, "trash_empty", json!({})).await;
    let purge = call_tool(&app, &secret, "trash_item_purge", json!({})).await;

    for tool in tools(&listed) {
        let action = &tool["_meta"]["oxleaf/action"];
        assert!(
            action != "EmptyTrash" && action != "PurgeTrashItem",
            "{tool:#}"
        );
    }
    assert_eq!(rpc_error(&empty)["code"], -32602, "{:#}", empty.message);
    assert_eq!(rpc_error(&purge)["code"], -32602, "{:#}", purge.message);
    assert_eq!(app.write_log().len(), logged);
    let trash = crate::bin::trash_ids(&app, "ada").await;
    assert!(
        trash.contains(&app.id("leaf.oldPromo").to_string()),
        "{trash:?}"
    );
    assert!(
        trash.contains(&app.id("asset.oldBanner").to_string()),
        "{trash:?}"
    );
}

#[laravel::test]
async fn ac_mcp_29_tree_list_leaves_out_a_leaf_in_the_trash() {
    let app = ux().await;

    let answer = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "tree_list",
        json!({ "site": "demo-en", "parent": app.id("leaf.news").to_string() }),
    )
    .await;

    let content = structured(&answer);
    assert_eq!(content["total"], 25, "{content:#}");
    let items = content["items"].as_array().expect("items");
    assert_eq!(items.len(), 25);
    let old_promo = app.id("leaf.oldPromo").to_string();
    assert!(items.iter().all(|item| item["leaf"] != old_promo.as_str()));
}
