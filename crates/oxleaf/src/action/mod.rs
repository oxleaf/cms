//! The action layer (docs/spec/actions.md).
//!
//! The storage slice brings only the shared error type of actions.md 4.1: [`Error`],
//! [`ErrorKind`] (re-exported at the crate root), [`ErrorData`] and [`InputIssue`], and the
//! [`Source`] of a write (2.1). The action trait, the registries, the dispatcher, principals,
//! events and the write log arrive with the slices that own them.

use std::fmt;

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};

use crate::audit::ActorRef;
use crate::schema::Problem;
use crate::storage::Version;

/// The one typed error of every failed action or read (docs/spec/actions.md 4.1).
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    /// English, one sentence, for developers, logs and agents; never shown by the admin.
    pub message: String,
    pub data: ErrorData,
}

/// The error kinds of docs/spec/architecture.md 5.10.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    InvalidInput,
    Unauthenticated,
    PermissionDenied,
    NotFound,
    StaleVersion,
    InUse,
    Conflict,
    Trashed,
    ValidationFailed,
    NotAllowedHere,
    RateLimited,
    Unavailable,
    Internal,
}

impl ErrorKind {
    /// The wire form, snake case: `"stale_version"`.
    #[must_use]
    pub fn wire(&self) -> &'static str {
        self.row().0
    }

    /// The HTTP status of the kind: 409 for `StaleVersion`.
    #[must_use]
    pub fn http_status(&self) -> u16 {
        self.row().1
    }

    /// The CLI exit code of the kind: 6 for `StaleVersion`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        self.row().2
    }

    /// The row of the table in docs/spec/architecture.md 5.10.
    const fn row(self) -> (&'static str, u16, u8) {
        match self {
            ErrorKind::InvalidInput => ("invalid_input", 400, 2),
            ErrorKind::Unauthenticated => ("unauthenticated", 401, 3),
            ErrorKind::PermissionDenied => ("permission_denied", 403, 4),
            ErrorKind::NotFound => ("not_found", 404, 5),
            ErrorKind::StaleVersion => ("stale_version", 409, 6),
            ErrorKind::InUse => ("in_use", 409, 6),
            ErrorKind::Conflict => ("conflict", 409, 6),
            ErrorKind::Trashed => ("trashed", 410, 6),
            ErrorKind::ValidationFailed => ("validation_failed", 422, 7),
            ErrorKind::NotAllowedHere => ("not_allowed_here", 422, 7),
            ErrorKind::RateLimited => ("rate_limited", 429, 8),
            ErrorKind::Unavailable => ("unavailable", 503, 1),
            ErrorKind::Internal => ("internal", 500, 1),
        }
    }
}

/// The payload of an error (docs/spec/actions.md 4.2).
#[derive(Clone, Debug, PartialEq)]
pub enum ErrorData {
    None,
    InvalidInput {
        issues: Vec<InputIssue>,
    },
    PermissionDenied {
        permission: Option<String>,
        site: Option<String>,
        reason: Option<String>,
    },
    NotFound {
        resource: String,
        id: Option<String>,
    },
    StaleVersion {
        current_version: Version,
        actor: ActorRef,
        at: DateTime<Utc>,
    },
    InUse {
        usages: Vec<Value>,
        total: u32,
    },
    Conflict {
        reason: String,
        details: Value,
    },
    Trashed {
        trashed_by: ActorRef,
        trashed_at: DateTime<Utc>,
    },
    ValidationFailed {
        problems: Vec<Problem>,
    },
    NotAllowedHere {
        reason: String,
        details: Value,
    },
    RateLimited {
        retry_after_seconds: u32,
    },
}

/// One problem of an `invalid_input` error: a JSON Pointer (RFC 6901) into the input (`""` for
/// the whole input), a code (`missing`, `unknown_field`, `type`, `format`, `enum`, `range`,
/// `unknown_content_type`) and a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputIssue {
    pub pointer: String,
    pub code: String,
    pub message: String,
}

/// The channel of a write (docs/spec/actions.md 2.1, architecture.md 5.6). Wire form: `admin`,
/// `cli`, `mcp`, `scheduler`.
///
/// The storage slice brings the type alone, for the seed writer of the test kit
/// (docs/spec/harness.md 7.2); principals arrive with the action layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Admin,
    Cli,
    Mcp,
    Scheduler,
}

impl Source {
    /// The wire form: `"admin"`, `"cli"`, `"mcp"` or `"scheduler"`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Source::Admin => "admin",
            Source::Cli => "cli",
            Source::Mcp => "mcp",
            Source::Scheduler => "scheduler",
        }
    }
}

impl From<Source> for crate::storage::StampSource {
    fn from(source: Source) -> Self {
        match source {
            Source::Admin => Self::Admin,
            Source::Cli => Self::Cli,
            Source::Mcp => Self::Mcp,
            Source::Scheduler => Self::Scheduler,
        }
    }
}

