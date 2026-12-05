//! The test-mode endpoints (docs/spec/harness.md 5, admin-ux.md 7.3).
//!
//! The provider registers them only with the cargo feature `testing` and `OXLEAF_TEST_MODE`
//! exactly `1` at boot (5.1 rule 1); without them every path under `/__oxleaf/test/` is an
//! ordinary site path. They run on the admin origin only, behind `oxleaf::site::AdminOrigin`
//! (docs/spec/multisite.md 3.6), need no session and no `Origin` header, and are not actions.
//! Bodies are JSON; a body that is not valid JSON, misses a required member or has a member of
//! the wrong type is answered 400 with `{ "error": { "kind": "invalid_input", "message" } }`
//! and changes nothing (5.1 rule 4). Each endpoint does what the matching test kit method does,
//! through the same code (rule 6).

use chrono::{DateTime, Utc};
use laravel::axum::body::Bytes;
use laravel::http::{Response, header};
use laravel::routing::Router;
use serde_json::{Map, Value, json};

use super::faults::{Fault, FaultRegistry, FaultValidationError};
use super::mail::Mailbox;
use super::mode::{ResetFailure, TestMode};
use crate::action::WriteLog;
use crate::clock::TestClock;
use crate::editorial::SchedulerRunner;
use crate::site::AdminOrigin;

/// The path prefix of every test-mode endpoint.
const PREFIX: &str = "/__oxleaf/test";

/// The warning line the boot writes when test mode is on (5.1 rule 5).
pub(crate) const WARNING: &str = "oxleaf: test mode is on; /__oxleaf/test endpoints are exposed";

/// Writes the warning line of test mode.
pub(crate) fn warn() {
    tracing::warn!(target: "oxleaf", "{WARNING}");
}

/// The routes, under `/__oxleaf/test`, each behind `AdminOrigin`.
pub(crate) fn routes(router: &mut Router) {
    router
        .prefix(PREFIX)
        .middleware(AdminOrigin)
        .group(|router| {
            router.post("/reset", reset);
            router.post("/login", login);
            router.get("/actions", actions);
            router.post("/clock", clock);
            router.post("/scheduler/run", scheduler_run);
            router.get("/mail", mail);
            router.post("/faults", set_fault);
            router.delete("/faults", clear_faults);
            router.get("/fixture-ids", fixture_ids);
        });
}

// --- Responses ---------------------------------------------------------------------------------

fn json_response(status: u16, value: &Value) -> Response {
    json_text(status, value.to_string())
}

fn json_text(status: u16, body: String) -> Response {
    Response::new(body)
        .with_status(status)
        .with_header(header::CONTENT_TYPE, "application/json")
}

/// 204 without a body.
fn no_content() -> Response {
    Response::new("").with_status(204)
}

/// 400 `invalid_input` (5.1 rule 4).
fn invalid_input(message: impl Into<String>) -> Response {
    json_response(
        400,
        &json!({ "error": { "kind": "invalid_input", "message": message.into() } }),
    )
}

/// 500 for a failure of the app itself; its cause goes to the log.
fn internal(error: &laravel::Error) -> Response {
    laravel::report(laravel::Error::msg(format!(
        "oxleaf: a test-mode endpoint failed: {error:#}"
    )));
    json_response(
        500,
        &json!({ "error": { "kind": "internal", "message": "Internal error." } }),
    )
}

/// A service of the running app's container, or the 500 that answers its absence.
async fn service<T: ?Sized + Send + Sync + 'static>()
-> Result<laravel::container::Inject<T>, Response> {
    laravel::resolve::<T>()
        .await
        .map_err(|error| internal(&error))
}

// --- Bodies ------------------------------------------------------------------------------------

/// The request's body as a JSON object. An empty body is an empty object; anything else that is
/// not a JSON object is the 400 of rule 4. The handlers take the raw bytes rather than the
/// framework's `Request`, whose extraction answers a body that is not valid JSON with its own
/// 400 page before the handler runs.
fn body_object(bytes: &[u8]) -> Result<Map<String, Value>, Response> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(invalid_input("the body must be a JSON object")),
        Err(error) => Err(invalid_input(format!(
            "the body is not valid JSON: {error}"
        ))),
    }
}

/// A required string member.
fn required_string<'a>(body: &'a Map<String, Value>, name: &str) -> Result<&'a str, Response> {
    match body.get(name) {
        None | Some(Value::Null) => Err(invalid_input(format!("{name} is required"))),
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(invalid_input(format!("{name} must be a string"))),
    }
}

/// An optional member that must be a whole number of 0 or more; `null` counts as absent.
fn optional_count(body: &Map<String, Value>, name: &str) -> Result<Option<u64>, Response> {
    match body.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => match number.as_u64() {
            Some(value) => Ok(Some(value)),
            None if number.is_i64() => Err(invalid_input(format!(
                "{name} must be an integer of 0 or more"
            ))),
            None => Err(invalid_input(format!("{name} must be an integer"))),
        },
        Some(_) => Err(invalid_input(format!("{name} must be an integer"))),
    }
}

// --- Endpoints ---------------------------------------------------------------------------------

/// `POST /__oxleaf/test/reset` (5.2).
async fn reset(body: Bytes) -> Response {
    if let Err(response) = body_object(&body) {
        return response;
    }
    match super::mode::reset().await {
        Ok(()) => no_content(),
        Err(ResetFailure::NoSnapshot) => json_response(
            409,
            &json!({ "error": { "kind": "conflict", "reason": "no_fixture_snapshot" } }),
        ),
        Err(ResetFailure::Failed(error)) => internal(&error),
    }
}

