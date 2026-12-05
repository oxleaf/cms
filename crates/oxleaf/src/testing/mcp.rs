//! The MCP client of the test kit (docs/spec/harness.md 4.3, rule 7): `app.mcp()`.
//!
//! It posts one JSON-RPC message per [`call`](McpClient::call) to `/mcp` on the admin origin
//! through [`TestApp::request`], so a request passes the app's whole HTTP layer.
//!
//! - **Modern** (the default, MCP 2026-07-28; actions.md 12.3): the headers
//!   `MCP-Protocol-Version: 2026-07-28` and `Mcp-Method: <method>`, `Mcp-Name: <name>` for the
//!   methods whose name `rmcp` 3.12.1 requires in a header (`tools/call` and `prompts/get` from
//!   `params.name`, `resources/read` from `params.uri`), and in `params._meta` the protocol
//!   version (`io.modelcontextprotocol/protocolVersion`) and the client capabilities
//!   (`io.modelcontextprotocol/clientCapabilities`, `{}`), which a modern request must carry.
//! - **Legacy** ([`legacy`](McpClient::legacy), MCP 2025-11-25): the test sends `initialize`
//!   itself; every other message carries `MCP-Protocol-Version: 2025-11-25` and no `_meta`.
//!
//! Every request sends `Content-Type: application/json` and `Accept: application/json,
//! text/event-stream`, as a streamable HTTP client must. A method whose name starts with
//! `notifications/` is sent as a notification, without `id`. What the test sets with
//! [`header`](McpClient::header), and the members of `params._meta` it passes, win over the
//! client's own. The JSON-RPC `id` counts from 1 per client.
//!
//! - **Over standard input and output** ([`stdio`](McpClient::stdio), rule 7): the client starts
//!   `<app> oxleaf:mcp` through [`TestApp::bin`] at its first call, with `OXLEAF_TOKEN` set to its
//!   token, and keeps talking to that one process: each call writes one message as a line and
//!   reads lines until the answer with the same `id`. The process is the client's: it is killed
//!   when the client is dropped. Headers, `path` and `site` do not apply; `http_status` is `None`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use super::TestApp;
use super::bin::StdioProcess;

/// How long a call over standard input and output waits for its answer; it includes the boot of
/// the binary at the first call.
const STDIO_ANSWER_LIMIT: Duration = Duration::from_secs(60);

/// The protocol revision of a modern request.
pub const MODERN_VERSION: &str = "2026-07-28";
/// The protocol revision of a legacy client.
pub const LEGACY_VERSION: &str = "2025-11-25";
/// The `_meta` key of the protocol version of a modern request (MCP 2026-07-28).
pub const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
/// The `_meta` key of the client capabilities of a modern request (MCP 2026-07-28).
pub const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";

/// The client of `TestApp::mcp` (docs/spec/harness.md 4.3).
#[must_use = "a client sends nothing until `call` is awaited"]
pub struct McpClient<'a> {
    app: &'a TestApp,
    token: Option<String>,
    legacy: bool,
    headers: Vec<(String, String)>,
    path: String,
    site: Option<String>,
    next_id: AtomicU64,
    /// The fixture app whose `oxleaf:mcp` the calls go to, instead of `POST /mcp`.
    stdio: Option<String>,
    /// That app's process, started at the first call.
    process: Mutex<Option<StdioProcess>>,
}

/// One answer of [`McpClient::call`] (docs/spec/harness.md 4.3).
#[derive(Clone, Debug, PartialEq)]
pub struct McpResponse {
    /// The HTTP status; `None` over standard input and output.
    pub http_status: Option<u16>,
    /// The response headers in the order the app sent them, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body as JSON: the JSON-RPC message, or the error object Oxleaf answers before `rmcp`
    /// runs (`{ "error": { "kind", … } }`). `null` when the body is empty or not JSON, so it
    /// holds no JSON-RPC message.
    pub message: Value,
}

