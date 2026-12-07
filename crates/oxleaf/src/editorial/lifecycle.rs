//! The lifecycle of a localization as reads show it: status, whether it is enabled, the working
//! draft's version and revision, the live version and the schedule.

use laravel::time::Timestamp;
use serde::Serialize;

use super::Status;
use crate::audit::ActorRef;
use crate::storage::{self, LeafSummary, Version};

/// The lifecycle of a leaf on a site that has a document there. `leaf_get` returns its members
/// next to the document; a localization without a document has none of them but `status`
/// (`disabled`) and `enabled` (`false`).
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct Lifecycle {
    pub status: Status,
    /// The leaf is switched on for the site and no ancestor is switched off there.
    pub enabled: bool,
    /// The working draft's version.
    pub version: Version,
    pub draft: DraftInfo,
    pub live: Option<LiveInfo>,
    pub schedule: Option<ScheduleInfo>,
}

/// The working draft: the revision that holds the same content, and the last write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DraftInfo {
    #[schemars(range(min = 1))]
    pub revision: u32,
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub updated_at: Timestamp,
    /// Who wrote it last, with the names stored then.
    pub updated_by: ActorRef,
}

/// The live version: the revision that holds the same content, and when it went live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LiveInfo {
    #[schemars(range(min = 1))]
    pub revision: u32,
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub published_at: Timestamp,
}

/// A scheduled publish, a scheduled unpublish, or both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ScheduleInfo {
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub publish_at: Option<Timestamp>,
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub unpublish_at: Option<Timestamp>,
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub scheduled_at: Timestamp,
    pub scheduled_by: ActorRef,
    /// The revision of the scheduled snapshot; set when `publish_at` is set.
    pub snapshot_revision: Option<u32>,
    /// The snapshot is the working draft's revision; set when `publish_at` is set.
    pub snapshot_is_current: Option<bool>,
}

impl Lifecycle {
    /// The lifecycle of a stored localization; `None` for a placeholder, which has no document.
    /// No schedule is stored yet, so `schedule` is `None`.
    pub(crate) fn of(summary: &LeafSummary) -> Option<Lifecycle> {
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
            schedule: None,
        })
    }
}

/// Whether a stored localization is enabled: its own switch is on and it is reachable.
pub(crate) fn enabled(summary: &LeafSummary) -> bool {
    summary.state == storage::LocalizationState::Enabled && summary.reachable
}
