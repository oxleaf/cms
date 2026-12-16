//! The error model: the one typed error of every failed action or read, its payload per kind and
//! its JSON form, and the HTTP status and the CLI exit code of each kind.

use std::fmt;
use std::sync::Arc;

use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use crate::audit::ActorRef;
use crate::schema::Problem;
use crate::storage::Version;

/// The one typed error of every failed action or read.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    /// The kind, which fixes the wire name, the HTTP status and the CLI exit code.
    pub kind: ErrorKind,
    /// English, one sentence, for developers, logs and agents; never shown by the admin.
    pub message: String,
    /// The payload of the kind; [`ErrorData::None`] when the kind carries none.
    pub data: ErrorData,
    /// The framework's error an `internal` error was made from with [`Error::framework`].
    framework: Option<FrameworkError>,
}

/// The framework's error an [`Error`] keeps for the framework's error handler. Two are equal when
/// they are the same error, so an [`Error`] equals its clone.
#[derive(Clone, Debug)]
struct FrameworkError(Arc<laravel::Error>);

impl PartialEq for FrameworkError {
    fn eq(&self, other: &FrameworkError) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The error kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// `invalid_input`: the input does not match the input schema of the action or read.
    InvalidInput,
    /// `unauthenticated`: the request carries no valid session or token.
    Unauthenticated,
    /// `permission_denied`: the principal does not hold the permission the call needs.
    PermissionDenied,
    /// `not_found`: the resource the call names does not exist.
    NotFound,
    /// `stale_version`: the target has changed since the base version the call gave.
    StaleVersion,
    /// `in_use`: the target is still used elsewhere.
    InUse,
    /// `conflict`: the call clashes with the current state, such as a slug that is taken.
    Conflict,
    /// `trashed`: the target is in the trash.
    Trashed,
    /// `validation_failed`: the content breaks rules of the content model.
    ValidationFailed,
    /// `not_allowed_here`: the call is valid but not allowed at this place, such as a move into
    /// another site group.
    NotAllowedHere,
    /// `rate_limited`: too many calls; retry after the given number of seconds.
    RateLimited,
    /// `unavailable`: a service or limit is temporarily in the way, such as a time limit or a busy
    /// worker; retrying later may succeed.
    Unavailable,
    /// `internal`: an unexpected failure; the wire shows only `Internal error.`.
    Internal,
}

impl ErrorKind {
    /// Every error kind, in the order of its declaration (and of `row`).
    pub const ALL: [ErrorKind; 13] = [
        ErrorKind::InvalidInput,
        ErrorKind::Unauthenticated,
        ErrorKind::PermissionDenied,
        ErrorKind::NotFound,
        ErrorKind::StaleVersion,
        ErrorKind::InUse,
        ErrorKind::Conflict,
        ErrorKind::Trashed,
        ErrorKind::ValidationFailed,
        ErrorKind::NotAllowedHere,
        ErrorKind::RateLimited,
        ErrorKind::Unavailable,
        ErrorKind::Internal,
    ];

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