/// `POST /__oxleaf/test/login` (5.3).
async fn login(body: Bytes) -> Response {
    let body = match body_object(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let email = match required_string(&body, "email") {
        Ok(email) => email,
        Err(response) => return response,
    };
    match super::mode::login(email).await {
        Ok(Some(started)) => no_content().with_header(header::SET_COOKIE, started.cookie),
        Ok(None) => json_response(
            422,
            &json!({ "error": { "kind": "validation_failed", "message": "user cannot sign in" } }),
        ),
        Err(error) => internal(&error),
    }
}

/// `GET /__oxleaf/test/actions` (5.4): the write log, oldest first.
async fn actions() -> Response {
    let log = match service::<WriteLog>().await {
        Ok(log) => log,
        Err(response) => return response,
    };
    match serde_json::to_value(log.entries()) {
        Ok(entries) => json_response(200, &entries),
        Err(error) => internal(&laravel::Error::from(error)),
    }
}

/// `POST /__oxleaf/test/clock` (5.5).
async fn clock(body: Bytes) -> Response {
    let body = match body_object(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let text = match required_string(&body, "now") {
        Ok(text) => text,
        Err(response) => return response,
    };
    let Ok(now) = DateTime::parse_from_rfc3339(text) else {
        return invalid_input(format!("now must be an RFC 3339 time, not \"{text}\""));
    };
    match service::<TestClock>().await {
        Ok(clock) => {
            clock.set(now.with_timezone(&Utc));
            no_content()
        }
        Err(response) => response,
    }
}

/// `POST /__oxleaf/test/scheduler/run` (5.6): one run at the app clock's now.
async fn scheduler_run(body: Bytes) -> Response {
    if let Err(response) = body_object(&body) {
        return response;
    }
    let runner = match service::<SchedulerRunner>().await {
        Ok(runner) => runner,
        Err(response) => return response,
    };
    match serde_json::to_value(runner.run().await) {
        Ok(executed) => json_response(200, &executed),
        Err(error) => internal(&laravel::Error::from(error)),
    }
}

/// `GET /__oxleaf/test/mail` (5.7): the captured mails, newest last.
async fn mail() -> Response {
    let mailbox = match service::<Mailbox>().await {
        Ok(mailbox) => mailbox,
        Err(response) => return response,
    };
    match serde_json::to_value(mailbox.mails()) {
        Ok(mails) => json_response(200, &mails),
        Err(error) => internal(&laravel::Error::from(error)),
    }
}

/// `POST /__oxleaf/test/faults` (5.8).
async fn set_fault(body: Bytes) -> Response {
    let body = match body_object(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let (target, fault, count) = match fault_of(&body) {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };
    let registry = match service::<FaultRegistry>().await {
        Ok(registry) => registry,
        Err(response) => return response,
    };
    match registry.set(target, fault, count) {
        Ok(()) => no_content(),
        Err(error) => invalid_input(error.to_string()),
    }
}

/// The members of a fault body: the target, the fault and its count (default 1). A number that
/// does not fit its Rust type is out of its range, which `FaultRegistry::set` would refuse too.
fn fault_of(body: &Map<String, Value>) -> Result<(&str, Fault, u32), Response> {
    let target = required_string(body, "target")?;
    let status = optional_count(body, "status")?
        .map(|status| {
            u16::try_from(status)
                .map_err(|_| invalid_input("status must be an integer from 400 to 599"))
        })
        .transpose()?;
    let delay_ms = optional_count(body, "delayMs")?;
    let count = match optional_count(body, "count")? {
        None => 1,
        Some(count) => u32::try_from(count)
            .map_err(|_| invalid_input("count must be an integer from 1 to 1000"))?,
    };
    let validation_error = match body.get("validationError") {
        None | Some(Value::Null) => None,
        Some(Value::Object(error)) => Some(FaultValidationError {
            field: required_string(error, "field")
                .map_err(|_| invalid_input("validationError.field must be a string"))?
                .to_owned(),
            key: required_string(error, "key")
                .map_err(|_| invalid_input("validationError.key must be a string"))?
                .to_owned(),
            args: match error.get("args") {
                None | Some(Value::Null) => Map::new(),
                Some(Value::Object(args)) => args.clone(),
                Some(_) => return Err(invalid_input("validationError.args must be an object")),
            },
        }),
        Some(_) => return Err(invalid_input("validationError must be an object")),
    };
    Ok((
        target,
        Fault {
            status,
            delay_ms,
            validation_error,
        },
        count,
    ))
}

/// `DELETE /__oxleaf/test/faults` (5.8 rule 2).
async fn clear_faults() -> Response {
    match service::<FaultRegistry>().await {
        Ok(registry) => {
            registry.clear();
            no_content()
        }
        Err(response) => response,
    }
}

/// `GET /__oxleaf/test/fixture-ids` (5.9): the id map of the loaded seed, or `{}`.
async fn fixture_ids() -> Response {
    let mode = match service::<TestMode>().await {
        Ok(mode) => mode,
        Err(response) => return response,
    };
    match mode.seed() {
        Some(super::Fixture::Ux) => json_text(200, super::ux::fixture_ids_json()),
        None => json_text(200, "{}".to_owned()),
    }
}
