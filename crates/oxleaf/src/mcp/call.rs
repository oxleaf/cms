//! Calling a tool (docs/spec/actions.md 12.6).
//!
//! 1. A name outside the principal's tool set (it does not exist, it is withheld, or the token may
//!    not use it) is the JSON-RPC error -32602 `Unknown tool: <name>`, and nothing is dispatched
//!    (TC-ACTIONS-09).
//! 2. Otherwise `arguments` (or `{}` when absent) is the input of `Dispatcher::dispatch_json` or
//!    `ReadRegistry::run_json`, as the principal of the request. The dispatcher authorizes again.
//! 3. Success: `isError: false`, `structuredContent` the output, and one text item holding the same
//!    object as compact JSON.
//! 4. Failure: every `oxleaf::Error` becomes `isError: true`, `structuredContent` the error's
//!    `to_json()`, and one text item: the message, a newline, and `to_json()` as compact JSON.
//! 5. A `StaleVersion` of a leaf action carries the message `The working draft is at version
//!    <current>, not <base>. Read the leaf again and retry with base_version <current>.`

use rmcp::ErrorData as McpError;
use rmcp::model::{CallToolResult, ContentBlock, JsonObject};
use serde_json::Value;

use super::tools::{ToolEntry, tool_set};
use crate::action::{
    ActionRegistry, Dispatcher, Error, ErrorData, ErrorKind, Permission, Principal, ReadRegistry,
};

/// What a call runs with: the registries and the dispatcher of the app.
pub(crate) struct Registries<'a> {
    pub(crate) actions: &'a ActionRegistry,
    pub(crate) reads: &'a ReadRegistry,
    pub(crate) dispatcher: &'a Dispatcher,
}

/// Calls the tool `name` with `arguments` as `principal`.
///
/// # Errors
///
/// The JSON-RPC error -32602 `Unknown tool: <name>` for a name outside the principal's tool set.
/// Every error of the dispatch or the read is a tool result with `isError: true` instead.
pub(crate) async fn call(
    registries: &Registries<'_>,
    principal: &Principal,
    name: &str,
    arguments: Option<JsonObject>,
) -> Result<CallToolResult, McpError> {
    let tools = tool_set(
        registries.actions,
        registries.reads,
        registries.dispatcher.access(),
        principal,
    )
    .await;
    let Some(tool) = tools.into_iter().find(|tool| tool.name() == name) else {
        return Err(unknown_tool(name));
    };
    let input = Value::Object(arguments.unwrap_or_default());
    let outcome = match tool {
        ToolEntry::Action(entry) => {
            let base = input.get("base_version").and_then(Value::as_u64);
            let leaf_action = entry
                .meta
                .needs
                .iter()
                .any(|need| matches!(need, Permission::Leaf(_)));
            registries
                .dispatcher
                .dispatch_json(principal, entry.meta.wire_name, input)
                .await
                .map_err(|error| {
                    if leaf_action {
                        stale_message(error, base)
                    } else {
                        error
                    }
                })
        }
        ToolEntry::Read(entry) => {
            registries
                .reads
                .run_json(principal, entry.meta.name, input)
                .await
        }
    };
    Ok(tool_result(outcome))
}

/// The JSON-RPC error of a name outside the tool set (12.6 rule 1).
pub(crate) fn unknown_tool(name: &str) -> McpError {
    McpError::invalid_params(format!("Unknown tool: {name}"), None)
}

