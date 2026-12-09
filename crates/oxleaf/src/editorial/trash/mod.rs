//! The trash. Deleting never removes anything at once: [`DeleteLeaf`] moves a leaf with its
//! subtree to the trash, for the whole site group, and `oxleaf::asset::DeleteAsset` moves an asset
//! there. A trashed item behaves as deleted: reads answer `NotFound`, writes `Trashed`, site
//! requests 404, and a reference to it is a missing item. [`RestoreLeaf`] and
//! `oxleaf::asset::RestoreAsset` bring an item back as it was. Permanent removal happens only
//! through the job `trash.purge`, which purges an item 30 days after it was trashed, or through
//! [`EmptyTrash`], which a user with `trash.empty` runs and an agent token never can.
//!
//! [`TrashList`] (`trash_list`) lists the items a principal may restore, and [`LeafDeleteCheck`]
//! (`leaf_delete_check`) tells the admin's delete dialog what a `DeleteLeaf` would meet. The
//! functions [`put_asset`], [`take_asset`] and [`is_trashed`] are how the asset actions share this
//! trash.

mod delete;
mod list;
pub(crate) mod purge;
mod restore;
pub(crate) mod store;

use std::collections::BTreeMap;

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use self::delete::{
    DeleteCheck, DeleteCheckState, DeleteLeaf, LeafDeleteCheck, LeafTrashed, delete_check,
};
pub use self::list::{TrashBlockedBy, TrashList, TrashListItem};
pub(crate) use self::purge::TrashPurge;
pub use self::purge::{EmptiedTrash, EmptyTrash, PurgedItem};
pub use self::restore::{LeafRestoredState, RestoreLeaf, SiteStatus};

use self::store::NewItem;
use crate::action::{Error, ErrorData, ErrorKind};
use crate::audit::ActorRef;
use crate::id::{AssetId, LeafId};
use crate::storage::{LocalizationState, StorageRead as _, Tx};

/// The kind of a trash item. Its wire form is lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TrashKind {
    /// `leaf`: a leaf with the part of its subtree that went with it.
    Leaf,
    /// `asset`: one asset.
    Asset,
}

impl TrashKind {
    /// The wire form: `leaf` or `asset`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            TrashKind::Leaf => "leaf",
            TrashKind::Asset => "asset",
        }
    }

    /// The kind of a wire form, or `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<TrashKind> {
        [TrashKind::Leaf, TrashKind::Asset]
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// Registers a trashed asset as a trash item inside the asset action's transaction: kind `asset`,
/// the asset's id, its filename as label, the acting actor and the app clock's now. Returns the
/// purge time, 30 days later.
///
/// # Errors
///
/// The errors of the statement, also when the asset already has an item.
pub async fn put_asset(
    tx: &mut Tx,
    asset: AssetId,
    filename: &str,
    actor: &ActorRef,
) -> Result<Timestamp, Error> {
    let now = tx.shared().clock.now();
    put_asset_at(tx, asset, filename, actor, now).await
}

/// [`put_asset`] at a given time: the dispatch's now.
pub(crate) async fn put_asset_at(
    tx: &mut Tx,
    asset: AssetId,
    filename: &str,
    actor: &ActorRef,
    at: Timestamp,
) -> Result<Timestamp, Error> {
    store::insert(
        tx,
        &NewItem {
            id: asset.as_uuid(),
            kind: TrashKind::Asset,
            site_group: None,
            content_type: None,
            parent: None,
            label: filename,
            titles: &BTreeMap::new(),
            child_count: 0,
            trashed_at: at,
            by: actor,
        },
    )
    .await
}

/// Removes the trash item of a restored asset inside the asset action's transaction.
///
/// # Errors
///
/// `Conflict` with the reason `not_in_trash` when the asset has no trash item; the errors of the
/// statement.
pub async fn take_asset(tx: &mut Tx, asset: AssetId) -> Result<(), Error> {
    if store::remove(tx, asset.as_uuid()).await? {
        Ok(())
    } else {
        Err(not_in_trash(&format!(
            "The asset {asset} is not in the trash."
        )))
    }
}

