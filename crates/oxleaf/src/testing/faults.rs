//! The fault registry of test mode (docs/spec/harness.md 5.8).
//!
//! A test (or the endpoint `POST /__oxleaf/test/faults`) registers a fault for one of
//! [`TARGETS`]; the module that runs an operation on that target calls [`take`] once per
//! operation, before the operation has any effect, and applies what it gets: first the delay
//! (real time), then the status or the validation error. Each operation uses up one of the
//! fault's `count`. The registry is one per app, a singleton of its container in test mode.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use serde_json::{Map, Value};

/// Every target a fault can be registered for (docs/spec/architecture.md 9 lists who applies
/// which).
pub const TARGETS: [&str; 16] = [
    "panel.load",
    "tree.children",
    "leaf.load",
    "leaf.save",
    "revisions.load",
    "assets.load",
    "asset.load",
    "users.load",
    "audit.load",
    "redirects.load",
    "tokens.load",
    "trash.load",
    "search",
    "translate",
    "asset.put",
    "preview.handshake",
];

/// The only target whose fault may carry a validation error.
const SAVE_TARGET: &str = "leaf.save";

/// What one operation on a target gets.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Fault {
    /// Fail the operation with this HTTP status (400 to 599); nothing is changed.
    pub status: Option<u16>,
    /// Wait this long first, in real time (0 to 60000 milliseconds).
    pub delay_ms: Option<u64>,
    /// Reject the save as `ValidationFailed` with one save-tier problem (`leaf.save` only).
    pub validation_error: Option<FaultValidationError>,
}

/// The problem a faulted save is rejected with: its field path, message key and arguments.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FaultValidationError {
    pub field: String,
    pub key: String,
    pub args: Map<String, Value>,
}

/// Why a fault was not registered (the rules of the table of 5.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaultError {
    /// The target is not one of [`TARGETS`].
    UnknownTarget(String),
    /// The status is not an integer from 400 to 599.
    Status(u64),
    /// The delay is more than 60000 milliseconds.
    DelayMs(u64),
    /// The count is not an integer from 1 to 1000.
    Count(u64),
    /// A validation error on a target other than `leaf.save`.
    ValidationErrorTarget(String),
    /// A validation error together with a status.
    ValidationErrorWithStatus,
    /// None of status, delay and validation error.
    Empty,
}

impl fmt::Display for FaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FaultError::UnknownTarget(target) => {
                write!(
                    f,
                    "target must be one of the fault targets, not \"{target}\""
                )
            }
            FaultError::Status(status) => {
                write!(f, "status must be an integer from 400 to 599, not {status}")
            }
            FaultError::DelayMs(delay) => {
                write!(f, "delayMs must be an integer from 0 to 60000, not {delay}")
            }
            FaultError::Count(count) => {
                write!(f, "count must be an integer from 1 to 1000, not {count}")
            }
            FaultError::ValidationErrorTarget(target) => write!(
                f,
                "validationError is allowed only with the target leaf.save, not \"{target}\""
            ),
            FaultError::ValidationErrorWithStatus => {
                f.write_str("validationError is not allowed together with status")
            }
            FaultError::Empty => {
                f.write_str("a fault needs at least one of status, delayMs and validationError")
            }
        }
    }
}

impl std::error::Error for FaultError {}

/// The faults of one app: per target, the fault and how many operations it has left.
#[derive(Debug, Default)]
pub struct FaultRegistry {
    faults: Mutex<BTreeMap<&'static str, (Fault, u32)>>,
}

impl FaultRegistry {
    /// Registers `fault` for the next `count` operations on `target`, in place of the one
    /// registered for it.
    ///
    /// # Errors
    ///
    /// Returns why the fault breaks a rule of 5.8; nothing is registered then.
    pub fn set(&self, target: &str, fault: Fault, count: u32) -> Result<(), FaultError> {
        let target = TARGETS
            .iter()
            .copied()
            .find(|known| *known == target)
            .ok_or_else(|| FaultError::UnknownTarget(target.to_owned()))?;
        if let Some(status) = fault.status
            && !(400..=599).contains(&status)
        {
            return Err(FaultError::Status(u64::from(status)));
        }
        if let Some(delay) = fault.delay_ms
            && delay > 60_000
        {
            return Err(FaultError::DelayMs(delay));
        }
        if !(1..=1000).contains(&count) {
            return Err(FaultError::Count(u64::from(count)));
        }
        if fault.validation_error.is_some() {
            if target != SAVE_TARGET {
                return Err(FaultError::ValidationErrorTarget(target.to_owned()));
            }
            if fault.status.is_some() {
                return Err(FaultError::ValidationErrorWithStatus);
            }
        }
        if fault.status.is_none() && fault.delay_ms.is_none() && fault.validation_error.is_none() {
            return Err(FaultError::Empty);
        }
        self.lock().insert(target, (fault, count));
        Ok(())
    }