    /// The HTTP status and the CLI exit code of the kind.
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

/// The payload of an error.
#[derive(Clone, Debug, PartialEq)]
pub enum ErrorData {
    /// No payload: the JSON form has only `kind` and `message`.
    None,
    /// The payload of `invalid_input`.
    InvalidInput {
        /// The problems with the input, at least one.
        issues: Vec<InputIssue>,
    },
    /// The payload of `permission_denied`; each member is left out of the JSON form when `None`.
    PermissionDenied {
        /// The leaf action or capability the principal lacks: `"publish"`, `"assets.edit"`;
        /// `None` when no single permission is missing.
        permission: Option<String>,
        /// The handle of the site the permission was needed on, when it was needed on one site.
        site: Option<String>,
        /// Why it was denied beyond a missing permission: `"user_only"`, `"escalation"`.
        reason: Option<String>,
    },
    /// The payload of `not_found`.
    NotFound {
        /// What was not found: `"leaf"`, `"asset"`, `"action"`.
        resource: String,
        /// The identifier that was asked for, when the call gave one.
        id: Option<String>,
    },
    /// The payload of `stale_version`: the state to read again before a retry.
    StaleVersion {
        /// The version the target is at now.
        current_version: Version,
        /// Who made the last change.
        actor: ActorRef,
        /// When the last change was made; an RFC 3339 UTC string on the wire.
        at: Timestamp,
    },
    /// The payload of `in_use`.
    InUse {
        /// The usages that hold the target, one JSON object each, possibly a first page only.
        usages: Vec<Value>,
        /// The number of usages in all.
        total: u32,
    },
    /// The payload of `conflict`.
    Conflict {
        /// The reason in snake case: `"slug_taken"`, `"not_published"`.
        reason: String,
        /// The facts behind the reason, as a JSON object.
        details: Value,
    },
    /// The payload of `trashed`.
    Trashed {
        /// Who moved the target to the trash.
        trashed_by: ActorRef,
        /// When the target was moved to the trash; an RFC 3339 UTC string on the wire.
        trashed_at: Timestamp,
    },
    /// The payload of `validation_failed`.
    ValidationFailed {
        /// The problems that block saving, at least one.
        problems: Vec<Problem>,
    },
    /// The payload of `not_allowed_here`.
    NotAllowedHere {
        /// The reason in snake case: `"other_site_group"`, `"home_fixed"`.
        reason: String,
        /// The facts behind the reason, as a JSON object.
        details: Value,
    },
    /// The payload of `rate_limited`.
    RateLimited {
        /// The seconds to wait before a retry; also sent as the `Retry-After` header.
        retry_after_seconds: u32,
    },
}

/// One problem of an `invalid_input` error: a JSON Pointer (RFC 6901) into the input (`""` for
/// the whole input), a code (`missing`, `unknown_field`, `type`, `format`, `enum`, `range`,
/// `unknown_content_type`) and a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputIssue {
    /// The JSON Pointer into the input: `"/title"`, or `""` for the whole input.
    pub pointer: String,
    /// The issue code: `"missing"`, `"unknown_field"`, `"type"` and so on.
    pub code: String,
    /// English, one sentence, for developers and agents.
    pub message: String,
}

/// The message of every `internal` error on the wire.
pub(crate) const INTERNAL_MESSAGE: &str = "Internal error.";

impl Error {
    /// An error with a message and a payload.
    pub fn new(kind: ErrorKind, message: impl Into<String>, data: ErrorData) -> Error {
        Error {
            kind,
            message: message.into(),
            data,
            framework: None,
        }
    }

    /// An `internal` error that keeps a failure of the framework, such as the located
    /// `TemplateError` of a view, whose message becomes the cause. [`into_http`](Self::into_http)
    /// hands that error back to the framework unchanged, so it is reported once and a request in
    /// debug mode gets the framework's debug page (for a view, its source around the line); in
    /// production the answer is the framework's plain 500.
    #[must_use]
    pub fn framework(error: laravel::Error) -> Error {
        Error {
            kind: ErrorKind::Internal,
            message: format!("{error:#}"),
            data: ErrorData::None,
            framework: Some(FrameworkError(Arc::new(error))),
        }
    }

    /// An `invalid_input` error with one issue.
    #[must_use]
    pub fn invalid_input(pointer: &str, code: &str, message: impl Into<String>) -> Error {
        let message = message.into();
        Error::new(
            ErrorKind::InvalidInput,
            message.clone(),
            ErrorData::InvalidInput {
                issues: vec![InputIssue {
                    pointer: pointer.to_owned(),
                    code: code.to_owned(),
                    message,
                }],
            },
        )
    }

    /// A `not_found` error for a resource with its identifier.
    #[must_use]
    pub fn not_found(resource: &str, id: impl Into<String>) -> Error {
        let id = id.into();
        Error::new(
            ErrorKind::NotFound,
            format!("There is no {resource} {id}."),
            ErrorData::NotFound {
                resource: resource.to_owned(),
                id: Some(id),
            },
        )
    }

