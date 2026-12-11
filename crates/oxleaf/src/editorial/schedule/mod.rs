//! Scheduled publishing: `ScheduleLeaf` sets when the working draft of a leaf on a site goes live,
//! when its live version is removed, or both; `UnscheduleLeaf` cancels that. The schedule of a
//! localization is one row of the schedule store; a scheduled publish also keeps a snapshot of the
//! working draft, which is what goes live at the scheduled time. A due schedule is executed by the
//! job `schedule.run_due` (`due.rs`), which the hourly framework task and the catch-up of each
//! request, generated command and `oxleaf:mcp` tool call run (`catch_up.rs`).

pub(crate) mod catch_up;
pub(crate) mod due;
pub(crate) mod store;

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use self::store::NewSchedule;
use super::publish::{
    PUBLISH, authorized, carried_or_read, checked, head, publish_problems, target_of,
};
use super::revision::{self, Pointers, Record};
use super::save;
use super::{RevisionEvent, ScheduleInfo, Status};
use crate::action::events::{LeafScheduled, LeafUnscheduled};
use crate::action::{Action, ActionCx, ActionMeta, AuditDraft, Error, EventMeta, Handle, Outcome};
use crate::id::{LeafId, RevisionId};
use crate::schema::{FieldPath, Problem, Tier};
use crate::storage::{DocKind, Document, LeafSummary, Version};

/// The message key of a schedule without a publish and an unpublish time.
pub(crate) const REQUIRED: &str = "schedule.required";
/// The message key of a scheduled time that is not later than now.
pub(crate) const FUTURE: &str = "schedule.future";
/// The message key of an unpublish time that is not later than the publish time.
pub(crate) const ORDER: &str = "schedule.order";
/// The message key of a scheduled unpublish of a leaf that is not published, without a publish
/// time.
pub(crate) const PUBLISH_REQUIRED: &str = "schedule.publishRequired";

/// The input path of the publish time: an input member that is not document content.
const PUBLISH_AT: &str = "@publish_at";
/// The input path of the unpublish time.
const UNPUBLISH_AT: &str = "@unpublish_at";

/// What `ScheduleLeaf` and `UnscheduleLeaf` return: the localization's state after the action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LeafScheduleState {
    /// The scheduled or unscheduled leaf.
    pub leaf: LeafId,
    /// The handle of the site.
    pub site: String,
    /// The working draft's version: scheduling does not change it.
    pub version: Version,
    /// The status of the leaf on the site after the action.
    pub status: Status,
    /// The schedule now; `null` after `UnscheduleLeaf`.
    pub schedule: Option<ScheduleInfo>,
}

/// Sets the schedule of a leaf on one site; it replaces the whole schedule, so a time the input
/// leaves out is not scheduled afterwards. With `publish_at`, the working draft must pass both
/// validation tiers; it is copied to the scheduled snapshot, which goes live at that time, and a
/// revision `scheduled` is appended that the working draft and the snapshot point to. Calling it
/// again takes a new snapshot; a save in between does not change the snapshot. Without
/// `publish_at`, a pending snapshot is removed. With `unpublish_at`, the live version is removed at
/// that time. The version does not change.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The site of the schedule.
    pub site: Handle,
    /// The working draft's version the schedule is based on, as `leaf_get` returned it.
    pub base_version: Version,
    /// When the working draft as it is now goes live; later than now.
    #[serde(default, deserialize_with = "crate::time::deserialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub publish_at: Option<Timestamp>,
    /// When the live version is removed; later than now and than `publish_at`.
    #[serde(default, deserialize_with = "crate::time::deserialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub unpublish_at: Option<Timestamp>,
}

impl Action for ScheduleLeaf {
    type Output = LeafScheduleState;
    const META: ActionMeta = ActionMeta {
        name: "ScheduleLeaf",
        wire_name: "leaf_schedule",
        audit_code: "scheduled_publish",
        event: "LeafScheduled",
        title: "Schedule a leaf",
        description: "Schedules when the working draft of a leaf on one site goes live \
                      (publish_at), when its live version is removed (unpublish_at), or both; it \
                      replaces any schedule the leaf has there. Pass the version that leaf_get \
                      returned as base_version; a stale version is refused.",
        needs: PUBLISH,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// An unknown site, an unknown leaf or a leaf outside the site's group is `NotFound`; the
    /// principal needs `publish` on the leaf and site.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = authorized(cx, self.leaf, &self.site).await?;
        cx.carry(target);
        Ok(())
    }

