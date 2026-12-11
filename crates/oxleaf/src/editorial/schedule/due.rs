//! What happens when a scheduled time comes: the job `schedule.run_due` selects the due times and
//! runs one system operation per time through the dispatcher, `PublishScheduled` for a publish and
//! `UnpublishScheduled` for an unpublish, each in a transaction of its own, as the actor who set the
//! schedule with the source `scheduler`.
//!
//! Each operation first claims its time: a conditional update that sets the time to null only while
//! it still holds the value the job read. When it changes no row, another runner did the work and
//! the operation ends without any effect, so parallel runners execute each due time once.

use std::sync::Arc;

use async_trait::async_trait;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::store::{self, Schedule, Time};
use crate::action::events::{LeafPublished, LeafUnpublished, LeafUnscheduled};
use crate::action::{
    Action, ActionCx, ActionMeta, Actor, AuditDraft, ContentEvent, Dispatcher, Error, ErrorData,
    ErrorKind, EventMeta, Outcome, Principal,
};
use crate::audit::{ActorKind, ActorRef};
use crate::editorial::publish::{
    head, publish_problems, record_descendants, record_publish, target_of,
};
use crate::editorial::revision::{self, Pointers, Record};
use crate::editorial::save;
use crate::editorial::{ExecutedJob, JobOutcome, RevisionEvent, ScheduledJob};
use crate::id::RevisionId;
use crate::schema::Problem;
use crate::site::tree;
use crate::storage::{
    DocKind, LeafSummary, NewRevision, PublishFrom, Stamp, StorageRead as _, Variant,
};

/// The job's name, and the `job` of its executed operations.
pub(crate) const NAME: &str = "schedule.run_due";

/// The audit code of a scheduled publish that is cancelled because its snapshot is not valid.
const CANCELLED: &str = "cancelled_schedule";

/// Publishes the scheduled snapshot of a localization whose publish time has come: the system
/// operation of a scheduled publish. Only the scheduler runs it; no client can call it.
///
/// It claims the publish time, then validates the snapshot at both tiers. A valid snapshot becomes
/// the live version with the scheduled time as `published_at` (D-COST-04): every read through a
/// transport after that time sees it, because the catch-up runs first, so that is when it went
/// live for a reader. The revision, the audit entry and the event keep the app clock's now, so a
/// listener sees how late it ran. A slug that waits in it takes
/// effect; a revision `published` is appended that the live version points to, and the working
/// draft too when it pointed to the snapshot's revision. A snapshot with a problem, or whose slug
/// a sibling took meanwhile, is removed instead and nothing goes live. The output is `None` when
/// another runner had claimed the time.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct PublishScheduled {
    schedule: Schedule,
}

impl Action for PublishScheduled {
    type Output = Option<JobOutcome>;
    const META: ActionMeta = ActionMeta {
        name: "PublishScheduled",
        wire_name: "scheduled_publish",
        audit_code: "published",
        event: "LeafPublished",
        title: "Publish a scheduled leaf",
        description: "Publishes the scheduled snapshot of a leaf on one site at its time.",
        needs: &[],
        user_only: false,
        cli: false,
        mcp: false,
        destructive: false,
    };

