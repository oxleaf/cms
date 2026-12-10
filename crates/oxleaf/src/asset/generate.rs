//! Derivatives outside the upload request: the framework job `GenerateTransforms`, re-planning an
//! image's derivatives after its focal point or the registered transforms changed, and what the
//! command `oxleaf:assets:transforms` does.
//!
//! The job is declared with `#[job]`, which registers it with the framework when the crate is
//! linked: nothing registers it at boot, and every app that links `oxleaf` can run it. It is
//! dispatched from after-commit work of the transaction that left `pending` rows, so a worker never
//! sees rows that are not committed; a push that fails there is logged and changes nothing, since
//! the data is committed and the rows stay `pending` for the command or the on-demand endpoint.

use std::collections::HashSet;
use std::sync::Arc;

use laravel::db::{col, values};
use laravel::queue::{Queueable, job};
use laravel::time::Timestamp;

use super::config::AssetSettings;
use super::derivatives::{self, DERIVATIVES, DerivativeRow, RowState, derivative_key};
use super::engine::TransformEngine;
use super::plan::{self, Planned};
use super::rows::{self, AssetRow, query_error};
use super::store::Fetched;
use super::sweep::GARBAGE;
use super::transform::Transform;
use super::{AssetStore, original_key};
use crate::action::{Error, ErrorData, ErrorKind};
use crate::id::AssetId;
use crate::storage::{Exec, Storage, Tx};

/// Generates the `pending` derivatives of one image, from one decode of its original, ascending by
/// width, and marks each `ready` as it is written. An encoder error marks its derivative `failed`
/// and the job goes on; a disk error fails the job, so the queue tries it again (three attempts in
/// all), and the derivatives not written stay `pending`. An asset that does not exist, is in the
/// trash or is not transformable ends the job without work.
///
/// The asset library dispatches it after the commit of every change that leaves `pending` rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Queueable)]
pub struct GenerateTransforms {
    /// The asset whose derivatives are generated.
    pub asset: AssetId,
}

#[job(name = "oxleaf.transforms.generate", tries = 3)]
impl GenerateTransforms {
    async fn handle(self) -> laravel::Result<()> {
        generate_pending(self.asset)
            .await
            .map(|_| ())
            .map_err(|error| {
                laravel::Error::msg(format!(
                    "oxleaf: the derivatives of the asset {} were not generated: {error}",
                    self.asset
                ))
            })
    }
}

/// What a generation of pending derivatives did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Generated {
    /// Derivatives written and marked `ready`.
    pub(crate) ready: usize,
    /// Derivatives whose encoder failed, marked `failed`.
    pub(crate) failed: usize,
}

