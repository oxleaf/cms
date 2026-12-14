//! The trash for assets: `DeleteAsset`, `RestoreAsset`, [`purge`], and moving an asset's objects
//! between their live keys and the trash prefix.
//!
//! The beta has one public disk, so a trashed asset's objects move to `_trash/{trash_token}/…` on
//! the same disk, where no URL that was handed out reaches them, and a restore moves them back. The
//! move is after-commit work: the asset's state in the database is what counts, a disk error is
//! logged, and `uploads.sweep` repeats the move until it is done (see [`settle_on`]).

use std::collections::HashSet;

use laravel::config::filesystems::DiskConfig;
use laravel::db::{FromRow, col, values};
use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::derivatives::{self, derivative_key};
use super::rows::{self, ASSETS, AssetRow, RowChange, actor_columns, query_error};
use super::sweep::GARBAGE;
use super::update::{asset_audit, focal_point_of, library_asset, output};
use super::{AssetDetail, AssetStore, hand_off_search, original_key, path_key, with_suffix};
use crate::action::events::{AssetRestored, AssetTrashed};
use crate::action::{
    Action, ActionCx, ActionMeta, Actor, Error, ErrorData, ErrorKind, EventMeta, Outcome,
    Permission,
};
use crate::audit::ActorRef;
use crate::auth::Capability;
use crate::id::AssetId;
use crate::storage::{Exec, Storage, Tx};

/// Moves an asset to the trash. Its row, metadata, folder, focal point and derivatives are kept,
/// but it behaves as deleted: reads answer `NotFound`, lists and counts leave it out, its file and
/// transform URLs answer 404. An asset that is still used cannot be deleted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteAsset {
    /// The asset to move to the trash.
    pub asset: AssetId,
}

/// What `DeleteAsset` returns: an object without members.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DeletedAsset {}

/// Brings an asset back from the trash: its file URLs answer again, its folder is recreated when
/// it was deleted meanwhile, and a filename an asset in the library now uses gets a suffix.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreAsset {
    /// The asset in the trash.
    pub asset: AssetId,
}

/// What `RestoreAsset` returns.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct RestoredAsset {
    /// The asset as `asset_get` returns it.
    pub asset: AssetDetail,
    /// The filename the asset had in the trash when it got a suffix; `null` otherwise.
    pub renamed_from: Option<String>,
}

/// A purged asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgedAsset {
    /// The asset's identifier.
    pub id: AssetId,
    /// Its filename.
    pub filename: String,
}

impl Action for DeleteAsset {
    type Output = DeletedAsset;
    const META: ActionMeta = ActionMeta {
        name: "DeleteAsset",
        wire_name: "asset_delete",
        audit_code: "trashed",
        event: "AssetTrashed",
        title: "Move an asset to the trash",
        description: "Moves an asset to the trash; its file URLs answer 404 until it is restored, \
                      and it is purged after 30 days. A used asset cannot be deleted. Needs the \
                      capability assets.delete.",
        needs: &[Permission::Capability(Capability::AssetsDelete)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: true,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsDelete, None)
            .await
    }

    /// The asset is in the library (`NotFound`, `Trashed`) and has no usage (`InUse`, with the
    /// usages the principal may see).
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let row = library_asset(cx.tx(), self.asset).await?;
        let (tx, access, principal, sites) = cx.split();
        let usages = super::usages::list(&*tx, access, principal, sites, self.asset).await?;
        if usages.total > 0 {
            let total = u32::try_from(usages.total).unwrap_or(u32::MAX);
            let message = match total {
                1 => "The asset is used in 1 place.".to_owned(),
                n => format!("The asset is used in {n} places."),
            };
            return Err(Error::new(
                ErrorKind::InUse,
                message,
                ErrorData::InUse {
                    usages: usages
                        .items
                        .iter()
                        .take(50)
                        .map(|usage| serde_json::to_value(usage).unwrap_or_default())
                        .collect(),
                    total,
                },
            ));
        }
        cx.carry(row);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<DeletedAsset>, Error> {
        let row = match cx.carried::<AssetRow>() {
            Some(row) => row,
            None => library_asset(cx.tx(), self.asset).await?,
        };
        let now = cx.now();
        let actor = *cx.principal().actor();
        let by = crate::action::actor_ref(cx.tx(), actor).await?;
        trash_row(cx.tx(), &row, actor, now, None).await?;
        crate::editorial::trash::put_asset_at(cx.tx(), row.id, &row.filename, &by, now).await?;
        hand_off_search(cx.tx(), row.id).await?;
        move_after_commit(cx.tx(), row.id).await?;
        let event = AssetTrashed {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            asset: row.id,
            filename: row.filename.clone(),
        };
        Ok(Outcome::changed(
            DeletedAsset {},
            asset_audit(row.id, row.filename, json!({})),
            vec![Box::new(event)],
        ))
    }
}