    /// A system operation is not authorized again: the schedule was, when it was set.
    async fn authorize(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    /// Nothing is read before the claim, so the claim is the transaction's first statement; the
    /// snapshot is validated after it.
    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<Option<JobOutcome>>, Error> {
        let Schedule {
            id,
            leaf,
            site,
            publish_at,
            ..
        } = self.schedule;
        let Some(due) = publish_at else {
            return Err(internal("a scheduled publish without a publish time"));
        };
        if !store::claim(cx.tx(), id, Time::Publish, due).await? {
            return Ok(Outcome::unchanged(None));
        }
        let summary = head(cx.tx(), leaf, &site).await?;
        let Some(snapshot) = cx.tx().scheduled_snapshot(leaf, &site).await? else {
            return Err(internal(&format!(
                "the scheduled publish of {leaf} on {site} has no snapshot"
            )));
        };
        let stamp = save::stamp(cx).await?;
        let now = cx.now();

        let mut problems =
            publish_problems(cx.tx(), &summary.content_type, &site, &snapshot.fields).await?;
        // A slug that waits in the snapshot takes effect before the live version is written; a
        // sibling that took it meanwhile cancels the publish like any other problem.
        let mut changes = Vec::new();
        if problems.is_empty()
            && let Some(current) = summary.slug.as_deref()
            && current != snapshot.slug
        {
            match tree::apply_slug_at(cx.tx(), leaf, &site, &snapshot.slug, now).await {
                Ok(applied) => changes = applied,
                Err(error) => problems = validation_problems(error)?,
            }
        }
        if !problems.is_empty() {
            cx.tx().clear_scheduled(leaf, &site).await?;
            store::finish(cx.tx(), id).await?;
            let after = head(cx.tx(), leaf, &site).await?;
            cx.audit_as(CANCELLED);
            let event = LeafUnscheduled {
                meta: EventMeta::new(Self::META.name, cx.principal(), now),
                leaf,
                site: site.clone(),
                reason: "validation_failed".to_owned(),
            };
            let audit = AuditDraft {
                target: Some(target_of(leaf, &after)),
                site: Some(site),
                site_group: Some(summary.site_group),
                details: json!({
                    "reason": "validation_failed",
                    "publish_at": crate::time::wire(due),
                    "problems": serde_json::to_value(&problems).map_err(|error| internal(&error.to_string()))?,
                }),
            };
            return Ok(Outcome::changed(
                Some(JobOutcome::Cancelled),
                audit,
                vec![Box::new(event)],
            ));
        }

        let recorded = record_publish(cx, &summary, &changes).await?;
        let redirects_created = recorded.count();
        // The live copy's `published_at` and `written_at` are the scheduled time (storage.md 7.2).
        let at_due = Stamp {
            at: due,
            ..stamp.clone()
        };
        cx.tx()
            .publish(leaf, &site, PublishFrom::Scheduled, at_due)
            .await?;
        let revision = cx
            .tx()
            .append_revision(
                leaf,
                &site,
                NewRevision {
                    id: RevisionId::new(),
                    event: RevisionEvent::Published.as_str().to_owned(),
                    from: DocKind::Live,
                    details: Some(json!({})),
                    autosave_run: None,
                    stamp,
                },
            )
            .await?;
        // The working draft follows only when it held the snapshot's content: a save after the
        // schedule keeps its own revision.
        if summary.draft_revision.is_some() && summary.draft_revision == summary.scheduled_revision
        {
            cx.tx()
                .set_revision_pointer(leaf, &site, DocKind::Draft, Some(revision))
                .await?;
        }
        store::finish(cx.tx(), id).await?;
        let after = head(cx.tx(), leaf, &site).await?;

        let meta = EventMeta::new(Self::META.name, cx.principal(), now);
        let mut events: Vec<Box<dyn ContentEvent>> = vec![Box::new(LeafPublished {
            meta: meta.clone(),
            leaf,
            site: site.clone(),
            revision,
            redirects_created,
            scheduled: true,
            scheduled_for: Some(due),
        })];
        events.extend(recorded.events(&meta));
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site),
            site_group: Some(summary.site_group.clone()),
            details: json!({
                "revision": revision,
                "previous_live_revision": previous_live(&summary),
                "scheduled_for": crate::time::wire(due),
                "redirects_created": redirects_created,
            }),
        };
        Ok(Outcome::changed(Some(JobOutcome::Done), audit, events))
    }
}

/// Removes the live version of a localization whose unpublish time has come: the system operation
/// of a scheduled unpublish. Only the scheduler runs it; no client can call it.
///
/// It claims the unpublish time. Without a live version there is nothing to remove: the schedule
/// is cleaned up with no revision, audit entry or event (outcome `skipped`). Otherwise it does what
/// `UnpublishLeaf` does. The output is `None` when another runner had claimed the time.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct UnpublishScheduled {
    schedule: Schedule,
}

impl Action for UnpublishScheduled {
    type Output = Option<JobOutcome>;
    const META: ActionMeta = ActionMeta {
        name: "UnpublishScheduled",
        wire_name: "scheduled_unpublish",
        audit_code: "unpublished",
        event: "LeafUnpublished",
        title: "Unpublish a scheduled leaf",
        description: "Removes the live version of a leaf on one site at its scheduled time.",
        needs: &[],
        user_only: false,
        cli: false,
        mcp: false,
        destructive: true,
    };

