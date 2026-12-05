//! The document lifecycle (docs/spec/editorial-access.md).
//!
//! The storage slice brought the shared type [`Status`] (editorial-access.md 2.2), which storage
//! stores and returns; the action slice brings the [`SchedulerRunner`] (6.5) with its list of
//! jobs. The lifecycle, publishing, scheduling, revisions and the trash arrive with the
//! slices that own them.

mod scheduler;

use serde::{Deserialize, Serialize};

#[cfg(any(feature = "postgres", feature = "sqlite"))]
pub(crate) use self::scheduler::OXLEAF_JOBS;
pub use self::scheduler::{ExecutedJob, JobOutcome, ScheduledJob, SchedulerRunner};

/// The status of a leaf on a site (docs/spec/architecture.md 5.11). Its wire form is lowercase.
///
/// The precedence: `Disabled` when the leaf is not enabled on the site; else `Scheduled` when a
/// publish is scheduled; else `Draft` without a live version; else `Published` when the working
/// draft equals the live version; else `Changed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Draft,
    Published,
    Changed,
    Scheduled,
    Disabled,
}

impl Status {
    /// The wire form: `draft`, `published`, `changed`, `scheduled` or `disabled`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Status::Draft => "draft",
            Status::Published => "published",
            Status::Changed => "changed",
            Status::Scheduled => "scheduled",
            Status::Disabled => "disabled",
        }
    }

    /// The status of a wire form, or `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<Status> {
        [
            Status::Draft,
            Status::Published,
            Status::Changed,
            Status::Scheduled,
            Status::Disabled,
        ]
        .into_iter()
        .find(|status| status.as_str() == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_form_is_lowercase() {
        for status in [
            Status::Draft,
            Status::Published,
            Status::Changed,
            Status::Scheduled,
            Status::Disabled,
        ] {
            let json = serde_json::to_value(status).expect("serializes");
            assert_eq!(json, serde_json::Value::from(status.as_str()));
            assert_eq!(Status::from_wire(status.as_str()), Some(status));
        }
        assert_eq!(Status::from_wire("Draft"), None);
    }
}