/// Generates the `pending` derivatives of `asset` that its current plan holds, as the job does.
/// A `pending` row that is not in the plan (an ad-hoc size) is left to the on-demand endpoint.
///
/// # Errors
///
/// `Unavailable` when the disk fails (the rows written before stay `ready`, the others `pending`)
/// or the original is missing; `Internal` when the original no longer decodes; the storage errors
/// of the reads and writes.
pub(crate) async fn generate_pending(asset: AssetId) -> Result<Generated, Error> {
    let storage = storage().await?;
    let settings = settings().await?;
    let found = read(&*storage, async |exec| -> Result<_, Error> {
        let Some(row) = rows::by_id(exec, asset).await? else {
            return Ok(None);
        };
        let stored = derivatives::rows_of(exec, &[asset]).await?;
        Ok(Some((row, stored)))
    })
    .await?;
    let Some((row, stored)) = found else {
        return Ok(Generated::default());
    };
    if row.trashed_at.is_some() {
        return Ok(Generated::default());
    }
    let Some(facts) = derivatives::image_facts(&row) else {
        return Ok(Generated::default());
    };
    let pending: HashSet<&str> = stored
        .iter()
        .filter(|derivative| derivative.state == "pending")
        .map(|derivative| derivative.spec_hash.as_str())
        .collect();
    let mut planned: Vec<Planned> = plan::plan(&settings.transforms, &facts)
        .into_iter()
        .filter(|planned| pending.contains(planned.spec_hash.as_str()))
        .collect();
    if planned.is_empty() {
        return Ok(Generated::default());
    }
    planned.sort_by_key(|planned| planned.width);

    let store = AssetStore::current().await;
    let key = original_key(asset, &row.storage_name);
    let original = match store.fetch(&key, settings.max_upload_bytes).await? {
        Fetched::Found(bytes) => bytes,
        Fetched::Missing => {
            return Err(Error::new(
                ErrorKind::Unavailable,
                format!("The original {key} is missing."),
                ErrorData::None,
            ));
        }
        Fetched::TooLarge => {
            return Err(Error::new(
                ErrorKind::Internal,
                format!(
                    "The original {key} is larger than {} bytes.",
                    settings.max_upload_bytes
                ),
                ErrorData::None,
            ));
        }
    };
    let rendered = TransformEngine::generate(
        original,
        row.file_type.clone(),
        settings.max_image_pixels,
        planned,
    )
    .await?;
    let (states, disk_error) = derivatives::store_rendered(&store, asset, rendered).await;
    let done: Vec<(Planned, RowState)> = states
        .into_iter()
        .filter(|(_, state)| *state != RowState::Pending)
        .collect();
    let mut generated = Generated::default();
    for (_, state) in &done {
        match state {
            RowState::Ready(_) => generated.ready += 1,
            RowState::Failed(_) => generated.failed += 1,
            RowState::Pending => {}
        }
    }
    if !done.is_empty() {
        let now = crate::clock::now();
        write(&*storage, async |exec| -> Result<(), Error> {
            // The asset row stays locked until the rows are ready, so no delete commits between
            // this look at the trash and the rows: a delete that commits first is seen here, and
            // one that comes later finds the rows ready and moves their objects itself. An asset
            // trashed while the job ran: its new objects join the others under the trash prefix
            // before the rows say they are ready.
            if let Some(super::trash::TrashState {
                trashed_at: Some(_),
                trash_token: Some(token),
                ..
            }) = super::trash::trash_state_for_update(exec, asset).await?
            {
                for (planned, state) in &done {
                    if matches!(state, RowState::Ready(_)) {
                        let live = derivative_key(asset, &planned.storage_key);
                        store
                            .rename(&live, &super::trash::trash_key(&token, &live))
                            .await?;
                    }
                }
            }
            for (planned, state) in &done {
                derivatives::set_state(exec, asset, &planned.spec_hash, state, now).await?;
            }
            Ok(())
        })
        .await?;
    }
    match disk_error {
        Some(error) => Err(error),
        None => Ok(generated),
    }
}

/// Registers, in `tx`, the dispatch of one `GenerateTransforms` for `asset` after the outermost
/// commit. A push that fails is logged and returns `Ok`: the data is committed, and the rows stay
/// `pending`.
///
/// # Errors
///
/// `Internal` when the transaction has already ended.
pub(crate) async fn dispatch_after_commit(tx: &mut Tx, asset: AssetId) -> Result<(), Error> {
    tx.after_commit(move || async move {
        if let Err(error) = (GenerateTransforms { asset }).dispatch().await {
            tracing::warn!(
                target: "oxleaf",
                "oxleaf: the derivatives of the asset {asset} stay pending: {error:#}"
            );
        }
        Ok(())
    })
    .await
    .map_err(Error::from)
}

/// Which stored rows a re-planning deletes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Prune {
    /// The rows of named transforms (the thumbnail included) that the plan no longer holds.
    pub(crate) unplanned: bool,
    /// Every ad-hoc row: the focal point changed, so their crops are stale.
    pub(crate) adhoc: bool,
}

/// What a re-planning changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Replanned {
    /// The `pending` rows it inserted.
    pub(crate) inserted: usize,
    /// The full keys of the rows it deleted, now in the garbage table.
    pub(crate) removed: Vec<String>,
    /// Whether the image has a `pending` row afterwards.
    pub(crate) pending: bool,
}

