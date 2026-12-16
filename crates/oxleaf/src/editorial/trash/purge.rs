//! Permanent removal: the system operation `PurgeTrashItem`, which the job `trash.purge` runs for
//! every item 30 days after it was trashed, and the action `EmptyTrash`, which purges the whole
//! trash at once. Nothing else removes a leaf or an asset for good.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::TrashKind;
use super::store::{self, TrashItem};
use crate::action::events;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, ContentEvent, Dispatcher, Error, ErrorData,
    ErrorKind, EventMeta, Outcome, Permission,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::Capability;
use crate::editorial::schedule::due::principal_of;
use crate::editorial::{ExecutedJob, JobOutcome, ScheduledJob};
use crate::id::{AssetId, LeafId};
use crate::storage::{StorageError, Tx};

/// The job's name, and the `job` of its executed operations.
pub(crate) const NAME: &str = "trash.purge";

/// One purged trash item, as `EmptyTrash` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PurgedItem {
    /// The purged leaf or asset.
    pub id: Uuid,
    /// `leaf` or `asset`.
    pub kind: TrashKind,
    /// A leaf's title, an asset's filename, as the trash item recorded it.
    pub label: String,
}

impl From<&TrashItem> for PurgedItem {
    fn from(item: &TrashItem) -> PurgedItem {
        PurgedItem {
            id: item.id,
            kind: item.kind,
            label: item.label.clone(),
        }
    }
}

/// Removes every item of the trash for good, install-wide, whatever the caller could list: leaves
/// with their documents and revisions and the redirects that target them, assets with their files.
/// Needs the capability `trash.empty`; an agent token can never run it. An empty trash changes
/// nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyTrash {}

/// What `EmptyTrash` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct EmptiedTrash {
    /// The number of purged trash items.
    pub count: u32,
    /// The purged trash items, newest first.
    pub items: Vec<PurgedItem>,
}

impl Action for EmptyTrash {
    type Output = EmptiedTrash;
    const META: ActionMeta = ActionMeta {
        name: "EmptyTrash",
        wire_name: "trash_empty",
        audit_code: "trash_emptied",
        event: "TrashEmptied",
        title: "Empty the trash",
        description: "Removes every item in the trash permanently, with its files and revisions. \
                      This cannot be undone. Needs the capability trash.empty; an agent token can \
                      never empty the trash.",
        needs: &[Permission::Capability(Capability::TrashEmpty)],
        user_only: true,
        cli: true,
        mcp: true,
        destructive: true,
    };