/// The tool result of a dispatch or a read (12.6 rules 3 and 4).
pub(crate) fn tool_result(outcome: Result<Value, Error>) -> CallToolResult {
    match outcome {
        // `structured` puts the same object, as compact JSON, into one text item.
        Ok(output) => CallToolResult::structured(output),
        Err(error) => {
            let json = error.to_json();
            // The message as the wire carries it: `Internal error.` for an internal error.
            let message = json["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let text = format!("{message}\n{json}");
            let mut result = CallToolResult::structured_error(json);
            result.content = vec![ContentBlock::text(text)];
            result
        }
    }
}

/// The message of a leaf action's `StaleVersion` (12.6 rule 5, D-EDIT-25), when the call named
/// the `base_version` it was stale against. Any other error is returned as it is.
pub(crate) fn stale_message(mut error: Error, base: Option<u64>) -> Error {
    if error.kind != ErrorKind::StaleVersion {
        return error;
    }
    let (
        ErrorData::StaleVersion {
            current_version, ..
        },
        Some(base),
    ) = (&error.data, base)
    else {
        return error;
    };
    error.message = format!(
        "The working draft is at version {current_version}, not {base}. Read the leaf again and \
         retry with base_version {current_version}."
    );
    error
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use serde_json::json;

    use super::*;
    use crate::audit::{ActorKind, ActorRef};
    use crate::id::UserId;
    use crate::storage::Version;

    fn stale(current: u64) -> Error {
        Error::new(
            ErrorKind::StaleVersion,
            "The working draft changed since version 7.",
            ErrorData::StaleVersion {
                current_version: Version::new(current).expect("a version"),
                actor: ActorRef {
                    kind: ActorKind::User,
                    user: Some(UserId::new()),
                    token: None,
                    name: Some("Eddie Editor".to_owned()),
                    token_name: None,
                },
                at: "2026-12-01T12:00:00Z"
                    .parse::<DateTime<Utc>>()
                    .expect("a time"),
            },
        )
    }

    fn text(result: &CallToolResult) -> String {
        match result.content.as_slice() {
            [ContentBlock::Text(text)] => text.text.clone(),
            other => panic!("one text item expected: {other:?}"),
        }
    }

    #[test]
    fn a_success_carries_the_output_as_structured_content_and_as_compact_json_text() {
        let output = json!({ "leaf": "x", "version": 2, "nested": { "a": [1, 2] } });

        let result = tool_result(Ok(output.clone()));

        assert_eq!(result.is_error, Some(false));
        assert_eq!(result.structured_content, Some(output.clone()));
        let text = text(&result);
        assert_eq!(text, output.to_string());
        assert_eq!(serde_json::from_str::<Value>(&text).expect("JSON"), output);
    }

    #[test]
    fn a_failure_carries_the_error_json_and_the_message_line_before_it() {
        let error = Error::new(
            ErrorKind::PermissionDenied,
            "Denied.",
            ErrorData::PermissionDenied {
                permission: Some("edit".to_owned()),
                site: Some("demo-en".to_owned()),
                reason: None,
            },
        );
        let json = error.to_json();

        let result = tool_result(Err(error));

        assert_eq!(result.is_error, Some(true));
        assert_eq!(result.structured_content, Some(json.clone()));
        assert_eq!(text(&result), format!("Denied.\n{json}"));
    }

    #[test]
    fn an_internal_failure_says_only_internal_error() {
        let error = Error::new(ErrorKind::Internal, "the database is gone", ErrorData::None);

        let result = tool_result(Err(error));

        assert_eq!(
            result.structured_content,
            Some(json!({ "error": { "kind": "internal", "message": "Internal error." } }))
        );
        assert_eq!(
            text(&result),
            "Internal error.\n{\"error\":{\"kind\":\"internal\",\"message\":\"Internal error.\"}}"
        );
    }

    #[test]
    fn a_stale_version_of_a_leaf_action_names_the_current_and_the_base_version() {
        let error = stale_message(stale(8), Some(7));

        assert_eq!(
            error.message,
            "The working draft is at version 8, not 7. Read the leaf again and retry with \
             base_version 8."
        );
        assert_eq!(error.to_json()["error"]["current_version"], json!(8));
        let result = tool_result(Err(error));
        assert!(text(&result).contains("retry with base_version 8"));
    }

    #[test]
    fn other_errors_and_a_call_without_a_base_version_keep_their_message() {
        assert_eq!(
            stale_message(stale(8), None).message,
            "The working draft changed since version 7."
        );
        let denied = Error::new(ErrorKind::PermissionDenied, "Denied.", ErrorData::None);
        assert_eq!(stale_message(denied, Some(7)).message, "Denied.");
    }

    #[test]
    fn an_unknown_tool_is_the_json_rpc_error_32602() {
        let error = unknown_tool("leaf_publish");

        assert_eq!(error.code.0, -32602);
        assert_eq!(error.message, "Unknown tool: leaf_publish");
    }
}
