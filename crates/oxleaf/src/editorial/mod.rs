//! The document lifecycle.
//!
//! So far: the shared type [`Status`], which storage stores and returns; the lifecycle of a
//! localization as reads show it ([`Lifecycle`]); the reads of leaves, [`LeafGet`] (`leaf_get`),
//! [`TreeList`] (`tree_list`), [`LeafUsages`] (`leaf_usages`), [`LeafSearch`] (`leaf_search`, the
//! search of the command palette, the pickers and agents) and [`LeafList`] (`leaf_list`, the rows
//! of a list panel); the actions [`CreateLeaf`],
//! [`UpdateLeaf`] and [`RestoreRevision`], which return a [`LeafSaved`] and record a revision for
//! every write of the working draft, one per autosave run; publishing, with [`PublishLeaf`] and
//! [`UnpublishLeaf`] ([`LeafPublishState`]), and scheduling, with [`ScheduleLeaf`] and
//! [`UnscheduleLeaf`] ([`LeafScheduleState`]), each with its own permission `publish` and both
//! validation tiers before a document goes live; structural changes to the tree, with
//! [`MoveLeaf`] ([`LeafMoved`], whose changed public paths are [`UrlChange`]s) and
//! [`ReorderLeaf`] ([`LeafReordered`]), each with the permission `move` on the whole subtree,
//! the read [`MovePreview`] (`move_preview`, a [`MoveImpact`]) that shows a move's URL changes and
//! automatic redirects before it runs, and
//! switching a leaf on and off per site with [`EnableLeaf`] ([`LeafEnabled`]) and
//! [`DisableLeaf`] ([`LeafDisabled`]), each with the permission `publish`; copying content
//! from one site's document of a leaf into another's with [`TranslateLeaf`] ([`LeafTranslated`]),
//! with `edit` or `translate` on the target site; revisions, recorded through
//! [`record_revision`] with a [`RevisionEvent`] and read with [`RevisionList`] (`revision_list`)
//! and [`RevisionGet`] (`revision_get`); presence, read with [`PresencePoll`] (`presence_poll`),
//! which records a user as present and lists the other users who have the leaf open; and the
//! [`SchedulerRunner`] with its list of jobs, among them `schedule.run_due`, which publishes and
//! unpublishes what was scheduled once its time has come, as the user who scheduled it, and the
//! global middleware [`CatchUpSchedules`], which runs that job on the first request after a due
//! time, so a scheduled change takes effect before anybody reads around it. There are
//! no locks: every write of a working draft carries the version it was based on and is refused as
//! stale when another write came first, a scheduled time is claimed by the one run that executes
//! it, and presence is information only. Deleting a leaf moves it with its subtree to the
//! [`trash`] ([`DeleteLeaf`], [`RestoreLeaf`], [`EmptyTrash`], and the reads [`TrashList`]
//! (`trash_list`) and [`LeafDeleteCheck`] (`leaf_delete_check`)); the job `trash.purge` removes an
//! item for good 30 days later.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod create;
mod lifecycle;
mod list;
mod localize;
pub(crate) mod presence;
pub(crate) mod publish;
mod read;
mod refs;
mod restore;
pub(crate) mod revision;
mod save;
pub(crate) mod schedule;
mod scheduler;
mod search;
mod structure;
mod translate;
pub mod trash;
mod update;

use serde::{Deserialize, Serialize};

pub use self::create::CreateLeaf;
pub use self::lifecycle::{DraftInfo, Lifecycle, LiveInfo, ScheduleInfo};
pub use self::list::{LeafList, LeafListRow};
pub use self::localize::{DisableLeaf, EnableLeaf, LeafDisabled, LeafEnabled};
pub use self::presence::{PresencePoll, PresenceState, PresentUser, TrashedInfo};
pub use self::publish::{LeafPublishState, PublishLeaf, UnpublishLeaf};
pub use self::read::{
    LeafDetail, LeafGet, LeafLocalization, LeafSummary, LeafUsages, LeafVariant, TargetRef,
    TreeList, UsageItems, UsageRef, UsageRow,
};
pub(crate) use self::refs::{KnownTargets, summaries_of};
pub use self::restore::RestoreRevision;
pub use self::revision::{
    RevisionDetail, RevisionEvent, RevisionGet, RevisionItems, RevisionList, RevisionRow,
    record_revision,
};
pub use self::save::LeafSaved;
pub use self::schedule::catch_up::CatchUpSchedules;
pub(crate) use self::schedule::catch_up::DueGate;
pub use self::schedule::{LeafScheduleState, ScheduleLeaf, UnscheduleLeaf};
pub(crate) use self::scheduler::OXLEAF_JOBS;
pub use self::scheduler::{ExecutedJob, JobOutcome, ScheduledJob, SchedulerRunner};
pub use self::search::{LeafSearch, SearchScope, SearchSort};
pub use self::structure::{
    LeafMoved, LeafReordered, MoveImpact, MoveLeaf, MovePreview, ReorderLeaf, UrlChange,
};
pub use self::translate::{LeafTranslated, TranslateLeaf};
pub use self::trash::{
    DeleteLeaf, EmptiedTrash, EmptyTrash, LeafDeleteCheck, LeafRestoredState, LeafTrashed,
    RestoreLeaf, SiteStatus, TrashKind, TrashList,
};
pub use self::update::UpdateLeaf;
/// The one type of the `start_from` input of `EnableLeaf`: `oxleaf::site::StartFrom`.
pub use crate::site::StartFrom;
/// The one type of the `mode` input of `TranslateLeaf`: `oxleaf::site::translate::TranslateMode`.
pub use crate::site::translate::TranslateMode;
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
    /// `draft`: enabled, without a live version and without a scheduled publish.
    Draft,
    /// `published`: the working draft equals the live version.
    Published,
    /// `changed`: the working draft differs from the live version.
    Changed,
    /// `scheduled`: a publish is scheduled.
    Scheduled,
    /// `disabled`: the leaf is not enabled on the site.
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