/// Whether the leaf or asset `id` is a trash item.
///
/// # Errors
///
/// The errors of the read.
pub async fn is_trashed(tx: &mut Tx, id: Uuid) -> Result<bool, Error> {
    Ok(store::get(tx, id).await?.is_some())
}

/// Records the trash item of a leaf that storage just moved to the trash with `entered` (the leaf
/// first, then the other leaves that went with it): its group, content type, parent, label and
/// titles from its localizations, who trashed it and when. Returns the purge time.
///
/// # Errors
///
/// `NotFound` for a leaf without rows; the errors of the reads and the statement.
pub(crate) async fn record_leaf(
    tx: &mut Tx,
    leaf: LeafId,
    entered: &[LeafId],
    by: &ActorRef,
    at: Timestamp,
) -> Result<Timestamp, Error> {
    let rows = tx.localizations(leaf).await?;
    let Some(head) = rows.first() else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    let site_group = head.site_group.clone();
    let content_type = head.content_type.clone();
    let parent = crate::storage::place(&mut tx.exec(), leaf)
        .await?
        .and_then(|place| place.ancestors.first().copied());
    let (label, titles) = labels(&rows);
    let child_count = u32::try_from(entered.len().saturating_sub(1)).unwrap_or(u32::MAX);
    store::insert(
        tx,
        &NewItem {
            id: leaf.as_uuid(),
            kind: TrashKind::Leaf,
            site_group: Some(&site_group),
            content_type: Some(&content_type),
            parent,
            label: &label,
            titles: &titles,
            child_count,
            trashed_at: at,
            by,
        },
    )
    .await
}

/// The label and the titles of a leaf from its rows in group order: the title on the first site
/// where it has a document, and the title on every such site.
pub(crate) fn labels(rows: &[crate::storage::LeafSummary]) -> (String, BTreeMap<String, String>) {
    let documented: Vec<&crate::storage::LeafSummary> = rows
        .iter()
        .filter(|row| row.state != LocalizationState::Absent)
        .collect();
    let label = documented
        .first()
        .map(|row| row.title.clone())
        .unwrap_or_default();
    let titles = documented
        .iter()
        .map(|row| (row.site.clone(), row.title.clone()))
        .collect();
    (label, titles)
}

/// The `Trashed` error of a write on `leaf`, which is in the trash as part of the item of `item`:
/// who trashed it and when, from the trash item. A leaf whose item has no record yet answers
/// without them.
pub(crate) async fn trashed_leaf(tx: &mut Tx, leaf: LeafId, item: LeafId) -> Error {
    let message = format!("The leaf {leaf} is in the trash.");
    match store::get(tx, item.as_uuid()).await {
        Ok(Some(item)) => Error::new(
            ErrorKind::Trashed,
            message,
            ErrorData::Trashed {
                trashed_by: item.by,
                trashed_at: item.trashed_at,
            },
        ),
        Ok(None) => Error::new(ErrorKind::Trashed, message, ErrorData::None),
        Err(error) => error,
    }
}

/// The error of an action on `leaf` that found it in the trash without the trash's record: the
/// full `Trashed` error when `error` is a bare one, any other error as it is.
pub(crate) async fn completed(tx: &mut Tx, leaf: LeafId, error: Error) -> Error {
    if error.kind != ErrorKind::Trashed || error.data != ErrorData::None {
        return error;
    }
    match crate::storage::place(&mut tx.exec(), leaf).await {
        Ok(Some(place)) => match place.trashed_in {
            Some(item) => trashed_leaf(tx, leaf, item).await,
            None => error,
        },
        Ok(None) => error,
        Err(storage) => Error::from(storage),
    }
}

/// `Conflict` with the reason `not_in_trash`.
pub(crate) fn not_in_trash(message: &str) -> Error {
    Error::conflict("not_in_trash", serde_json::json!({}), message)
}