    /// A `validation_failed` error with its problems, never empty: "1 problem blocks saving.",
    /// "2 problems block saving.".
    #[must_use]
    pub fn validation_failed(problems: Vec<Problem>) -> Error {
        let message = match problems.len() {
            1 => "1 problem blocks saving.".to_owned(),
            n => format!("{n} problems block saving."),
        };
        Error::new(
            ErrorKind::ValidationFailed,
            message,
            ErrorData::ValidationFailed { problems },
        )
    }

    /// A `not_allowed_here` error with its reason and details.
    #[must_use]
    pub fn not_allowed_here(reason: &str, details: Value, message: impl Into<String>) -> Error {
        Error::new(
            ErrorKind::NotAllowedHere,
            message,
            ErrorData::NotAllowedHere {
                reason: reason.to_owned(),
                details,
            },
        )
    }

    /// A `conflict` error with its reason and details.
    #[must_use]
    pub fn conflict(reason: &str, details: Value, message: impl Into<String>) -> Error {
        Error::new(
            ErrorKind::Conflict,
            message,
            ErrorData::Conflict {
                reason: reason.to_owned(),
                details,
            },
        )
    }

    /// A `stale_version` error: the target is at `current_version`, last changed by `actor` at
    /// `at`, so the caller reads it again and retries on that version.
    #[must_use]
    pub fn stale_version(
        current_version: Version,
        actor: ActorRef,
        at: Timestamp,
        message: impl Into<String>,
    ) -> Error {
        Error::new(
            ErrorKind::StaleVersion,
            message,
            ErrorData::StaleVersion {
                current_version,
                actor,
                at,
            },
        )
    }

    /// An `in_use` error: `usages` hold the target (one JSON object each, possibly a first page
    /// only) out of `total` in all.
    #[must_use]
    pub fn in_use(usages: Vec<Value>, total: u32, message: impl Into<String>) -> Error {
        Error::new(
            ErrorKind::InUse,
            message,
            ErrorData::InUse { usages, total },
        )
    }

    /// The `internal` error the client sees: the message `Internal error.` and no payload.
    pub(crate) fn internal() -> Error {
        Error::new(ErrorKind::Internal, INTERNAL_MESSAGE, ErrorData::None)
    }

    /// The JSON form: one object with the single key `error`, whose members are `kind`, `message`
    /// and the payload members. Times are RFC 3339 UTC strings. An `internal` error carries the
    /// message `Internal error.` and nothing else.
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

    /// The error as the framework's error handler takes it: this value with its kind's HTTP status,
    /// and for `rate_limited` the header `Retry-After`. The framework gives an error type one
    /// status, so a handler returns `Err(error.into_http())` rather than a bare `?`, which leaves
    /// the error a 500 for every request that does not expect JSON. The renderer the provider
    /// registers answers a request that expects JSON with [`to_json`](Self::to_json).
    ///
    /// An `internal` error that still holds its cause writes the cause to the framework's log here
    /// and goes on as `Internal error.`; the framework does not report Oxleaf errors itself. An
    /// error made with [`framework`](Self::framework) is the framework's error again, which the
    /// framework reports and renders itself.
    pub fn into_http(mut self) -> laravel::Error {
        if let Some(FrameworkError(error)) = self.framework.take() {
            // A clone that still holds the error leaves it shared: then the cause is logged as
            // Oxleaf's own, below.
            if let Ok(error) = Arc::try_unwrap(error) {
                return error;
            }
        }
        let error = self.concealed();
        let retry_after = match error.data {
            ErrorData::RateLimited {
                retry_after_seconds,
            } => Some(retry_after_seconds),
            _ => None,
        };
        let error = laravel::Error::new(error.kind.http_status(), error);
        match retry_after {
            Some(seconds) => error.with_header("retry-after", seconds.to_string()),
            None => error,
        }
    }

