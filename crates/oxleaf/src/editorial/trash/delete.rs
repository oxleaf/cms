//! `DeleteLeaf`, and the check before it that the admin's delete dialog reads, `leaf_delete_check`.

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::action::events;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, Error, ErrorData, ErrorKind, EventMeta, Outcome,
    Permission, Principal, Read, ReadCx, ReadMeta,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::{Access, LeafAction};
use crate::editorial::read::{UsageRow, usage_row, visible_usages};
use crate::editorial::schedule::store as schedules;
use crate::id::LeafId;
use crate::storage::{StorageError, StorageRead, Usage, UsageList};

/// The leaf action both trash actions of a leaf need.
pub(super) const DELETE: &[Permission] = &[Permission::Leaf(LeafAction::Delete)];

/// The most usages an `InUse` error and the check carry.
const USAGES_SHOWN: u32 = 50;

/// Moves a leaf with its subtree to the trash, on every site of its site group at once. Nothing is
/// removed: the trashed leaves keep their documents, revisions, slugs and places, and a restore
/// brings them back. Their schedules are cancelled for good. A subtree that is still referenced
/// from a leaf outside it cannot be deleted.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteLeaf {
    /// The leaf to move to the trash, with its subtree.
    pub leaf: LeafId,
}

/// What `DeleteLeaf` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LeafTrashed {
    /// The leaf that went to the trash.
    pub leaf: LeafId,
    /// The other leaves that went to the trash with it.
    pub child_count: u32,
    /// When the trash item is purged: 30 days after now.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub purge_at: Timestamp,
    /// The schedules the delete cancelled.
    pub cancelled_schedules: u32,
}

impl Action for DeleteLeaf {
    type Output = LeafTrashed;
    const META: ActionMeta = ActionMeta {
        name: "DeleteLeaf",
        wire_name: "leaf_delete",
        audit_code: "trashed",
        event: "LeafTrashed",
        title: "Move a leaf to the trash",
        description: "Moves a leaf with everything below it to the trash, on every site of its \
                      group. It can be restored for 30 days and is purged after that. A leaf that \
                      is still referenced from outside its subtree cannot be deleted.",
        needs: DELETE,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: true,
    };