/// The message of every `internal` error on the wire (docs/spec/actions.md 4.2).
const INTERNAL_MESSAGE: &str = "Internal error.";

impl Error {
    /// An error with a message and a payload.
    pub fn new(kind: ErrorKind, message: impl Into<String>, data: ErrorData) -> Error {
        Error {
            kind,
            message: message.into(),
            data,
        }
    }

    /// The JSON form (docs/spec/actions.md 4.3): one object with the single key `error`, whose
    /// members are `kind`, `message` and the payload members. Times are RFC 3339 UTC strings.
    /// An `internal` error carries the message `Internal error.` and nothing else.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut error = Map::new();
        error.insert("kind".to_owned(), Value::from(self.kind.wire()));
        let message = if self.kind == ErrorKind::Internal {
            INTERNAL_MESSAGE
        } else {
            self.message.as_str()
        };
        error.insert("message".to_owned(), Value::from(message));
        if self.kind != ErrorKind::Internal {
            self.data.members(&mut error);
        }
        json!({ "error": error })
    }
}

impl ErrorData {
    /// Adds the payload members beside `kind` and `message`.
    fn members(&self, out: &mut Map<String, Value>) {
        let mut put = |key: &str, value: Value| {
            out.insert(key.to_owned(), value);
        };
        match self {
            ErrorData::None => {}
            ErrorData::InvalidInput { issues } => put(
                "issues",
                issues
                    .iter()
                    .map(|issue| {
                        json!({
                            "pointer": issue.pointer,
                            "code": issue.code,
                            "message": issue.message,
                        })
                    })
                    .collect(),
            ),
            ErrorData::PermissionDenied {
                permission,
                site,
                reason,
            } => {
                for (key, value) in [
                    ("permission", permission),
                    ("site", site),
                    ("reason", reason),
                ] {
                    if let Some(value) = value {
                        put(key, Value::from(value.as_str()));
                    }
                }
            }
            ErrorData::NotFound { resource, id } => {
                put("resource", Value::from(resource.as_str()));
                if let Some(id) = id {
                    put("id", Value::from(id.as_str()));
                }
            }
            ErrorData::StaleVersion {
                current_version,
                actor,
                at,
            } => {
                put("current_version", Value::from(current_version.get()));
                put("actor", actor_json(actor));
                put("at", Value::from(time_text(*at)));
            }
            ErrorData::InUse { usages, total } => {
                put("usages", Value::Array(usages.clone()));
                put("total", Value::from(*total));
            }
            ErrorData::Conflict { reason, details }
            | ErrorData::NotAllowedHere { reason, details } => {
                put("reason", Value::from(reason.as_str()));
                put("details", details.clone());
            }
            ErrorData::Trashed {
                trashed_by,
                trashed_at,
            } => {
                put("trashed_by", actor_json(trashed_by));
                put("trashed_at", Value::from(time_text(*trashed_at)));
            }
            ErrorData::ValidationFailed { problems } => put(
                "problems",
                serde_json::to_value(problems).unwrap_or_else(|_| Value::Array(Vec::new())),
            ),
            ErrorData::RateLimited {
                retry_after_seconds,
            } => put("retry_after_seconds", Value::from(*retry_after_seconds)),
        }
    }
}

/// An `ActorRef` in its JSON form; it serializes without failing.
fn actor_json(actor: &ActorRef) -> Value {
    serde_json::to_value(actor).unwrap_or(Value::Null)
}

/// An RFC 3339 UTC time with the `Z` suffix and no more fraction digits than it needs.
fn time_text(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.wire(), self.message)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::ActorKind;

    #[test]
    fn the_json_form_puts_the_payload_beside_kind_and_message() {
        let user = "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("an id");
        let error = Error::new(
            ErrorKind::StaleVersion,
            "The working draft changed since version 7.",
            ErrorData::StaleVersion {
                current_version: Version::new(8).expect("a version"),
                actor: ActorRef {
                    kind: ActorKind::User,
                    user: Some(user),
                    name: Some("Eddie Editor".to_owned()),
                    token: None,
                    token_name: None,
                },
                at: "2026-12-01T12:00:00Z".parse().expect("a time"),
            },
        );

        assert_eq!(
            error.to_json(),
            json!({
                "error": {
                    "kind": "stale_version",
                    "message": "The working draft changed since version 7.",
                    "current_version": 8,
                    "actor": { "kind": "user", "user": user.to_string(), "name": "Eddie Editor" },
                    "at": "2026-12-01T12:00:00Z"
                }
            })
        );
    }

    #[test]
    fn an_internal_error_says_nothing_more() {
        let error = Error::new(
            ErrorKind::Internal,
            "connection refused",
            ErrorData::NotFound {
                resource: "leaf".to_owned(),
                id: None,
            },
        );

        assert_eq!(
            error.to_json(),
            json!({ "error": { "kind": "internal", "message": "Internal error." } })
        );
    }
}