    /// The fault to apply to one operation on `target`, if any is left. Uses up one of its
    /// `count`.
    pub fn take(&self, target: &str) -> Option<Fault> {
        let mut faults = self.lock();
        let (fault, left) = faults.get_mut(target)?;
        let fault = fault.clone();
        *left -= 1;
        if *left == 0 {
            faults.remove(target);
        }
        Some(fault)
    }

    /// Removes every fault.
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<&'static str, (Fault, u32)>> {
        // Each change is one map operation, so a poisoned lock still holds a usable map.
        self.faults.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// For the modules that apply faults: [`FaultRegistry::take`] on the registry of the running
/// app. Always `None` when test mode is off, and outside an app.
#[must_use]
pub fn take(target: &str) -> Option<Fault> {
    use std::future::Future as _;
    use std::task::{Context, Poll, Waker};

    laravel::context::Context::current()?;
    // The provider registers the registry as a finished instance, so the container hands it out
    // on the first poll.
    let resolve = std::pin::pin!(laravel::resolve::<FaultRegistry>());
    match resolve.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(Ok(registry)) => registry.take(target),
        Poll::Ready(Err(_)) | Poll::Pending => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(code: u16) -> Fault {
        Fault {
            status: Some(code),
            ..Fault::default()
        }
    }

    #[test]
    fn a_fault_is_used_up_by_its_count_of_operations() {
        let registry = FaultRegistry::default();
        registry
            .set("panel.load", status(500), 2)
            .expect("a valid fault");

        assert_eq!(registry.take("panel.load"), Some(status(500)));
        assert_eq!(registry.take("panel.load"), Some(status(500)));
        assert_eq!(registry.take("panel.load"), None);
        assert_eq!(registry.take("leaf.load"), None);
    }

    #[test]
    fn a_new_fault_replaces_the_old_one_and_clear_removes_all() {
        let registry = FaultRegistry::default();
        registry.set("panel.load", status(500), 5).expect("valid");
        let delay = Fault {
            delay_ms: Some(50),
            ..Fault::default()
        };
        registry.set("panel.load", delay.clone(), 1).expect("valid");

        assert_eq!(registry.take("panel.load"), Some(delay));
        assert_eq!(registry.take("panel.load"), None);

        registry.set("panel.load", status(503), 1).expect("valid");
        registry.set("search", status(500), 1).expect("valid");
        registry.clear();
        assert_eq!(registry.take("panel.load"), None);
        assert_eq!(registry.take("search"), None);
    }

    #[test]
    fn a_fault_that_breaks_a_rule_is_refused_and_registers_nothing() {
        let registry = FaultRegistry::default();
        let validation = FaultValidationError {
            field: "title".to_owned(),
            key: "validation.maxLength".to_owned(),
            args: Map::new(),
        };
        let cases = [
            (
                "nope",
                status(500),
                1,
                FaultError::UnknownTarget("nope".to_owned()),
            ),
            ("panel.load", Fault::default(), 1, FaultError::Empty),
            ("panel.load", status(200), 1, FaultError::Status(200)),
            ("panel.load", status(600), 1, FaultError::Status(600)),
            (
                "panel.load",
                Fault {
                    delay_ms: Some(60_001),
                    ..Fault::default()
                },
                1,
                FaultError::DelayMs(60_001),
            ),
            ("panel.load", status(500), 0, FaultError::Count(0)),
            ("panel.load", status(500), 1001, FaultError::Count(1001)),
            (
                "search",
                Fault {
                    validation_error: Some(validation.clone()),
                    ..Fault::default()
                },
                1,
                FaultError::ValidationErrorTarget("search".to_owned()),
            ),
            (
                "leaf.save",
                Fault {
                    status: Some(500),
                    validation_error: Some(validation.clone()),
                    ..Fault::default()
                },
                1,
                FaultError::ValidationErrorWithStatus,
            ),
        ];
        for (target, fault, count, expected) in cases {
            assert_eq!(registry.set(target, fault, count), Err(expected));
        }
        for target in ["panel.load", "search", "leaf.save"] {
            assert_eq!(registry.take(target), None, "{target}");
        }

        let save = Fault {
            delay_ms: Some(0),
            validation_error: Some(validation),
            ..Fault::default()
        };
        registry
            .set("leaf.save", save.clone(), 1000)
            .expect("a validation error with a delay on leaf.save");
        assert_eq!(registry.take("leaf.save"), Some(save));
    }

    #[test]
    fn take_outside_an_app_is_none() {
        assert_eq!(take("panel.load"), None);
    }
}
