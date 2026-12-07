//! `uploads.sweep`: the housekeeping job of the asset disk.
//!
//! Each run removes the uploads that were never finalized (their object, then their row) and the
//! objects waiting in the garbage table (the object, then the row). Each step takes at most 500
//! rows, oldest first. A disk error on one row leaves that row for the next run and does not stop
//! the run. It writes no audit entry, emits no event and is not in the write log.

use std::sync::Arc;

use async_trait::async_trait;
use laravel::db::{FromRow, col};
use laravel::time::Timestamp;
use uuid::Uuid;

use super::AssetStore;
use super::rows::query_error;
use super::upload::{UPLOADS, UploadRow};
use crate::action::Error;
use crate::editorial::{ExecutedJob, ScheduledJob};
use crate::storage::Storage;

/// The table of the objects that wait to be deleted.
const GARBAGE: &str = "oxleaf_asset_garbage";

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

        // Step 1: the uploads whose `expires_at` is not after now. A failed finalize leaves no
        // derivative object yet: no transform exists, so the plan of an upload is empty.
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
            if store.delete(&row.key()).await.is_ok() {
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

        // shortcut: step 3, finishing the moves of trashed assets' objects that did not complete,
        // arrives with the trash for assets; until then no asset's objects are ever moved.
        Ok((gone_uploads.len(), gone_garbage.len()))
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
