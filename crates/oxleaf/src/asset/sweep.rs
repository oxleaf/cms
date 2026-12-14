//! `uploads.sweep`: the housekeeping job of the asset disk.
//!
//! Each run removes the uploads that were never finalized (their object and the derivatives a
//! failed finalize may have left, then their row) and the objects waiting in the garbage table
//! (the object, then the row), and finishes the moves of trashed or restored assets' objects that a
//! disk error interrupted (the objects, then the flag). Each step takes at most 500
//! rows, oldest first. A disk error leaves one row for the next run. A stalled move ends the
//! batch. The job writes no audit entry, emits no event and is not in the write log.

use std::sync::Arc;

use async_trait::async_trait;
use laravel::db::{FromRow, col};
use laravel::time::Timestamp;
use uuid::Uuid;

use super::AssetStore;
use super::config::{AssetSettings, FileClass};
use super::derivatives::derivative_key;
use super::rows::query_error;
use super::store::Fetched;
use super::trash::MoveOutcome;
use super::upload::{UPLOADS, UploadRow};
use super::validate::{image_facts, validate_file};
use crate::action::Error;
use crate::editorial::{ExecutedJob, ScheduledJob};
use crate::storage::Storage;

/// The table of the objects that wait to be deleted.
pub(crate) const GARBAGE: &str = "oxleaf_asset_garbage";

/// The most rows one step of a run handles.
const BATCH: u64 = 500;

/// A row of `oxleaf_asset_garbage`.
#[derive(Clone, Debug, FromRow)]
struct GarbageRow {
    id: Uuid,
    storage_key: String,
}

/// The job `uploads.sweep`, over the app's storage.
pub(crate) struct UploadsSweep {
    storage: Arc<dyn Storage>,
}

impl UploadsSweep {
    pub(crate) fn new(storage: Arc<dyn Storage>) -> UploadsSweep {
        UploadsSweep { storage }
    }

    /// One run at `now`: returns how many uploads and garbage objects went.
    ///
    /// # Errors
    ///
    /// The storage errors of the reads and the deletes; a disk error skips its row instead.
    pub(crate) async fn sweep(&self, now: Timestamp) -> Result<(usize, usize), Error> {
        let now = crate::clock::truncate_to_millis(now);
        let store = AssetStore::current().await;

        // Step 1: the uploads whose `expires_at` is not after now, with the derivatives a failed
        // finalize may have left next to the original.
        let expired: Vec<UploadRow> = self
            .read(async |exec| {
                exec.table(UPLOADS)
                    .map_err(Error::from)?
                    .filter(col("expires_at").le(now))
                    .order_by("created_at")
                    .order_by("id")
                    .limit(BATCH)
                    .get()
                    .await
                    .map_err(query_error)
            })
            .await?;
        let mut gone_uploads = Vec::new();
        for row in &expired {
            if self.delete_upload(&store, row).await.is_ok() {
                gone_uploads.push(row.id.as_uuid());
            }
        }
        self.delete_rows(UPLOADS, &gone_uploads).await?;

        // Step 2: the garbage.
        let garbage: Vec<GarbageRow> = self
            .read(async |exec| {
                exec.table(GARBAGE)
                    .map_err(Error::from)?
                    .order_by("created_at")
                    .order_by("id")
                    .limit(BATCH)
                    .get()
                    .await
                    .map_err(query_error)
            })
            .await?;
        let mut gone_garbage = Vec::new();
        for row in &garbage {
            if store.delete(&row.storage_key).await.is_ok() {
                gone_garbage.push(row.id);
            }
        }
        self.delete_rows(GARBAGE, &gone_garbage).await?;

        // Step 3: the assets whose objects are not where their trash state says.
        let unsettled = self
            .read(async |exec| super::trash::out_of_place(exec, BATCH).await)
            .await?;
        for asset in unsettled {
            match super::trash::settle_on(&*self.storage, asset).await {
                Ok(MoveOutcome::Done) => {}
                Ok(MoveOutcome::Stalled) => break,
                Err(error) => tracing::warn!(
                    target: "oxleaf",
                    "oxleaf: the objects of the asset {asset} stay for the next sweep: {error}"
                ),
            }
        }
        Ok((gone_uploads.len(), gone_garbage.len()))
    }

    /// Deletes an upload's object and every derivative object its finalize would have written: the
    /// keys of the plan of the current transforms, which only a file that passes validation has.
    async fn delete_upload(&self, store: &AssetStore, row: &UploadRow) -> Result<(), Error> {
        let settings = laravel::resolve::<AssetSettings>()
            .await
            .map_err(|error| Error::from(crate::storage::database_error(error)))?;
        let key = row.key();
        let file_type = settings.type_by_handle(&row.file_type);
        if let Some(file_type) = file_type.filter(|file_type| file_type.class == FileClass::Raster)
            && let Fetched::Found(bytes) = store.fetch(&key, settings.max_upload_bytes).await?
            && let Ok(facts) = validate_file(&settings, file_type, bytes, row.announced()).await
            && let Some(image) = image_facts(&facts)
        {
            for planned in super::plan::plan(&settings.transforms, &image) {
                store
                    .delete(&derivative_key(row.asset_id(), &planned.storage_key))
                    .await?;
            }
        }
        store.delete(&key).await
    }

    /// Runs a read in a transaction of its own.
    async fn read<T>(
        &self,
        f: impl AsyncFnOnce(&crate::storage::Exec<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut tx = self.storage.begin().await?;
        let found = tx.scope(async |tx| f(&tx.framework()).await).await;
        tx.rollback().await?;
        found
    }

    /// Deletes the rows of `table` with these identifiers, in one transaction.
    async fn delete_rows(&self, table: &str, ids: &[Uuid]) -> Result<(), Error> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut tx = self.storage.begin().await?;
        tx.scope(async |tx| -> Result<(), Error> {
            tx.framework()
                .table(table)
                .map_err(Error::from)?
                .filter(col("id").is_in(ids.to_vec()))
                .delete()
                .await
                .map_err(query_error)?;
            Ok(())
        })
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[async_trait]
impl ScheduledJob for UploadsSweep {
    fn name(&self) -> &'static str {
        "uploads.sweep"
    }

    async fn run(&self, now: Timestamp) -> Vec<ExecutedJob> {
        // A housekeeping job reports no executed job; a failure is logged, and the next run tries
        // again.
        if let Err(error) = self.sweep(now).await {
            laravel::report(laravel::Error::msg(format!(
                "oxleaf: the scheduled job uploads.sweep failed: {error}"
            )));
        }
        Vec::new()
    }
}
