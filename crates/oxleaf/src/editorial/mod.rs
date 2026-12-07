//! The document lifecycle.
//!
//! So far: the shared type [`Status`], which storage stores and returns; the lifecycle of a
//! localization as reads show it ([`Lifecycle`]); the reads of leaves, [`LeafGet`] (`leaf_get`),
//! [`TreeList`] (`tree_list`) and [`LeafUsages`] (`leaf_usages`); the actions [`CreateLeaf`] and
//! [`UpdateLeaf`], which return a [`LeafSaved`] and append a revision for every save; and the
//! [`SchedulerRunner`] with its list of jobs. Publishing, scheduling, the revision reads and the
//! trash arrive later.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod create;
mod lifecycle;
mod read;
mod refs;
mod save;
mod scheduler;
mod update;

use serde::{Deserialize, Serialize};

pub use self::create::CreateLeaf;
pub use self::lifecycle::{DraftInfo, Lifecycle, LiveInfo, ScheduleInfo};
pub use self::read::{
    LeafDetail, LeafGet, LeafLocalization, LeafSummary, LeafUsages, LeafVariant, TargetRef,
    TreeList, UsageItems, UsageRef, UsageRow,
};
pub use self::save::LeafSaved;
pub(crate) use self::save::record_revision;
pub(crate) use self::scheduler::OXLEAF_JOBS;
pub use self::scheduler::{ExecutedJob, JobOutcome, ScheduledJob, SchedulerRunner};
pub use self::update::UpdateLeaf;
/// The one type of the `position` input: `oxleaf::site::tree::Position`.
pub use crate::site::tree::Position;

/// The status of a leaf on a site. Its wire form is lowercase.
///
/// The precedence: `Disabled` when the leaf is not enabled on the site; else `Scheduled` when a
/// publish is scheduled; else `Draft` without a live version; else `Published` when the working
/// draft equals the live version; else `Changed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