    /// The error as a client may see it: an `internal` error becomes [`Error::internal`], and the
    /// cause it still held goes to the framework's log; any other error stays as it is. An error
    /// that is already concealed writes nothing, so a cause is logged once however many boundaries
    /// the error passes.
    pub(crate) fn concealed(self) -> Error {
        if self.kind != ErrorKind::Internal {
            return self;
        }
        self.report_cause();
        Error::internal()
    }

    /// Writes the cause of an `internal` error that still holds it to the framework's log, as
    /// Oxleaf's own report: the framework never reports an `oxleaf::Error`.
    pub(crate) fn report_cause(&self) {
        if self.kind == ErrorKind::Internal && self.message != INTERNAL_MESSAGE {
            laravel::report(laravel::Error::msg(format!(
                "oxleaf: internal error: {}",
                self.message
            )));
        }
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

/// The JSON form of a time.
pub(crate) use crate::time::wire as time_text;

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
    use crate::schema::{FieldPath, Tier};

    fn eddie() -> ActorRef {
        ActorRef {
            namespace: None,
            kind: ActorKind::User,
            user: Some(
                "0b7c0000-0000-4000-8000-000000000001"
                    .parse()
                    .expect("an id"),
            ),
            name: Some("Eddie Editor".to_owned()),
            token: None,
            token_name: None,
        }
    }

    fn at() -> Timestamp {
        "2026-12-01T12:00:00Z".parse().expect("a time")
    }

    #[test]
    fn the_json_form_puts_the_payload_beside_kind_and_message() {
        let error = Error::new(
            ErrorKind::StaleVersion,
            "The working draft changed since version 7.",
            ErrorData::StaleVersion {
                current_version: Version::new(8).expect("a version"),
                actor: eddie(),
                at: at(),
            },
        );

        assert_eq!(
            error.to_json(),
            json!({
                "error": {
                    "kind": "stale_version",
                    "message": "The working draft changed since version 7.",
                    "current_version": 8,
                    "actor": {
                        "kind": "user",
                        "user": "0b7c0000-0000-4000-8000-000000000001",
                        "name": "Eddie Editor"
                    },
                    "at": "2026-12-01T12:00:00Z"
                }
            })
        );
    }

    #[test]
    fn every_payload_has_its_members_of_actions_4_2() {
        let cases = [
            (
                Error::new(ErrorKind::Unauthenticated, "No.", ErrorData::None),
                json!({ "kind": "unauthenticated", "message": "No." }),
            ),
            (
                Error::invalid_input(
                    "/foo",
                    "unknown_field",
                    "leaf_update has no input field `foo`.",
                ),
                json!({
                    "kind": "invalid_input",
                    "message": "leaf_update has no input field `foo`.",
                    "issues": [{
                        "pointer": "/foo",
                        "code": "unknown_field",
                        "message": "leaf_update has no input field `foo`."
                    }]
                }),
            ),
            (
                Error::new(
                    ErrorKind::PermissionDenied,
                    "No.",
                    ErrorData::PermissionDenied {
                        permission: Some("publish".to_owned()),
                        site: Some("demo-en".to_owned()),
                        reason: None,
                    },
                ),
                json!({
                    "kind": "permission_denied",
                    "message": "No.",
                    "permission": "publish",
                    "site": "demo-en"
                }),
            ),
            (
                Error::new(
                    ErrorKind::PermissionDenied,
                    "No.",
                    ErrorData::PermissionDenied {
                        permission: None,
                        site: None,
                        reason: Some("user_only".to_owned()),
                    },
                ),
                json!({ "kind": "permission_denied", "message": "No.", "reason": "user_only" }),
            ),
            (
                Error::not_found("action", "no_such"),
                json!({
                    "kind": "not_found",
                    "message": "There is no action no_such.",
                    "resource": "action",
                    "id": "no_such"
                }),
            ),
            (
                Error::new(
                    ErrorKind::InUse,
                    "Used.",
                    ErrorData::InUse {
                        usages: vec![json!({ "leaf": "x", "site": "demo-en" })],
                        total: 2,
                    },
                ),
                json!({
                    "kind": "in_use",
                    "message": "Used.",
                    "usages": [{ "leaf": "x", "site": "demo-en" }],
                    "total": 2
                }),
            ),
            (
                Error::new(
                    ErrorKind::Conflict,
                    "Taken.",
                    ErrorData::Conflict {
                        reason: "slug_taken".to_owned(),
                        details: json!({}),
                    },
                ),
                json!({ "kind": "conflict", "message": "Taken.", "reason": "slug_taken", "details": {} }),
            ),
            (
                Error::new(
                    ErrorKind::Trashed,
                    "In the trash.",
                    ErrorData::Trashed {
                        trashed_by: eddie(),
                        trashed_at: at(),
                    },
                ),
                json!({
                    "kind": "trashed",
                    "message": "In the trash.",
                    "trashed_by": {
                        "kind": "user",
                        "user": "0b7c0000-0000-4000-8000-000000000001",
                        "name": "Eddie Editor"
                    },
                    "trashed_at": "2026-12-01T12:00:00Z"
                }),
            ),
            (
                Error::new(
                    ErrorKind::ValidationFailed,
                    "1 problem blocks saving.",
                    ErrorData::ValidationFailed {
                        problems: vec![
                            Problem::new(
                                FieldPath::root().child("summary"),
                                "validation.maxLength",
                                Tier::Save,
                            )
                            .with("max", 300_u32),
                        ],
                    },
                ),
                json!({
                    "kind": "validation_failed",
                    "message": "1 problem blocks saving.",
                    "problems": [{
                        "path": "summary",
                        "key": "validation.maxLength",
                        "args": { "max": 300 },
                        "tier": "save"
                    }]
                }),
            ),
            (
                Error::new(
                    ErrorKind::NotAllowedHere,
                    "Too deep.",
                    ErrorData::NotAllowedHere {
                        reason: "too_deep".to_owned(),
                        details: json!({ "depth": 33 }),
                    },
                ),
                json!({
                    "kind": "not_allowed_here",
                    "message": "Too deep.",
                    "reason": "too_deep",
                    "details": { "depth": 33 }
                }),
            ),
            (
                Error::new(
                    ErrorKind::RateLimited,
                    "Slow down.",
                    ErrorData::RateLimited {
                        retry_after_seconds: 12,
                    },
                ),
                json!({ "kind": "rate_limited", "message": "Slow down.", "retry_after_seconds": 12 }),
            ),
            (
                Error::new(ErrorKind::Unavailable, "Timed out.", ErrorData::None),
                json!({ "kind": "unavailable", "message": "Timed out." }),
            ),
        ];

        for (error, inner) in cases {
            assert_eq!(error.to_json(), json!({ "error": inner }), "{error}");
        }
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
        assert_eq!(Error::internal().message, "Internal error.");
    }

    #[test]
    fn into_http_keeps_the_error_and_gives_it_the_kinds_status() {
        let stale = Error::new(
            ErrorKind::StaleVersion,
            "The working draft changed since version 7.",
            ErrorData::StaleVersion {
                current_version: Version::new(8).expect("a version"),
                actor: eddie(),
                at: at(),
            },
        );

        let http = stale.clone().into_http();

        assert_eq!(http.status(), 409);
        assert_eq!(http.downcast_ref::<Error>(), Some(&stale));
        assert_eq!(Error::internal().into_http().status(), 500);
    }

    #[test]
    fn into_http_conceals_the_cause_of_an_internal_error() {
        let broken = Error::new(ErrorKind::Internal, "connection refused", ErrorData::None);

        let http = broken.into_http();

        assert_eq!(http.status(), 500);
        assert_eq!(http.downcast_ref::<Error>(), Some(&Error::internal()));
        assert!(!http.to_string().contains("connection refused"), "{http}");
    }
}