impl Action for RestoreAsset {
    type Output = RestoredAsset;
    const META: ActionMeta = ActionMeta {
        name: "RestoreAsset",
        wire_name: "asset_restore",
        audit_code: "restored_from_trash",
        event: "AssetRestored",
        title: "Restore an asset from the trash",
        description: "Brings an asset back from the trash with its metadata; its folder is \
                      recreated if needed and a taken filename gets a suffix. Needs the capability \
                      assets.delete.",
        needs: &[Permission::Capability(Capability::AssetsDelete)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsDelete, None)
            .await
    }

    /// The asset exists (`NotFound`, also when purged) and is in the trash (`Conflict` with the
    /// reason `not_in_trash`). The row stays locked until the commit, so a purge that runs at the
    /// same moment either finds the asset restored or has removed it before this read.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let id = self.asset;
        let row = cx
            .tx()
            .scope(async |tx| rows::by_id_for_update(&tx.framework(), id).await)
            .await?
            .ok_or_else(|| Error::not_found("asset", id.to_string()))?;
        if row.trashed_at.is_none() {
            return Err(crate::editorial::trash::not_in_trash(&format!(
                "The asset {id} is not in the trash."
            )));
        }
        cx.carry(row);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<RestoredAsset>, Error> {
        let id = self.asset;
        let row = match cx.carried::<AssetRow>() {
            Some(row) => row,
            None => cx
                .tx()
                .scope(async |tx| rows::by_id(&tx.framework(), id).await)
                .await?
                .ok_or_else(|| Error::not_found("asset", id.to_string()))?,
        };
        let now = cx.now();
        let actor = *cx.principal().actor();
        let folder = super::recreate_path(cx.tx(), &row.folder, now).await?;
        let filename = cx
            .tx()
            .scope(async |tx| -> Result<String, Error> {
                let exec = tx.framework();
                let taken: Vec<String> = rows::library(&exec, Some(&path_key(&folder)), None)
                    .await?
                    .into_iter()
                    .filter(|other| other.id != id)
                    .map(|other| other.filename)
                    .collect();
                let filename = with_suffix(&row.filename, |name| taken.iter().any(|t| t == name));
                let change = RowChange {
                    filename: &filename,
                    folder: &folder,
                    credit: &row.credit,
                    focal_point: focal_point_of(&row),
                    actor,
                    at: now,
                };
                rows::update(&exec, id, None, &change).await?;
                exec.table(ASSETS)?
                    .filter(col("id").eq(id))
                    .update(values! { trashed_at: Option::<Timestamp>::None })
                    .await
                    .map_err(query_error)?;
                Ok(filename)
            })
            .await?;
        crate::editorial::trash::take_asset(cx.tx(), id).await?;
        hand_off_search(cx.tx(), id).await?;
        move_after_commit(cx.tx(), id).await?;
        let pending = cx
            .tx()
            .scope(async |tx| derivatives::rows_of(&tx.framework(), &[id]).await)
            .await?
            .iter()
            .any(|derivative| derivative.state == "pending");
        if pending {
            super::generate::dispatch_after_commit(cx.tx(), id).await?;
        }
        let asset = output(cx, id).await?;
        let renamed_from = (filename != row.filename).then(|| row.filename.clone());
        let event = AssetRestored {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            asset: id,
            filename: filename.clone(),
        };
        Ok(Outcome::changed(
            RestoredAsset {
                asset,
                renamed_from,
            },
            asset_audit(id, filename, json!({})),
            vec![Box::new(event)],
        ))
    }
}

