//! The rows of `oxleaf_content_migrations`, one per applied migration: written with the framework's
//! query builder inside the scope of the migration's `Tx`, read on the write connection.
//!
//! This is the only code that names the table besides its migration.

use laravel::db::{col, values};
use laravel::time::Timestamp;

use crate::clock::truncate_to_millis;
use crate::storage::{Exec, StorageError, Tx, database_error};

/// The table of the applied migrations.
const TABLE: &str = "oxleaf_content_migrations";

/// The IDs of the applied migrations in ascending order (byte order), registered or not.
pub(crate) async fn applied_ids(exec: &Exec<'_>) -> Result<Vec<String>, StorageError> {
    let mut ids: Vec<String> = exec
        .table(TABLE)?
        .order_by(col("id").asc())
        .pluck("id")
        .await
        .map_err(database_error)?;
    // The database orders text by code point too; sorting here keeps that independent of it.
    ids.sort();
    Ok(ids)
}

/// The record of one applied migration.
pub(crate) struct AppliedRow<'a> {
    pub(crate) id: &'a str,
    pub(crate) applied_at: Timestamp,
    pub(crate) documents_changed: u64,
    pub(crate) revisions_changed: u64,
}

/// Inserts the record of an applied migration inside `tx`. The primary key refuses a second row
/// for the same ID, which fails the write. The time is kept to whole milliseconds, as every stored
/// time is.
pub(crate) async fn insert(tx: &mut Tx, row: &AppliedRow<'_>) -> Result<(), StorageError> {
    let count = |value: u64| {
        i64::try_from(value).map_err(|_| StorageError::Database {
            message: format!("the count {value} of a content migration does not fit a bigint"),
        })
    };
    let values = values! {
        id: row.id,
        applied_at: truncate_to_millis(row.applied_at),
        documents_changed: count(row.documents_changed)?,
        revisions_changed: count(row.revisions_changed)?,
    };
    tx.scope(async |tx| -> Result<(), StorageError> {
        tx.framework()
            .table(TABLE)?
            .insert(values)
            .await
            .map_err(database_error)?;
        Ok(())
    })
    .await
}