impl McpResponse {
    /// A response header's value; the name is case-insensitive. The first one when it repeats.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

impl<'a> McpClient<'a> {
    pub(crate) fn new(app: &'a TestApp) -> McpClient<'a> {
        McpClient {
            app,
            token: None,
            legacy: false,
            headers: Vec::new(),
            path: "/mcp".to_owned(),
            site: None,
            next_id: AtomicU64::new(1),
            stdio: None,
            process: Mutex::new(None),
        }
    }

    /// The agent token secret every request carries as `Authorization: Bearer <secret>`.
    pub fn token(mut self, secret: &str) -> Self {
        self.token = Some(secret.to_owned());
        self
    }

    /// The 2025-11-25 era: the test sends `initialize` itself. The default is 2026-07-28.
    pub fn legacy(mut self) -> Self {
        self.legacy = true;
        self
    }

    /// A request header every request carries. It replaces the client's own header of the same
    /// name, and a later value replaces an earlier one.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The path and query the requests go to: `/mcp` by default, `/mcp?token=…` to show that a
    /// query is never read. An addition to the kit of docs/spec/harness.md 4.3.
    pub fn path(mut self, path: &str) -> Self {
        path.clone_into(&mut self.path);
        self
    }

    /// The requests go to the host and prefix of a site instead of the admin origin, as
    /// [`TestRequest::site`](super::TestRequest::site) sends them. An addition to the kit of
    /// docs/spec/harness.md 4.3.
    pub fn site(mut self, handle: &str) -> Self {
        self.site = Some(handle.to_owned());
        self
    }

    /// The calls go through `<app> oxleaf:mcp` over standard input and output, with
    /// `OXLEAF_TOKEN` set to the client's token, instead of `POST /mcp` (docs/spec/harness.md 4.3
    /// rule 7). The process starts at the first call.
    pub fn stdio(mut self, app: &str) -> Self {
        self.stdio = Some(app.to_owned());
        self
    }

    /// Sends one JSON-RPC message with `method` and `params` (an object, or `null` for none) and
    /// reads the answer. A notification has no answer over standard input and output: its
    /// `message` is `null` there.
    ///
    /// # Panics
    ///
    /// Panics when `params` is neither an object nor `null`, and as
    /// [`TestRequest::send`](super::TestRequest::send). Over standard input and output it panics
    /// when no answer arrives within 60 seconds.
    pub async fn call(&self, method: &str, params: Value) -> McpResponse {
        let notification = method.starts_with("notifications/");
        let params = self.params(method, params);
        let mut message = Map::new();
        message.insert("jsonrpc".to_owned(), json!("2.0"));
        let id = (!notification).then(|| self.next_id.fetch_add(1, Ordering::SeqCst));
        if let Some(id) = id {
            message.insert("id".to_owned(), json!(id));
        }
        message.insert("method".to_owned(), json!(method));
        if let Some(params) = &params {
            message.insert("params".to_owned(), params.clone());
        }
        if let Some(app) = &self.stdio {
            return self
                .call_stdio(app, method, &Value::Object(message), id)
                .await;
        }

        let mut request = self
            .app
            .request("POST", &self.path)
            .json(Value::Object(message))
            .header("accept", "application/json, text/event-stream");
        if let Some(site) = &self.site {
            request = request.site(site);
        }
        if let Some(token) = &self.token {
            request = request.bearer(token);
        }
        if self.legacy {
            if method != "initialize" {
                request = request.header("mcp-protocol-version", LEGACY_VERSION);
            }
        } else {
            request = request
                .header("mcp-protocol-version", MODERN_VERSION)
                .header("mcp-method", method);
            if let Some(name) = header_name(method, params.as_ref()) {
                request = request.header("mcp-name", &name);
            }
        }
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }

        let response = request.send().await;
        let message = if response.body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&response.body).unwrap_or(Value::Null)
        };
        McpResponse {
            http_status: Some(response.status),
            headers: response.headers,
            message,
        }
    }

    /// One message over standard input and output: written as a line to the client's process,
    /// then the lines it writes are read until the answer whose `id` is `id`.
    async fn call_stdio(
        &self,
        app: &str,
        method: &str,
        message: &Value,
        id: Option<u64>,
    ) -> McpResponse {
        let mut process = self.process.lock().await;
        if process.is_none() {
            let mut command = self.app.bin(app).args(&["oxleaf:mcp"]);
            if let Some(token) = &self.token {
                command = command.env("OXLEAF_TOKEN", token);
            }
            *process = Some(command.spawn_stdio().await);
        }
        let process = process.as_mut().expect("started above");
        process.write_line(&message.to_string()).await;
        let answer = match id {
            None => Value::Null,
            Some(id) => loop {
                let Some(line) = process.read_line(STDIO_ANSWER_LIMIT).await else {
                    panic!(
                        "no answer to {method} over standard input and output within \
                         {STDIO_ANSWER_LIMIT:?}; standard output: {:?}; standard error: {:?}",
                        process.stdout(),
                        process.stderr()
                    );
                };
                let value: Value = serde_json::from_str(&line).unwrap_or_else(|error| {
                    panic!("a line of standard output is no JSON ({error}): {line:?}")
                });
                if value["id"] == json!(id) {
                    break value;
                }
            },
        };
        McpResponse {
            http_status: None,
            headers: Vec::new(),
            message: answer,
        }
    }

    /// The `params` of a message: the test's, with the `_meta` of a modern request merged in
    /// under the test's own members.
    fn params(&self, method: &str, params: Value) -> Option<Value> {
        let mut params = match params {
            Value::Null => None,
            Value::Object(object) => Some(object),
            other => panic!("the params of {method} must be an object or null, not {other}"),
        };
        if self.legacy || method.starts_with("notifications/") {
            return params.map(Value::Object);
        }
        let object = params.get_or_insert_with(Map::new);
        let meta = object
            .entry("_meta")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(meta) = meta {
            meta.entry(META_PROTOCOL_VERSION)
                .or_insert_with(|| json!(MODERN_VERSION));
            meta.entry(META_CLIENT_CAPABILITIES)
                .or_insert_with(|| json!({}));
        }
        params.map(Value::Object)
    }
}

/// The value of `Mcp-Name` for a method whose name goes into a header (MCP 2026-07-28, as
/// `rmcp` 3.12.1 checks it).
fn header_name(method: &str, params: Option<&Value>) -> Option<String> {
    let key = match method {
        "tools/call" | "prompts/get" => "name",
        "resources/read" | "resources/subscribe" | "resources/unsubscribe" => "uri",
        _ => return None,
    };
    params?.get(key)?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_header_comes_from_the_name_or_the_uri() {
        let params = json!({ "name": "leaf_get", "uri": "oxleaf://x" });

        assert_eq!(
            header_name("tools/call", Some(&params)).as_deref(),
            Some("leaf_get")
        );
        assert_eq!(
            header_name("resources/read", Some(&params)).as_deref(),
            Some("oxleaf://x")
        );
        assert_eq!(header_name("tools/list", Some(&params)), None);
        assert_eq!(header_name("tools/call", None), None);
    }

    #[test]
    fn a_response_reads_its_headers_without_regard_to_case() {
        let response = McpResponse {
            http_status: Some(401),
            headers: vec![("www-authenticate".to_owned(), "Bearer".to_owned())],
            message: Value::Null,
        };

        assert_eq!(response.header("WWW-Authenticate"), Some("Bearer"));
        assert_eq!(response.header("mcp-session-id"), None);
    }
}