    /// The leaf exists (`NotFound`), and the principal holds `delete` on every leaf of the subtree
    /// on every site where that leaf has a document.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if crate::storage::place(&mut cx.tx().exec(), self.leaf)
            .await?
            .is_none()
        {
            return Err(Error::not_found("leaf", self.leaf.to_string()));
        }
        cx.access().subtree_delete(cx.principal(), self.leaf).await
    }

    /// The leaf is not in the trash (`Trashed`), and nothing outside the subtree that is not in
    /// the trash refers to the subtree from a working draft or a live version (`InUse`).
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let place = crate::storage::place(&mut cx.tx().exec(), self.leaf)
            .await?
            .ok_or_else(|| Error::not_found("leaf", self.leaf.to_string()))?;
        if let Some(item) = place.trashed_in {
            return Err(super::trashed_leaf(cx.tx(), self.leaf, item).await);
        }
        let (tx, access, principal, _) = cx.split();
        let usages = blocking(&*tx, access, principal, self.leaf).await?;
        if usages.total > 0 {
            return Err(in_use(&usages));
        }
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafTrashed>, Error> {
        let leaf = self.leaf;
        let now = cx.now();
        let actor = *cx.principal().actor();
        let by = crate::action::actor_ref(cx.tx(), actor).await?;
        let stamp = crate::editorial::save::stamp(cx).await?;
        let entered = match cx.tx().trash(leaf, stamp).await {
            Ok(entered) => entered,
            Err(StorageError::Trashed { item, .. }) => {
                return Err(super::trashed_leaf(cx.tx(), leaf, item).await);
            }
            Err(error) => return Err(error.into()),
        };
        let cancelled = schedules::take_of_leaves(cx.tx(), &entered).await?;
        crate::editorial::presence::remove_leaves(cx.tx(), &entered).await?;
        let purge_at = super::record_leaf(cx.tx(), leaf, &entered, &by, now).await?;
        let rows = cx.tx().localizations(leaf).await?;
        let site_group = rows
            .first()
            .map(|row| row.site_group.clone())
            .unwrap_or_default();
        let (label, _) = super::labels(&rows);
        let child_count = u32::try_from(entered.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let cancelled_count = u32::try_from(cancelled.len()).unwrap_or(u32::MAX);

        let details_cancelled: Vec<Value> = cancelled
            .iter()
            .map(|schedule| {
                json!({
                    "leaf": schedule.leaf,
                    "site": schedule.site,
                    "publish_at": schedule.publish_at.map(crate::time::wire),
                    "unpublish_at": schedule.unpublish_at.map(crate::time::wire),
                })
            })
            .collect();
        let event = events::LeafTrashed {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            leaf,
            site_group: site_group.clone(),
            child_count,
            descendants: entered
                .iter()
                .copied()
                .filter(|entry| *entry != leaf)
                .collect(),
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(leaf.as_uuid()),
                label,
            }),
            site: None,
            site_group: Some(site_group),
            details: json!({
                "child_count": child_count,
                "purge_at": crate::time::wire(purge_at),
                "cancelled_schedules": details_cancelled,
            }),
        };
        Ok(Outcome::changed(
            LeafTrashed {
                leaf,
                child_count,
                purge_at,
                cancelled_schedules: cancelled_count,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}

/// The usages of `leaf`'s subtree that block its delete: references from working drafts and live
/// versions of leaves outside the subtree and outside the trash, with the total of every one, and
/// at most 50 rows of those in leaves the principal may view, as `leaf_usages` lists them.
async fn blocking(
    read: &dyn StorageRead,
    access: &Access,
    principal: &Principal,
    leaf: LeafId,
) -> Result<UsageList, Error> {
    visible_usages(read, access, principal, leaf, Some(USAGES_SHOWN)).await
}

/// The `InUse` error of a delete that `usages` block: the rows of `leaf_usages` and the total.
fn in_use(usages: &UsageList) -> Error {
    let rows: Vec<Value> = usages
        .items
        .iter()
        .map(|usage| serde_json::to_value(usage_row(usage)).unwrap_or(Value::Null))
        .collect();
    let total = u32::try_from(usages.total).unwrap_or(u32::MAX);
    let message = match total {
        1 => "The leaf or a leaf below it is used in 1 place.".to_owned(),
        n => format!("The leaf or a leaf below it is used in {n} places."),
    };
    Error::new(
        ErrorKind::InUse,
        message,
        ErrorData::InUse {
            usages: rows,
            total,
        },
    )
}

/// What a `DeleteLeaf` would meet: the number of leaves that would go to the trash with the leaf,
/// and the usages that would block it.
#[derive(Clone, Debug)]
pub struct DeleteCheck {
    /// The leaves below the leaf that would go to the trash with it.
    pub child_count: u32,
    /// The usages that would block the delete in leaves the principal may view, at most 50.
    pub blocking: Vec<Usage>,
    /// Every usage that would block the delete, also those in leaves the principal may not view;
    /// the delete is blocked when it is above 0.
    pub total: u64,
}

/// What a `DeleteLeaf` of `leaf` by `principal` would meet: the facts the admin's delete dialog
/// shows before the user confirms. It needs the permission of `DeleteLeaf` and writes nothing.
///
/// # Errors
///
/// `NotFound` for a leaf that does not exist or is in the trash; `PermissionDenied` as for
/// `DeleteLeaf`; the storage errors of the reads.
///
/// # Panics
///
/// Panics outside an app.
pub async fn delete_check(principal: &Principal, leaf: LeafId) -> Result<DeleteCheck, Error> {
    let runtime = laravel::resolve::<crate::action::Runtime>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    checked(
        &*runtime.storage,
        &runtime.access,
        &runtime.reader,
        principal,
        leaf,
    )
    .await
}

/// [`delete_check`] on the given services.
async fn checked(
    read: &dyn StorageRead,
    access: &Access,
    reader: &crate::storage::Reader,
    principal: &Principal,
    leaf: LeafId,
) -> Result<DeleteCheck, Error> {
    let stored = read.localizations(leaf).await?;
    if stored.is_empty() || stored.iter().any(|row| row.trashed_in.is_some()) {
        return Err(Error::not_found("leaf", leaf.to_string()));
    }
    access.subtree_delete(principal, leaf).await?;
    let members = crate::storage::subtree(&mut reader.exec(), leaf).await?;
    let usages = blocking(read, access, principal, leaf).await?;
    Ok(DeleteCheck {
        child_count: u32::try_from(members.len().saturating_sub(1)).unwrap_or(u32::MAX),
        blocking: usages.items,
        total: usages.total,
    })
}

/// The input of `leaf_delete_check`: the leaf a delete would move to the trash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeafDeleteCheck {
    /// The leaf.
    pub leaf: LeafId,
}

/// What `leaf_delete_check` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DeleteCheckState {
    /// The leaves below the leaf that would go to the trash with it.
    pub child_count: u32,
    /// The usages that would block the delete, as rows of `leaf_usages`: those in leaves you may
    /// view, at most 50.
    pub blocking: Vec<UsageRow>,
    /// Every usage that would block the delete, also those in leaves you may not view; the
    /// delete is blocked when it is above 0.
    pub total: u64,
}

/// `leaf_delete_check`: exactly the authorization of `DeleteLeaf`.
impl Read for LeafDeleteCheck {
    type Output = DeleteCheckState;
    const META: ReadMeta = ReadMeta {
        name: "leaf_delete_check",
        struct_name: "LeafDeleteCheck",
        title: "Check a delete",
        description: "Returns how many leaves would go to the trash with a leaf and the usages \
                      that would block deleting it, without deleting anything.",
        needs: DELETE,
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<DeleteCheckState, Error> {
        let check = checked(
            cx.storage(),
            cx.access(),
            cx.reader(),
            cx.principal(),
            self.leaf,
        )
        .await?;
        Ok(DeleteCheckState {
            child_count: check.child_count,
            blocking: check.blocking.iter().map(usage_row).collect(),
            total: check.total,
        })
    }
}
