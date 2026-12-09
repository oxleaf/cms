//! The lifecycle of a localization as reads show it: status, whether it is enabled, the working
//! draft's version and revision, the live version and the schedule.

use laravel::time::Timestamp;
use serde::Serialize;

use super::Status;
use super::schedule::store::Schedule;
use crate::audit::ActorRef;
use crate::storage::{self, LeafSummary, Version};

/// The lifecycle of a leaf on a site that has a document there. `leaf_get` returns its members
/// next to the document; a localization without a document has none of them but `status`
/// (`disabled`) and `enabled` (`false`).
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct Lifecycle {
    /// The status of the leaf on the site.
    pub status: Status,
    /// The leaf is switched on for the site and no ancestor is switched off there.
    pub enabled: bool,
    /// The working draft's version.
    pub version: Version,
    /// The working draft.
    pub draft: DraftInfo,
    /// The live version; `null` when the leaf is not live on the site.
    pub live: Option<LiveInfo>,
    /// The pending schedule; `null` when nothing is scheduled.
    pub schedule: Option<ScheduleInfo>,
}

/// The working draft: the revision that holds the same content, and the last write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DraftInfo {
    /// The number of the revision that holds the same content as the working draft.
    #[schemars(range(min = 1))]
    pub revision: u32,
    /// When the working draft was last written.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub updated_at: Timestamp,
    /// Who wrote it last, with the names stored then.
    pub updated_by: ActorRef,
}

/// The live version: the revision that holds the same content, and when it went live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LiveInfo {
    /// The number of the revision that holds the same content as the live version.
    #[schemars(range(min = 1))]
    pub revision: u32,
    /// When the live version went live.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub published_at: Timestamp,
}

/// A scheduled publish, a scheduled unpublish, or both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ScheduleInfo {
    /// When the scheduled publish runs; `null` without one.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub publish_at: Option<Timestamp>,
    /// When the scheduled unpublish runs; `null` without one.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub unpublish_at: Option<Timestamp>,
    /// When the schedule was last set.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub scheduled_at: Timestamp,
    /// Who set the schedule, with the names stored then.
    pub scheduled_by: ActorRef,
    /// The revision of the scheduled snapshot; set when `publish_at` is set.
    pub snapshot_revision: Option<u32>,
    /// The snapshot is the working draft's revision; set when `publish_at` is set.
    pub snapshot_is_current: Option<bool>,
}

impl ScheduleInfo {
    /// The schedule of a stored localization: its row, and the snapshot's revision from the
    /// localization's pointers, which is set only with a pending publish.
    pub(crate) fn of(schedule: &Schedule, summary: &LeafSummary) -> ScheduleInfo {
        let snapshot_revision = schedule.publish_at.and(summary.scheduled_revision);
        ScheduleInfo {
            publish_at: schedule.publish_at,
            unpublish_at: schedule.unpublish_at,
            scheduled_at: schedule.scheduled_at,
            scheduled_by: schedule.by.clone(),
            snapshot_revision,
            snapshot_is_current: snapshot_revision
                .map(|revision| Some(revision) == summary.draft_revision),
        }
    }
}

impl Lifecycle {
    /// The lifecycle of a stored localization with its schedule row, if it has one; `None` for a
    /// placeholder, which has no document.
    pub(crate) fn of(summary: &LeafSummary, schedule: Option<&Schedule>) -> Option<Lifecycle> {
        let version = summary.version?;
        let updated_at = summary.draft_updated_at?;
        let actor = summary.draft_actor?;
        Some(Lifecycle {
            status: summary.status,
            enabled: enabled(summary),
            version,
            draft: DraftInfo {
                revision: summary.draft_revision.unwrap_or(summary.last_revision),
                updated_at,
                updated_by: storage::actor_ref(actor, &summary.draft_actor_names),
            },
            live: match (
                summary.has_live,
                summary.live_revision,
                summary.published_at,
            ) {
                (true, Some(revision), Some(published_at)) => Some(LiveInfo {
                    revision,
                    published_at,
                }),
                _ => None,
            },
            schedule: schedule.map(|schedule| ScheduleInfo::of(schedule, summary)),
        })
    }
}

/// Whether a stored localization is enabled: its own switch is on and it is reachable.
pub(crate) fn enabled(summary: &LeafSummary) -> bool {
    summary.state == storage::LocalizationState::Enabled && summary.reachable
}