    /// A system operation is not authorized again: the schedule was, when it was set.
    async fn authorize(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    /// Nothing is read before the claim, so the claim is the transaction's first statement.
    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<Option<JobOutcome>>, Error> {
        let Schedule {
            id,
            leaf,
            site,
            unpublish_at,
            ..
        } = self.schedule;
        let Some(due) = unpublish_at else {
            return Err(internal("a scheduled unpublish without an unpublish time"));
        };
        if !store::claim(cx.tx(), id, Time::Unpublish, due).await? {
            return Ok(Outcome::unchanged(None));
        }
        let summary = head(cx.tx(), leaf, &site).await?;
        if !summary.has_live {
            store::finish(cx.tx(), id).await?;
            return Ok(Outcome {
                output: Some(JobOutcome::Skipped),
                changed: true,
                audit: AuditDraft {
                    target: Some(target_of(leaf, &summary)),
                    site: Some(site),
                    site_group: Some(summary.site_group),
                    details: json!({}),
                },
                audit_entry: false,
                events: Vec::new(),
            });
        }
        let Some(draft) = cx.tx().load(leaf, &site, Variant::Draft).await? else {
            return Err(internal(&format!(
                "the published localization of {leaf} on {site} has no working draft"
            )));
        };
        let stamp = save::stamp(cx).await?;
        let now = cx.now();

        cx.tx().unpublish(leaf, &site, stamp.clone()).await?;
        // A pending slug takes effect once the live version is gone; the leaf itself answers no
        // path any more, so only its descendants' paths count.
        let changes = match summary.slug.as_deref() {
            Some(current) if current != draft.document.slug => {
                tree::apply_slug_at(cx.tx(), leaf, &site, &draft.document.slug, now).await?
            }
            _ => Vec::new(),
        };
        let recorded = record_descendants(cx, leaf, &changes).await?;
        let redirects_created = recorded.count();
        store::finish(cx.tx(), id).await?;
        let revision = revision::record(
            cx.tx(),
            leaf,
            &site,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Unpublished,
                detail: json!({}),
                stamp: &stamp,
                autosave_run: None,
                before: Pointers::default(),
            },
        )
        .await?
        .number;
        let after = head(cx.tx(), leaf, &site).await?;

        let meta = EventMeta::new(Self::META.name, cx.principal(), now);
        let mut events: Vec<Box<dyn ContentEvent>> = vec![Box::new(LeafUnpublished {
            meta: meta.clone(),
            leaf,
            site: site.clone(),
            revision,
            scheduled: true,
            scheduled_for: Some(due),
        })];
        events.extend(recorded.events(&meta));
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site),
            site_group: Some(summary.site_group),
            details: json!({
                "revision": revision,
                "scheduled_for": crate::time::wire(due),
                "redirects_created": redirects_created,
            }),
        };
        Ok(Outcome::changed(Some(JobOutcome::Done), audit, events))
    }
}

/// The job `schedule.run_due`: every scheduled time at or before now, ordered by that time, a
/// publish before an unpublish of the same time, then by the schedule's `id`; one system operation
/// per time, each in a transaction of its own. An operation that fails is reported with outcome
/// `failed` and stays pending for the next run; the others still run.
pub(crate) struct ScheduleRunDue {
    dispatcher: Arc<Dispatcher>,
}

impl ScheduleRunDue {
    pub(crate) fn new(dispatcher: Arc<Dispatcher>) -> ScheduleRunDue {
        ScheduleRunDue { dispatcher }
    }
}

#[async_trait]
impl ScheduledJob for ScheduleRunDue {
    fn name(&self) -> &'static str {
        NAME
    }

    async fn run(&self, now: Timestamp) -> Vec<ExecutedJob> {
        // Read outside the operations' transactions, so that each claim is the first statement of
        // its transaction.
        let schedules = match store::due(&self.dispatcher.reader().exec(), now).await {
            Ok(schedules) => schedules,
            Err(error) => {
                laravel::report(laravel::Error::msg(format!(
                    "oxleaf: {NAME} could not read the due schedules: {error}"
                )));
                return Vec::new();
            }
        };
        let mut executed = Vec::new();
        for (schedule, time) in in_run_order(schedules, now) {
            let operation = match time {
                Time::Publish => PublishScheduled::META.name,
                Time::Unpublish => UnpublishScheduled::META.name,
            };
            let (leaf, site) = (schedule.leaf, schedule.site.clone());
            let result = match principal_of(&schedule.by) {
                None => Err(internal(&format!(
                    "the schedule {} names an actor the scheduler cannot act as",
                    schedule.id
                ))),
                Some(principal) => match time {
                    Time::Publish => {
                        self.dispatcher
                            .dispatch_system(&principal, PublishScheduled { schedule })
                            .await
                    }
                    Time::Unpublish => {
                        self.dispatcher
                            .dispatch_system(&principal, UnpublishScheduled { schedule })
                            .await
                    }
                },
            };
            let outcome = match result {
                // Another runner claimed it: nothing ran here.
                Ok(None) => continue,
                Ok(Some(outcome)) => outcome,
                Err(error) => {
                    laravel::report(laravel::Error::msg(format!(
                        "oxleaf: {operation} of {leaf} on {site} failed and stays pending: {error}"
                    )));
                    JobOutcome::Failed
                }
            };
            executed.push(ExecutedJob {
                job: NAME.to_owned(),
                operation: Some(operation.to_owned()),
                leaf: Some(leaf),
                asset: None,
                site: Some(site),
                outcome,
            });
        }
        executed
    }
}

