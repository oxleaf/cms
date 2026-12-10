//! The faults of test mode, applied before an admin operation runs. Without the cargo feature
//! `testing` nothing is applied.

use crate::action::Error;

/// A failure the transport answers instead of running the operation: the error and the HTTP status
/// it is sent with.
#[derive(Debug)]
pub(crate) struct Failure {
    pub(crate) error: Error,
    pub(crate) status: u16,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Failure {
        let status = error.kind.http_status();
        Failure { error, status }
    }
}

/// Asks the fault registry for a fault of `target` and applies it: waits its delay, then fails with
/// its status, or (for `leaf.save`) with its validation problem; a fault with only a delay lets the
/// operation run.
#[cfg_attr(
    not(feature = "testing"),
    allow(clippy::unused_async, reason = "the faults exist only in test mode")
)]
pub(crate) async fn apply(target: &str) -> Result<(), Failure> {
    #[cfg(feature = "testing")]
    if let Some(fault) = crate::testing::faults::take(target) {
        if let Some(delay) = fault.delay_ms {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        if let Some(status) = fault.status {
            return Err(Failure {
                error: of_status(status),
                status,
            });
        }
        if let Some(problem) = fault.validation_error {
            use crate::schema::{FieldPath, Problem, Tier};
            let path = problem
                .field
                .parse::<FieldPath>()
                .unwrap_or_else(|_| FieldPath::root().child(&problem.field));
            let mut found = Problem::new(path, &problem.key, Tier::Save);
            found.args = problem.args;
            return Err(Error::validation_failed(vec![found]).into());
        }
    }
    #[cfg(not(feature = "testing"))]
    let _ = target;
    Ok(())
}

/// The error a fault's status stands for: `unavailable` for 503, `internal` for any other 5xx, and
/// the kind that has the status otherwise.
#[cfg(feature = "testing")]
fn of_status(status: u16) -> Error {
    use crate::action::{ErrorData, ErrorKind};
    let kind = match status {
        503 => ErrorKind::Unavailable,
        400 => ErrorKind::InvalidInput,
        401 => ErrorKind::Unauthenticated,
        403 => ErrorKind::PermissionDenied,
        404 => ErrorKind::NotFound,
        409 => ErrorKind::Conflict,
        410 => ErrorKind::Trashed,
        422 => ErrorKind::ValidationFailed,
        429 => ErrorKind::RateLimited,
        _ => ErrorKind::Internal,
    };
    Error::new(
        kind,
        format!("A test fault answered with status {status}."),
        ErrorData::None,
    )
}