/// Removes a trashed asset for good, inside the caller's transaction: every object of the asset,
/// under the trash prefix and under its live keys, goes to the garbage table, and its rows of
/// `oxleaf_asset_derivatives`, `oxleaf_asset_meta` and `oxleaf_assets` are deleted. After the
/// outermost commit the objects are deleted with their garbage rows; what a disk error leaves
/// behind, `uploads.sweep` deletes on a later run. The audit entry and the event are the caller's.
///
/// # Errors
///
/// `NotFound` for an unknown asset; `Conflict` with the reason `not_in_trash` for an asset in the
/// library; the errors of the statements.
pub async fn purge(tx: &mut Tx, asset: AssetId) -> Result<PurgedAsset, Error> {
    let at = crate::clock::truncate_to_millis(tx.shared().clock.now());
    let keys = tx
        .scope(async |tx| -> Result<(String, Vec<String>), Error> {
            let exec = tx.framework();
            // Locked until the commit: a restore that commits first is seen here (`not_in_trash`),
            // and one that comes later waits and then finds the asset gone.
            let row = rows::by_id_for_update(&exec, asset)
                .await?
                .ok_or_else(|| Error::not_found("asset", asset.to_string()))?;
            if row.trashed_at.is_none() {
                return Err(crate::editorial::trash::not_in_trash(&format!(
                    "The asset {asset} is not in the trash."
                )));
            }
            let state = trash_state(&exec, asset).await?;
            let mut keys = Vec::new();
            for live in live_keys(&exec, &row).await? {
                if let Some(token) = state
                    .as_ref()
                    .and_then(|state| state.trash_token.as_deref())
                {
                    keys.push(trash_key(token, &live));
                }
                keys.push(live);
            }
            for key in &keys {
                exec.table(GARBAGE)?
                    .insert_or_ignore(values! {
                        id: uuid::Uuid::new_v4(),
                        storage_key: key.as_str(),
                        created_at: at,
                    })
                    .await
                    .map_err(query_error)?;
            }
            for table in [derivatives::DERIVATIVES, rows::META] {
                exec.table(table)?
                    .filter(col("asset_id").eq(asset))
                    .delete()
                    .await
                    .map_err(query_error)?;
            }
            exec.table(ASSETS)?
                .filter(col("id").eq(asset))
                .delete()
                .await
                .map_err(query_error)?;
            Ok((row.filename, keys))
        })
        .await?;
    let (filename, keys) = keys;
    tx.remove_asset_doc(asset).await?;
    tx.after_commit(move || async move {
        if let Err(error) = delete_garbage(&keys).await {
            tracing::warn!(
                target: "oxleaf",
                "oxleaf: the objects of the purged asset {asset} are left to the sweep: {error}"
            );
        }
        Ok(())
    })
    .await
    .map_err(Error::from)?;
    Ok(PurgedAsset {
        id: asset,
        filename,
    })
}