/// Re-plans the derivatives of an image inside `tx`: a `pending` row for every planned derivative
/// without a row, and, as `prune` says, the stored rows that go, with their keys added to the
/// garbage table. A key that is planned again leaves the garbage table, so the sweep never deletes
/// an object that a row needs. Nothing for an asset that is not transformable.
///
/// # Errors
///
/// The storage errors of the reads and writes.
pub(crate) async fn replan(
    tx: &mut Tx,
    row: &AssetRow,
    transforms: &[Transform],
    prune: Prune,
    at: Timestamp,
) -> Result<Replanned, Error> {
    let Some(facts) = derivatives::image_facts(row) else {
        return Ok(Replanned::default());
    };
    let planned = plan::plan(transforms, &facts);
    let id = row.id;
    tx.scope(async |tx| -> Result<Replanned, Error> {
        let exec = tx.framework();
        let stored = derivatives::rows_of(&exec, &[id]).await?;
        let known: HashSet<&str> = stored.iter().map(|row| row.spec_hash.as_str()).collect();
        let wanted: HashSet<&str> = planned.iter().map(|row| row.spec_hash.as_str()).collect();

        let new: Vec<(Planned, RowState)> = planned
            .iter()
            .filter(|planned| !known.contains(planned.spec_hash.as_str()))
            .map(|planned| (planned.clone(), RowState::Pending))
            .collect();
        derivatives::insert_rows(&exec, id, &new, at).await?;
        let planned_again: Vec<String> = new
            .iter()
            .map(|(planned, _)| derivative_key(id, &planned.storage_key))
            .collect();
        if !planned_again.is_empty() {
            exec.table(GARBAGE)
                .map_err(Error::from)?
                .filter(col("storage_key").is_in(planned_again))
                .delete()
                .await
                .map_err(query_error)?;
        }

        let gone: Vec<&DerivativeRow> = stored
            .iter()
            .filter(|row| match row.transform {
                Some(_) => prune.unplanned && !wanted.contains(row.spec_hash.as_str()),
                None => prune.adhoc,
            })
            .collect();
        let removed = remove(&exec, id, &gone, at).await?;
        let pending = !new.is_empty()
            || stored.iter().any(|row| {
                row.state == "pending" && !gone.iter().any(|gone| gone.spec_hash == row.spec_hash)
            });
        Ok(Replanned {
            inserted: new.len(),
            removed,
            pending,
        })
    })
    .await
}

/// Deletes the given rows of `asset` and adds their objects' keys to the garbage table; returns the
/// keys.
async fn remove(
    exec: &Exec<'_>,
    asset: AssetId,
    gone: &[&DerivativeRow],
    at: Timestamp,
) -> Result<Vec<String>, Error> {
    if gone.is_empty() {
        return Ok(Vec::new());
    }
    let hashes: Vec<String> = gone.iter().map(|row| row.spec_hash.clone()).collect();
    exec.table(DERIVATIVES)
        .map_err(Error::from)?
        .filter(col("asset_id").eq(asset) & col("spec_hash").is_in(hashes))
        .delete()
        .await
        .map_err(query_error)?;
    let at = crate::clock::truncate_to_millis(at);
    let mut keys = Vec::with_capacity(gone.len());
    for row in gone {
        let key = derivative_key(asset, &row.storage_key);
        exec.table(GARBAGE)
            .map_err(Error::from)?
            .insert_or_ignore(values! {
                id: uuid::Uuid::new_v4(),
                storage_key: key.as_str(),
                created_at: at,
            })
            .await
            .map_err(query_error)?;
        keys.push(key);
    }
    Ok(keys)
}

/// What `oxleaf:assets:transforms` is asked to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TransformsRun {
    /// Generate the `pending` derivatives in this process instead of queueing them.
    pub(crate) sync: bool,
    /// Also delete the rows the plan no longer holds, and their objects.
    pub(crate) prune: bool,
    /// First set every `failed` row back to `pending`.
    pub(crate) retry_failed: bool,
    /// Only this asset; else every transformable asset of the library.
    pub(crate) asset: Option<AssetId>,
}

/// The counters `oxleaf:assets:transforms` prints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TransformsReport {
    /// `pending` rows inserted by the re-planning.
    pub(crate) planned: usize,
    /// Derivatives generated by `--sync`.
    pub(crate) generated: usize,
    /// Derivatives whose encoder failed in `--sync`.
    pub(crate) failed: usize,
    /// Rows deleted by `--prune`.
    pub(crate) pruned: usize,
}