    /// In order: the leaf is not in the trash, it is enabled on the site, `base_version` is the
    /// working draft's version; the rules of the times; and with `publish_at`, the working draft
    /// has no problem of either tier.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = carried_or_read(cx, self.leaf, &self.site).await?;
        let (summary, draft) =
            checked(cx.tx(), target, self.leaf, &self.site, self.base_version).await?;
        let problems = self.time_problems(cx.now(), summary.has_live);
        if !problems.is_empty() {
            return Err(Error::validation_failed(problems));
        }
        if self.publish_at.is_some() {
            let problems =
                publish_problems(cx.tx(), &summary.content_type, &self.site, &draft.fields).await?;
            if !problems.is_empty() {
                return Err(Error::validation_failed(problems));
            }
        }
        cx.carry((summary, draft));
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafScheduleState>, Error> {
        let (summary, _) = match cx.carried::<(LeafSummary, Document)>() {
            Some(checked) => checked,
            None => {
                let target = save::draft_of(cx, self.leaf, &self.site).await?;
                checked(cx.tx(), target, self.leaf, &self.site, self.base_version).await?
            }
        };
        let leaf = self.leaf;
        let site = self.site.into_string();
        let stamp = save::stamp(cx).await?;
        let now = cx.now();
        cx.tx()
            .check_version(leaf, &site, self.base_version)
            .await
            .map_err(|error| save::refused(error, self.base_version))?;

        let revision = match self.publish_at {
            Some(_) => {
                cx.tx()
                    .snapshot_scheduled(leaf, &site, stamp.clone())
                    .await?;
                let number = revision::record(
                    cx.tx(),
                    leaf,
                    &site,
                    Record {
                        id: RevisionId::new(),
                        event: RevisionEvent::Scheduled,
                        detail: json!({
                            "publish_at": wire(self.publish_at),
                            "unpublish_at": wire(self.unpublish_at),
                        }),
                        stamp: &stamp,
                        autosave_run: None,
                        before: Pointers::default(),
                    },
                )
                .await?
                .number;
                cx.tx()
                    .set_revision_pointer(leaf, &site, DocKind::Scheduled, Some(number))
                    .await?;
                Some(number)
            }
            None => {
                if summary.has_scheduled {
                    cx.tx().clear_scheduled(leaf, &site).await?;
                }
                None
            }
        };
        let by = crate::storage::actor_ref(stamp.actor, &stamp.names);
        store::replace(
            cx.tx(),
            leaf,
            &site,
            &NewSchedule {
                publish_at: self.publish_at,
                unpublish_at: self.unpublish_at,
                scheduled_at: now,
                by: &by,
            },
        )
        .await?;
        // The next due time the catch-up of this process keeps may be later than this schedule's:
        // it forgets it once the schedule has committed (editorial-access.md 6.6 rule 3).
        cx.tx()
            .after_commit(|| async {
                if let Some(gate) = catch_up::DueGate::current().await {
                    gate.forget();
                }
                Ok(())
            })
            .await
            .map_err(Error::from)?;
        let after = head(cx.tx(), leaf, &site).await?;
        let schedule = store::read(cx.tx(), leaf, &site)
            .await?
            .map(|schedule| ScheduleInfo::of(&schedule, &after));

        let event = LeafScheduled {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            leaf,
            site: site.clone(),
            publish_at: self.publish_at,
            unpublish_at: self.unpublish_at,
        };
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site.clone()),
            site_group: Some(summary.site_group.clone()),
            details: json!({
                "publish_at": wire(self.publish_at),
                "unpublish_at": wire(self.unpublish_at),
                "revision": revision,
            }),
        };
        let output = LeafScheduleState {
            leaf,
            site,
            version: self.base_version,
            status: after.status,
            schedule,
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

impl ScheduleLeaf {
    /// The problems of the times at `now`, in the order of the rules: at least one time; each time
    /// later than now; the unpublish later than the publish; and without a publish time, a live
    /// version to remove. Without any time only the first rule is reported.
    fn time_problems(&self, now: Timestamp, has_live: bool) -> Vec<Problem> {
        let problem = |path: &str, key: &str| Problem::new(FieldPath::from(path), key, Tier::Save);
        if self.publish_at.is_none() && self.unpublish_at.is_none() {
            return vec![problem(PUBLISH_AT, REQUIRED)];
        }
        let mut problems = Vec::new();
        if self.publish_at.is_some_and(|at| at <= now) {
            problems.push(problem(PUBLISH_AT, FUTURE));
        }
        if self.unpublish_at.is_some_and(|at| at <= now) {
            problems.push(problem(UNPUBLISH_AT, FUTURE));
        }
        if let (Some(publish), Some(unpublish)) = (self.publish_at, self.unpublish_at)
            && unpublish <= publish
        {
            problems.push(problem(UNPUBLISH_AT, ORDER));
        }
        if self.publish_at.is_none() && !has_live {
            problems.push(problem(PUBLISH_AT, PUBLISH_REQUIRED));
        }
        problems
    }
}

/// Cancels the schedule of a leaf on one site: the scheduled publish with its snapshot and the
/// scheduled unpublish. No revision is appended; the revision `scheduled` stays in the history.
/// The version does not change.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnscheduleLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The site of the schedule.
    pub site: Handle,
    /// The working draft's version the cancel is based on, as `leaf_get` returned it.
    pub base_version: Version,
}