/// The due times of `schedules` at `now`, in the order a run executes them: by time, a publish
/// before an unpublish of the same time, then by `id`. A schedule with both times due yields its
/// publish and then its unpublish.
fn in_run_order(schedules: Vec<Schedule>, now: Timestamp) -> Vec<(Schedule, Time)> {
    let mut due: Vec<(Timestamp, u8, i64, Time, Schedule)> = Vec::new();
    for schedule in schedules {
        if let Some(at) = schedule.publish_at.filter(|at| *at <= now) {
            due.push((at, 0, schedule.id, Time::Publish, schedule.clone()));
        }
        if let Some(at) = schedule.unpublish_at.filter(|at| *at <= now) {
            due.push((at, 1, schedule.id, Time::Unpublish, schedule));
        }
    }
    due.sort_by_key(|(at, rank, id, ..)| (*at, *rank, *id));
    due.into_iter()
        .map(|(.., time, schedule)| (schedule, time))
        .collect()
}

/// The scheduler's principal for the actor who set a schedule: a user, or a token with its owner.
/// `None` for an actor the scheduler cannot act as.
pub(crate) fn principal_of(by: &ActorRef) -> Option<Principal> {
    let actor = match (by.kind, by.user, by.token) {
        (ActorKind::User, Some(user), _) => Actor::User { user },
        (ActorKind::Token, Some(owner), Some(token)) => Actor::Token { token, owner },
        (ActorKind::System, ..) => Actor::System,
        _ => return None,
    };
    Some(Principal::scheduler(actor))
}

/// The live revision a publish replaces, or `null` without a live version.
fn previous_live(summary: &LeafSummary) -> Value {
    summary
        .has_live
        .then_some(summary.live_revision)
        .flatten()
        .map_or(Value::Null, Value::from)
}

/// The problems of a `ValidationFailed` error; any other error is handed on.
fn validation_problems(error: Error) -> Result<Vec<Problem>, Error> {
    match error.data {
        ErrorData::ValidationFailed { problems } => Ok(problems),
        _ => Err(error),
    }
}

/// An `internal` error; its cause stays in the message for the log.
fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::LeafId;

    fn schedule(id: i64, publish_at: Option<&str>, unpublish_at: Option<&str>) -> Schedule {
        let time = |text: &str| text.parse::<Timestamp>().expect("a time");
        Schedule {
            id,
            leaf: LeafId::new(),
            site: "demo-en".to_owned(),
            publish_at: publish_at.map(time),
            unpublish_at: unpublish_at.map(time),
            scheduled_at: time("2026-12-01T12:00:00Z"),
            by: ActorRef {
                kind: ActorKind::System,
                user: None,
                name: None,
                token: None,
                token_name: None,
                namespace: None,
            },
        }
    }

    #[test]
    fn due_times_run_by_time_then_publish_before_unpublish_then_by_id() {
        let now: Timestamp = "2026-12-12T00:00:00Z".parse().expect("a time");
        let schedules = vec![
            schedule(1, None, Some("2026-12-10T09:00:00Z")),
            schedule(
                2,
                Some("2026-12-10T09:00:00Z"),
                Some("2026-12-11T09:00:00Z"),
            ),
            schedule(3, Some("2026-12-09T09:00:00Z"), None),
            schedule(4, Some("2026-12-10T09:00:00Z"), None),
            schedule(
                5,
                Some("2026-12-13T09:00:00Z"),
                Some("2026-12-14T09:00:00Z"),
            ),
        ];

        let order: Vec<(i64, Time)> = in_run_order(schedules, now)
            .into_iter()
            .map(|(schedule, time)| (schedule.id, time))
            .collect();

        assert_eq!(
            order,
            [
                (3, Time::Publish),
                (2, Time::Publish),
                (4, Time::Publish),
                (1, Time::Unpublish),
                (2, Time::Unpublish),
            ]
        );
    }

    #[test]
    fn the_scheduler_acts_as_the_user_or_the_token_who_set_the_schedule() {
        let user = crate::id::UserId::from_uuid(uuid::Uuid::from_u128(1)).expect("not nil");
        let token = crate::id::TokenId::from_uuid(uuid::Uuid::from_u128(2)).expect("not nil");
        let by = |kind, user, token| ActorRef {
            kind,
            user,
            name: None,
            token,
            token_name: None,
            namespace: None,
        };

        let as_user = principal_of(&by(ActorKind::User, Some(user), None)).expect("a user");
        let as_token =
            principal_of(&by(ActorKind::Token, Some(user), Some(token))).expect("a token");

        assert_eq!(*as_user.actor(), Actor::User { user });
        assert_eq!(as_user.source(), crate::action::Source::Scheduler);
        assert_eq!(*as_token.actor(), Actor::Token { token, owner: user });
        assert!(principal_of(&by(ActorKind::Extension, None, None)).is_none());
    }
}