/// Re-plans every transformable asset of the library (or the one named), each in a transaction of
/// its own, and then generates its `pending` derivatives in this process (`sync`) or dispatches one
/// `GenerateTransforms` for it after the commit. With `prune` the rows the plan no longer holds go
/// and their objects are deleted before it returns; with `retry_failed` every `failed` row is set
/// back to `pending` first. It writes no audit entry.
///
/// # Errors
///
/// `NotFound` for a named asset that does not exist or is in the trash; the storage and disk errors
/// of the work.
pub(crate) async fn run_transforms(run: TransformsRun) -> Result<TransformsReport, Error> {
    let storage = storage().await?;
    let settings = settings().await?;
    let assets: Vec<AssetRow> = read(&*storage, async |exec| -> Result<_, Error> {
        match run.asset {
            Some(id) => rows::by_id(exec, id)
                .await?
                .filter(|row| row.trashed_at.is_none())
                .map(|row| vec![row])
                .ok_or_else(|| Error::not_found("asset", id.to_string())),
            None => rows::library(exec, None, None).await,
        }
    })
    .await?;
    let store = AssetStore::current().await;
    let mut report = TransformsReport::default();
    for row in assets.iter().filter(|row| row.transformable) {
        let now = crate::clock::now();
        let mut tx = storage.begin().await?;
        if run.retry_failed {
            let id = row.id;
            tx.scope(async |tx| -> Result<(), Error> {
                tx.framework()
                    .table(DERIVATIVES)
                    .map_err(Error::from)?
                    .filter(col("asset_id").eq(id) & col("state").eq("failed"))
                    .update(values! {
                        size: Option::<i64>::None,
                        state: "pending",
                        error: Option::<String>::None,
                        updated_at: crate::clock::truncate_to_millis(now),
                    })
                    .await
                    .map_err(query_error)?;
                Ok(())
            })
            .await?;
        }
        let prune = Prune {
            unplanned: run.prune,
            adhoc: false,
        };
        let replanned = replan(&mut tx, row, &settings.transforms, prune, now).await?;
        if replanned.pending && !run.sync {
            dispatch_after_commit(&mut tx, row.id).await?;
        }
        tx.commit().await?;
        report.planned += replanned.inserted;
        report.pruned += replanned.removed.len();
        if run.prune {
            delete_objects(&*storage, &store, &replanned.removed).await?;
        }
        if run.sync && replanned.pending {
            let generated = generate_pending(row.id).await?;
            report.generated += generated.ready;
            report.failed += generated.failed;
        }
    }
    Ok(report)
}

/// Deletes the objects at `keys` and then their garbage rows. An object the disk does not delete is
/// logged and keeps its garbage row, so the sweep deletes it later.
async fn delete_objects(
    storage: &dyn Storage,
    store: &AssetStore,
    keys: &[String],
) -> Result<(), Error> {
    let mut deleted = Vec::with_capacity(keys.len());
    for key in keys {
        match store.delete(key).await {
            Ok(()) => deleted.push(key.clone()),
            Err(error) => tracing::warn!(
                target: "oxleaf",
                "oxleaf: the pruned derivative {key} is left to the sweep: {error}"
            ),
        }
    }
    if deleted.is_empty() {
        return Ok(());
    }
    let keys = deleted;
    write(storage, async |exec| -> Result<(), Error> {
        exec.table(GARBAGE)
            .map_err(Error::from)?
            .filter(col("storage_key").is_in(keys))
            .delete()
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The app's storage.
pub(crate) async fn storage() -> Result<Arc<dyn Storage>, Error> {
    Ok(laravel::resolve::<dyn Storage>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?
        .into())
}

/// The app's asset settings.
pub(crate) async fn settings() -> Result<Arc<AssetSettings>, Error> {
    Ok(laravel::resolve::<AssetSettings>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?
        .into())
}

/// Runs a read in a transaction of its own.
async fn read<T>(
    storage: &dyn Storage,
    f: impl AsyncFnOnce(&Exec<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut tx = storage.begin().await?;
    let found = tx.scope(async |tx| f(&tx.framework()).await).await;
    tx.rollback().await?;
    found
}

/// Runs writes in a transaction of their own, committed when they succeed.
pub(crate) async fn write<T>(
    storage: &dyn Storage,
    f: impl AsyncFnOnce(&Exec<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut tx = storage.begin().await?;
    let done = tx.scope(async |tx| f(&tx.framework()).await).await;
    match done {
        Ok(value) => {
            tx.commit().await?;
            Ok(value)
        }
        Err(error) => {
            let _ = tx.rollback().await;
            Err(error)
        }
    }
}