impl Action for UnscheduleLeaf {
    type Output = LeafScheduleState;
    const META: ActionMeta = ActionMeta {
        name: "UnscheduleLeaf",
        wire_name: "leaf_unschedule",
        audit_code: "cancelled_schedule",
        event: "LeafUnscheduled",
        title: "Unschedule a leaf",
        description: "Cancels the scheduled publish and the scheduled unpublish of a leaf on one \
                      site. Pass the version that leaf_get returned as base_version; a stale \
                      version is refused.",
        needs: PUBLISH,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// An unknown site, an unknown leaf or a leaf outside the site's group is `NotFound`; the
    /// principal needs `publish` on the leaf and site.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = authorized(cx, self.leaf, &self.site).await?;
        cx.carry(target);
        Ok(())
    }

    /// In order: the leaf is not in the trash, it is enabled on the site, `base_version` is the
    /// working draft's version, and the localization has a schedule.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = carried_or_read(cx, self.leaf, &self.site).await?;
        let (summary, _) =
            checked(cx.tx(), target, self.leaf, &self.site, self.base_version).await?;
        let Some(schedule) = store::read(cx.tx(), self.leaf, &self.site).await? else {
            return Err(Error::conflict(
                "not_scheduled",
                json!({}),
                format!("The leaf has no schedule on {}.", self.site),
            ));
        };
        cx.carry((summary, schedule));
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafScheduleState>, Error> {
        let leaf = self.leaf;
        let (summary, schedule) = match cx.carried::<(LeafSummary, store::Schedule)>() {
            Some(found) => found,
            None => {
                let target = save::draft_of(cx, leaf, &self.site).await?;
                let (summary, _) =
                    checked(cx.tx(), target, leaf, &self.site, self.base_version).await?;
                let schedule = store::read(cx.tx(), leaf, &self.site)
                    .await?
                    .ok_or_else(|| {
                        Error::conflict(
                            "not_scheduled",
                            json!({}),
                            format!("The leaf has no schedule on {}.", self.site),
                        )
                    })?;
                (summary, schedule)
            }
        };
        let site = self.site.into_string();
        let now = cx.now();
        cx.tx()
            .check_version(leaf, &site, self.base_version)
            .await
            .map_err(|error| save::refused(error, self.base_version))?;

        if summary.has_scheduled {
            cx.tx().clear_scheduled(leaf, &site).await?;
        }
        store::delete(cx.tx(), leaf, &site).await?;
        let after = head(cx.tx(), leaf, &site).await?;

        let event = LeafUnscheduled {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            leaf,
            site: site.clone(),
            reason: "cancelled".to_owned(),
        };
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site.clone()),
            site_group: Some(summary.site_group.clone()),
            details: json!({
                "publish_at": wire(schedule.publish_at),
                "unpublish_at": wire(schedule.unpublish_at),
                "reason": "cancelled",
            }),
        };
        let output = LeafScheduleState {
            leaf,
            site,
            version: self.base_version,
            status: after.status,
            schedule: None,
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

/// An optional time in its JSON form, or `null`.
fn wire(at: Option<Timestamp>) -> Value {
    at.map_or(Value::Null, |at| Value::from(crate::time::wire(at)))
}