    /// The capability `trash.empty`, which only a user actor can hold.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), Capability::TrashEmpty, None)
            .await
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<EmptiedTrash>, Error> {
        let items = store::all(cx.tx()).await?;
        if items.is_empty() {
            return Ok(Outcome::unchanged(EmptiedTrash {
                count: 0,
                items: Vec::new(),
            }));
        }
        let mut gone: HashSet<Uuid> = HashSet::new();
        let mut leaves: Vec<LeafId> = Vec::new();
        for item in &items {
            if gone.contains(&item.id) {
                continue;
            }
            // `None`: restored since the list was read; it stays out of the result.
            let Some(purged) = purge_item(cx.tx(), item).await? else {
                continue;
            };
            gone.extend(purged.items.iter().map(|purged| purged.id));
            leaves.extend(purged.leaves);
        }
        let purged: Vec<PurgedItem> = items
            .iter()
            .filter(|item| gone.contains(&item.id))
            .map(PurgedItem::from)
            .collect();
        if purged.is_empty() {
            // Every item was restored meanwhile: nothing changed.
            return Ok(Outcome::unchanged(EmptiedTrash {
                count: 0,
                items: Vec::new(),
            }));
        }
        crate::delivery::redirects::remove_for_leaves(cx.tx(), &leaves).await?;
        crate::editorial::presence::remove_leaves(cx.tx(), &leaves).await?;
        let count = u32::try_from(purged.len()).unwrap_or(u32::MAX);
        let event = events::TrashEmptied {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            count,
            items: purged.clone(),
            descendants: leaves
                .iter()
                .copied()
                .filter(|leaf| !gone.contains(&leaf.as_uuid()))
                .collect(),
        };
        let audit = AuditDraft {
            target: None,
            site: None,
            site_group: None,
            details: json!({ "count": count, "items": purged }),
        };
        Ok(Outcome::changed(
            EmptiedTrash {
                count,
                items: purged,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}

/// What purging one trash item removed.
struct Purged {
    /// The item and the nested items it took along, the item first.
    items: Vec<TrashItem>,
    /// Every purged leaf; empty for an asset.
    leaves: Vec<LeafId>,
}

/// Purges one trash item inside `tx`: a leaf item with every leaf below it, nested trash items
/// included, and their item rows; an asset item through `oxleaf::asset::purge`. The redirects and
/// presence rows of the purged leaves are the caller's.
///
/// The item was read before the purge took its locks (the tree's row, the asset's row), so a
/// restore may have committed in between. When the leaf or asset is no longer in the trash, the
/// item is read again: gone means it was restored, and the answer is `None`, with nothing
/// removed. An item that is still there while its leaf is not in the trash is a leftover record,
/// which is removed.
async fn purge_item(tx: &mut Tx, item: &TrashItem) -> Result<Option<Purged>, Error> {
    match item.kind {
        TrashKind::Leaf => {
            let leaf = LeafId::from_uuid(item.id).map_err(|_| internal("a nil trash item id"))?;
            let leaves = match tx.purge(leaf).await {
                Ok(leaves) => leaves,
                Err(StorageError::NotFound { .. }) => {
                    if store::get(tx, item.id).await?.is_none() {
                        return Ok(None);
                    }
                    // Storage holds no such trash item any more: only the record is left.
                    Vec::new()
                }
                Err(error) => return Err(error.into()),
            };
            store::remove(tx, item.id).await?;
            let nested: Vec<Uuid> = leaves
                .iter()
                .filter(|purged| **purged != leaf)
                .map(|purged| purged.as_uuid())
                .collect();
            let mut items = vec![item.clone()];
            items.extend(store::remove_many(tx, &nested).await?);
            Ok(Some(Purged { items, leaves }))
        }
        TrashKind::Asset => {
            let asset = AssetId::from_uuid(item.id).map_err(|_| internal("a nil trash item id"))?;
            match crate::asset::purge(tx, asset).await {
                Ok(_) => {}
                Err(error)
                    if matches!(error.kind, ErrorKind::NotFound | ErrorKind::Conflict)
                        && store::get(tx, item.id).await?.is_none() =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(error),
            }
            store::remove(tx, item.id).await?;
            Ok(Some(Purged {
                items: vec![item.clone()],
                leaves: Vec::new(),
            }))
        }
    }
}

/// Removes one trash item for good: the system operation of the purge. Only the scheduler runs
/// it, as the actor who moved the item to the trash; no client can call it. An item that is gone
/// already (restored, or purged by another runner) is skipped without effect, and the output is
/// `None`.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct PurgeTrashItem {
    item: Uuid,
}

impl Action for PurgeTrashItem {
    type Output = Option<JobOutcome>;
    const META: ActionMeta = ActionMeta {
        name: "PurgeTrashItem",
        wire_name: "trash_item_purge",
        audit_code: "purged",
        event: "LeafPurged",
        title: "Purge a trash item",
        description: "Removes a leaf or an asset from the trash for good, 30 days after it was \
                      trashed.",
        needs: &[],
        user_only: false,
        cli: false,
        mcp: false,
        destructive: true,
    };

    /// A system operation is not authorized again: the item was, when it was trashed.
    async fn authorize(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<Option<JobOutcome>>, Error> {
        let Some(item) = store::get(cx.tx(), self.item).await? else {
            return Ok(Outcome::unchanged(None));
        };
        let Some(purged) = purge_item(cx.tx(), &item).await? else {
            return Ok(Outcome::unchanged(None));
        };
        crate::delivery::redirects::remove_for_leaves(cx.tx(), &purged.leaves).await?;
        crate::editorial::presence::remove_leaves(cx.tx(), &purged.leaves).await?;
        let meta = EventMeta::new(Self::META.name, cx.principal(), cx.now());
        let also_purged: Vec<Uuid> = purged.items.iter().skip(1).map(|item| item.id).collect();
        let (target_kind, event): (TargetKind, Box<dyn ContentEvent>) = match item.kind {
            TrashKind::Leaf => (
                TargetKind::Leaf,
                Box::new(events::LeafPurged {
                    meta,
                    leaf: LeafId::from_uuid(item.id)
                        .map_err(|_| internal("a nil trash item id"))?,
                    site_group: item.site_group.clone().unwrap_or_default(),
                    descendants: purged
                        .leaves
                        .iter()
                        .copied()
                        .filter(|leaf| leaf.as_uuid() != item.id)
                        .collect(),
                }),
            ),
            TrashKind::Asset => (
                TargetKind::Asset,
                Box::new(events::AssetPurged {
                    meta,
                    asset: AssetId::from_uuid(item.id)
                        .map_err(|_| internal("a nil trash item id"))?,
                }),
            ),
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: target_kind,
                id: Some(item.id),
                label: item.label.clone(),
            }),
            site: None,
            site_group: item.site_group.clone(),
            details: json!({
                "kind": item.kind,
                "child_count": item.child_count,
                "also_purged": also_purged,
            }),
        };
        Ok(Outcome::changed(Some(JobOutcome::Done), audit, vec![event]))
    }
}

/// The job `trash.purge`: every trash item whose purge time is at or before now, by purge time and
/// then insertion order, one `PurgeTrashItem` each in a transaction of its own. An operation that
/// fails is reported with outcome `failed` and stays for the next run; the others still run.
pub(crate) struct TrashPurge {
    dispatcher: Arc<Dispatcher>,
}

impl TrashPurge {
    pub(crate) fn new(dispatcher: Arc<Dispatcher>) -> TrashPurge {
        TrashPurge { dispatcher }
    }
}

#[async_trait]
impl ScheduledJob for TrashPurge {
    fn name(&self) -> &'static str {
        NAME
    }

    async fn run(&self, now: Timestamp) -> Vec<ExecutedJob> {
        let items = match store::due_on(&self.dispatcher.reader().exec(), now).await {
            Ok(items) => items,
            Err(error) => {
                laravel::report(laravel::Error::msg(format!(
                    "oxleaf: {NAME} could not read the due trash items: {error}"
                )));
                return Vec::new();
            }
        };
        let operation = PurgeTrashItem::META.name;
        let mut executed = Vec::new();
        for item in items {
            let (leaf, asset) = match item.kind {
                TrashKind::Leaf => (LeafId::from_uuid(item.id).ok(), None),
                TrashKind::Asset => (None, AssetId::from_uuid(item.id).ok()),
            };
            let result = match principal_of(&item.by) {
                None => Err(internal(&format!(
                    "the trash item {} names an actor the scheduler cannot act as",
                    item.id
                ))),
                Some(principal) => {
                    self.dispatcher
                        .dispatch_system(&principal, PurgeTrashItem { item: item.id })
                        .await
                }
            };
            let outcome = match result {
                // Gone already: restored, or purged with an item above it or by another runner.
                Ok(None) => continue,
                Ok(Some(outcome)) => outcome,
                Err(error) => {
                    laravel::report(laravel::Error::msg(format!(
                        "oxleaf: {operation} of {} failed and stays pending: {error}",
                        item.id
                    )));
                    JobOutcome::Failed
                }
            };
            executed.push(ExecutedJob {
                job: NAME.to_owned(),
                operation: Some(operation.to_owned()),
                leaf,
                asset,
                site: None,
                outcome,
            });
        }
        executed
    }
}

/// An `internal` error; its cause stays in the message for the log.
fn internal(message: &str) -> Error {
    Error::new(ErrorKind::Internal, message, ErrorData::None)
}