/// Deletes the objects at `keys` and then their garbage rows; an object the disk does not delete
/// keeps its row for the sweep.
async fn delete_garbage(keys: &[String]) -> Result<(), Error> {
    let storage = super::generate::storage().await?;
    let store = AssetStore::current().await;
    let mut deleted = Vec::with_capacity(keys.len());
    for key in keys {
        if store.delete(key).await.is_ok() {
            deleted.push(key.clone());
        }
    }
    if deleted.is_empty() {
        return Ok(());
    }
    super::generate::write(&*storage, async |exec| -> Result<(), Error> {
        exec.table(GARBAGE)?
            .filter(col("storage_key").is_in(deleted))
            .delete()
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The trash columns of an asset row.
#[derive(Clone, Debug, FromRow)]
pub(crate) struct TrashState {
    pub(crate) trashed_at: Option<Timestamp>,
    pub(crate) trash_token: Option<String>,
    pub(crate) objects_in_trash: bool,
}

/// The trash columns of the asset `id`.
pub(crate) async fn trash_state(exec: &Exec<'_>, id: AssetId) -> Result<Option<TrashState>, Error> {
    exec.table(ASSETS)?
        .filter(col("id").eq(id))
        .first()
        .await
        .map_err(query_error)
}

/// [`trash_state`], with the asset row locked until the transaction ends on Postgres (the builder
/// leaves the lock out on SQLite, whose transaction holds the write lock already).
pub(crate) async fn trash_state_for_update(
    exec: &Exec<'_>,
    id: AssetId,
) -> Result<Option<TrashState>, Error> {
    exec.table(ASSETS)?
        .filter(col("id").eq(id))
        .lock_for_update()
        .first()
        .await
        .map_err(query_error)
}

/// Marks an asset row as trashed at `at` by `actor`: `trashed_at`, a trash token (`token`, or the
/// kept one while objects may still sit under the trash prefix from a move that did not finish,
/// else a new one), `objects_in_trash` false (no move to the trash has finished for this trashing
/// yet), `version + 1`, `updated_by` and `updated_at`.
pub(crate) async fn trash_row(
    tx: &mut Tx,
    row: &AssetRow,
    actor: Actor,
    at: Timestamp,
    token: Option<&str>,
) -> Result<(), Error> {
    let id = row.id;
    let fresh = match token {
        Some(token) => token.to_owned(),
        None => new_token()?,
    };
    tx.scope(async |tx| -> Result<(), Error> {
        let exec = tx.framework();
        // A token that is still set means objects may be under its prefix (see `settle_on`).
        // A copy in flight must check this row again before removing its source.
        let token = match trash_state_for_update(&exec, id).await? {
            Some(TrashState {
                trash_token: Some(kept),
                ..
            }) => kept,
            _ => fresh,
        };
        let (actor_kind, actor_id) = actor_columns(actor);
        let at = crate::clock::truncate_to_millis(at);
        exec.table(ASSETS)?
            .filter(col("id").eq(id))
            .update(
                values! {
                    trashed_at: at,
                    trash_token: token.as_str(),
                    objects_in_trash: false,
                    updated_by_kind: actor_kind,
                    updated_by_id: actor_id,
                    updated_at: at,
                }
                .set("version", col("version") + 1),
            )
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// A new trash token: 32 lowercase hexadecimal characters from 16 random bytes.
fn new_token() -> Result<String, Error> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| {
        Error::new(
            ErrorKind::Internal,
            format!("no random bytes for a trash token: {error}"),
            ErrorData::None,
        )
    })?;
    Ok(super::hex(&bytes))
}

/// The key of an object under the trash prefix: the live key with `assets/` replaced by
/// `_trash/{token}/`.
pub(crate) fn trash_key(token: &str, live: &str) -> String {
    let rest = live.strip_prefix("assets/").unwrap_or(live);
    format!("_trash/{token}/{rest}")
}

/// The live keys of an asset's objects: its original and every `ready` derivative.
async fn live_keys(exec: &Exec<'_>, row: &AssetRow) -> Result<Vec<String>, Error> {
    let mut keys = vec![original_key(row.id, &row.storage_name)];
    for derivative in derivatives::rows_of(exec, &[row.id]).await? {
        if derivative.state == "ready" {
            keys.push(derivative_key(row.id, &derivative.storage_key));
        }
    }
    Ok(keys)
}

/// Registers, in `tx`, the move of an asset's objects after the outermost commit: to the trash
/// prefix when the asset is in the trash then, back to the live keys otherwise.
async fn move_after_commit(tx: &mut Tx, asset: AssetId) -> Result<(), Error> {
    tx.after_commit(move || async move {
        if let Err(error) = settle(asset).await {
            tracing::warn!(
                target: "oxleaf",
                "oxleaf: the objects of the asset {asset} are left to the sweep: {error}"
            );
        }
        Ok(())
    })
    .await
    .map_err(Error::from)
}

/// Moves the objects of `asset` to where its state says they belong, then records it: under the
/// trash prefix with `objects_in_trash` true for an asset in the trash, at the live keys with
/// `objects_in_trash` false (and the token cleared) otherwise. Stops at the first disk error, which
/// leaves the row as it was for the sweep to try again; every move is idempotent.
pub(crate) async fn settle(asset: AssetId) -> Result<(), Error> {
    let storage = super::generate::storage().await?;
    settle_on(&*storage, asset).await.map(|_| ())
}

/// How long one transaction of a move may spend on the disk while it holds the asset row: below
/// the 5 seconds that a second process waits for SQLite's lock (storage.md 5.5 rule 8).
const MOVE_BUDGET: SignedDuration = SignedDuration::from_secs(2);

/// A bucket may stream the entire original through the app. Bound a stalled copy separately
/// from the time spent holding a database lock.
const COPY_LIMIT: SignedDuration = SignedDuration::from_secs(300);

/// The pause between two transactions of a move that ran out of time, longer than the 100
/// milliseconds that SQLite's busy handler sleeps at most between two tries, so a second process
/// that waits for the lock gets it in between.
const MOVE_PAUSE: SignedDuration = SignedDuration::from_millis(200);

/// A stalled disk ends this sweep's move batch. Ordinary errors leave just one asset for later.
pub(crate) enum MoveOutcome {
    Done,
    Stalled,
}

/// [`settle`] on the given storage. Local renames run together under the asset lock. Bucket
/// copies run outside the transaction, even for the first object. Only the source deletion
/// needs the lock, after checking the version, direction, token and current keys again.
///
/// In the trash, `objects_in_trash` says that a move to the trash finished for this trashing:
/// [`trash_row`] sets it false whenever it marks the row trashed. In the library the flag alone
/// cannot say where the objects are: a move to the trash that stopped at its second object leaves
/// the flag false with the original already under the trash prefix. So a set `trash_token` is what
/// says that objects may be under the trash prefix: an asset in the library whose token is still
/// set has its objects moved back (a move whose source is gone and whose target exists counts as
/// done), and only then is the token cleared.
pub(crate) async fn settle_on(storage: &dyn Storage, asset: AssetId) -> Result<MoveOutcome, Error> {
    let store = AssetStore::current().await;
    let local = matches!(
        laravel::config().filesystems.disks.get(AssetStore::DISK),
        Some(DiskConfig::Local(_))
    );
    let mut moved = Moved::default();
    loop {
        moved.progressed = false;
        moved.out_of_time = false;
        let settled = super::generate::write(storage, async |exec| {
            settle_once(exec, &store, asset, local, &mut moved).await
        })
        .await;
        match settled {
            Err(_) if moved.out_of_time && moved.progressed => {
                laravel::task::sleep(MOVE_PAUSE).await;
            }
            Err(error) if moved.out_of_time => {
                tracing::error!(target: "oxleaf", "oxleaf: {error}");
                return Ok(MoveOutcome::Stalled);
            }
            Err(error) => return Err(error),
            Ok(Step::Done) => return Ok(MoveOutcome::Done),
            Ok(Step::Retry) => {}
            Ok(Step::Discard(key)) => {
                delete_garbage(&[key]).await?;
                return Ok(MoveOutcome::Done);
            }
            Ok(Step::Copy { from, to }) => {
                let copy = store.copy_for_move(&from, &to);
                let Ok(copied) = laravel::task::timeout(COPY_LIMIT, copy).await else {
                    tracing::error!(
                        target: "oxleaf",
                        "oxleaf: the copy for asset {asset} stalled for {} seconds",
                        COPY_LIMIT.as_secs()
                    );
                    return Ok(MoveOutcome::Stalled);
                };
                if copied? {
                    moved.copied = Some((from, to));
                } else {
                    moved.done.insert(from);
                }
            }
        }
    }
}

/// [`settle_on`], with a failure logged instead of returned: the sweep finishes the move.
pub(crate) async fn settle_or_leave(storage: &dyn Storage, asset: AssetId) {
    if let Err(error) = settle_on(storage, asset).await {
        tracing::warn!(
            target: "oxleaf",
            "oxleaf: the objects of the asset {asset} are left to the sweep: {error}"
        );
    }
}

/// What a move did across its transactions.
#[derive(Debug, Default)]
struct Moved {
    /// The state of the asset row the renames in `done` were for: its `version`, whether it is in
    /// the trash, and its trash token. Every delete and restore raises the version.
    of: Option<(i64, bool, String)>,
    /// The source keys moved for that state.
    done: HashSet<String>,
    /// The source and destination of a bucket copy awaiting a locked check.
    copied: Option<(String, String)>,
    /// Whether the current transaction moved an object.
    progressed: bool,
    /// Whether the current transaction ran out of time.
    out_of_time: bool,
}

enum Step {
    Done,
    Copy { from: String, to: String },
    Discard(String),
    Retry,
}

/// A copy can finish after a purge or reversal. An old trash prefix (or a purged asset) can
/// never be used again. A late copy to a live key must be hidden again, even if a more recent
/// move has already marked the asset as settled. Persist the retry before touching the disk.
async fn reconcile_copy(
    exec: &Exec<'_>,
    asset: AssetId,
    state: Option<&TrashState>,
    moved: &Moved,
) -> Result<Option<Step>, Error> {
    let (Some((_, trashed, token)), Some((_, to))) = (&moved.of, &moved.copied) else {
        return Ok(None);
    };
    if state.is_none() || (*trashed && state.and_then(|s| s.trash_token.as_ref()) != Some(token)) {
        exec.table(GARBAGE)?
            .insert_or_ignore(values! {
                id: uuid::Uuid::new_v4(),
                storage_key: to.as_str(),
                created_at: crate::clock::truncate_to_millis(crate::clock::now()),
            })
            .await
            .map_err(query_error)?;
        return Ok(Some(Step::Discard(to.clone())));
    }
    if !trashed && state.is_some_and(|s| s.trashed_at.is_some() && s.objects_in_trash) {
        exec.table(ASSETS)?
            .filter(col("id").eq(asset))
            .update(values! { objects_in_trash: false })
            .await
            .map_err(query_error)?;
        return Ok(Some(Step::Retry));
    }
    Ok(None)
}

/// One transaction of [`settle_on`].
async fn settle_once(
    exec: &Exec<'_>,
    store: &AssetStore,
    asset: AssetId,
    local: bool,
    moved: &mut Moved,
) -> Result<Step, Error> {
    let state = trash_state_for_update(exec, asset).await?;
    if let Some(step) = reconcile_copy(exec, asset, state.as_ref(), moved).await? {
        moved.copied = None;
        return Ok(step);
    }
    let Some(state) = state else {
        return Ok(Step::Done);
    };
    let Some(token) = state.trash_token else {
        return Ok(Step::Done);
    };
    let trashed = state.trashed_at.is_some();
    // Another mover may have checked this key just before our late copy put it back.
    // Only trust the completion flag before starting a move of our own.
    if trashed && state.objects_in_trash && moved.of.is_none() {
        return Ok(Step::Done);
    }
    let Some(row) = rows::by_id(exec, asset).await? else {
        return Ok(Step::Done);
    };
    let of = (row.version, trashed, token.clone());
    if moved.of.as_ref() != Some(&of) {
        moved.of = Some(of);
        moved.done.clear();
        moved.copied = None;
    }
    let keys = live_keys(exec, &row).await?;
    let renames = async {
        for live in &keys {
            let hidden = trash_key(&token, live);
            let (from, to) = if trashed {
                (live.as_str(), hidden.as_str())
            } else {
                (hidden.as_str(), live.as_str())
            };
            if moved.done.contains(from) {
                continue;
            }
            if local {
                store.rename(from, to).await?;
            } else if moved.copied.as_ref().is_some_and(|(key, _)| key == from) {
                store.delete(from).await?;
                moved.copied = None;
            } else {
                return Ok(Some(Step::Copy {
                    from: from.to_owned(),
                    to: to.to_owned(),
                }));
            }
            moved.done.insert(from.to_owned());
            moved.progressed = true;
        }
        Ok::<_, Error>(None)
    };
    match laravel::task::timeout(MOVE_BUDGET, renames).await {
        Ok(renamed) => {
            if let Some(step) = renamed? {
                return Ok(step);
            }
        }
        Err(_) => {
            moved.out_of_time = true;
            return Err(Error::new(
                ErrorKind::Unavailable,
                format!(
                    "The asset disk did not finish the move of the asset {asset} within {} \
                     seconds.",
                    MOVE_BUDGET.as_secs()
                ),
                ErrorData::None,
            ));
        }
    }
    let target = exec.table(ASSETS)?.filter(col("id").eq(asset));
    if trashed {
        target
            .update(values! { objects_in_trash: true })
            .await
            .map_err(query_error)?;
    } else {
        target
            .update(values! { objects_in_trash: false, trash_token: Option::<String>::None })
            .await
            .map_err(query_error)?;
    }
    Ok(Step::Done)
}

/// The assets whose objects may not be where their state says, oldest first, at most `limit`: in
/// the trash with the flag false, or in the library with a token still set (`settle_on`).
pub(crate) async fn out_of_place(exec: &Exec<'_>, limit: u64) -> Result<Vec<AssetId>, Error> {
    exec.table(ASSETS)?
        .filter(
            (col("trashed_at").is_null() & col("trash_token").is_not_null())
                | (col("trashed_at").is_not_null() & col("objects_in_trash").eq(false)),
        )
        .order_by("created_at")
        .order_by("id")
        .limit(limit)
        .pluck("id")
        .await
        .map_err(query_error)
}

/// Moves an asset of a seed or a fixture to the trash below the dispatcher, inside `tx`: the row
/// as `DeleteAsset` leaves it with the given token, its trash item, no search entry, and its
/// objects under the trash prefix at once. No audit entry, no event.
pub(crate) async fn trash_below(
    tx: &mut Tx,
    asset: AssetId,
    token: &str,
    actor: Actor,
    by: &ActorRef,
    at: Timestamp,
) -> Result<(), Error> {
    let row = tx
        .scope(async |tx| rows::by_id(&tx.framework(), asset).await)
        .await?
        .ok_or_else(|| Error::not_found("asset", asset.to_string()))?;
    trash_row(tx, &row, actor, at, Some(token)).await?;
    crate::editorial::trash::put_asset_at(tx, asset, &row.filename, by, at).await?;
    hand_off_search(tx, asset).await?;
    let keys = tx
        .scope(async |tx| live_keys(&tx.framework(), &row).await)
        .await?;
    let store = AssetStore::current().await;
    for live in &keys {
        store.rename(live, &trash_key(token, live)).await?;
    }
    tx.scope(async |tx| -> Result<(), Error> {
        tx.framework()
            .table(ASSETS)?
            .filter(col("id").eq(asset))
            .update(values! { objects_in_trash: true })
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trash_key_replaces_the_live_prefix() {
        assert_eq!(
            trash_key(
                "0123456789abcdef0123456789abcdef",
                "assets/a1/t/card/600x400-x.webp"
            ),
            "_trash/0123456789abcdef0123456789abcdef/a1/t/card/600x400-x.webp"
        );
    }

    #[test]
    fn a_new_token_is_32_lowercase_hex_characters_and_differs() {
        let first = new_token().expect("random bytes");
        let second = new_token().expect("random bytes");
        assert_eq!(first.len(), 32);
        assert!(
            first
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_ne!(first, second);
    }
}
