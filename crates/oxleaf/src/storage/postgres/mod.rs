//! The Postgres implementation of the storage contract (cargo feature `postgres`,
//! docs/spec/storage.md 2.1): what differs from SQLite. The statements both databases share live
//! in the files beside this directory.
//!
//! Postgres runs at its default `READ COMMITTED` (5.5 rule 3); structural writes lock their
//! tree's row in `oxleaf_trees` (rule 6) and checked writes are conditional updates (rule 5).

use laravel::db::{AnyConnection, AnyTransaction};

use super::StorageError;
use super::exec::database_error;

/// The oldest supported major version, as `server_version_num` counts it.
const MIN_VERSION_NUM: i64 = 140_000;

/// Refuses a Postgres older than 14 (FA-9).
pub(crate) async fn check_version(connection: &AnyConnection) -> Result<(), StorageError> {
    let rows = connection
        .query(
            "SELECT current_setting('server_version_num') AS num, current_setting('server_version') AS version",
        )
        .select()
        .await
        .map_err(database_error)?;
    let row = rows.first().ok_or_else(|| StorageError::Database {
        message: "Postgres returned no version".to_owned(),
    })?;
    let read = |column: &str| {
        row.try_get::<String>(column)
            .map_err(|error| StorageError::Database {
                message: format!("cannot read the Postgres version: {error:#}"),
            })
    };
    let (num, version) = (read("num")?, read("version")?);
    if num.parse::<i64>().unwrap_or(0) < MIN_VERSION_NUM {
        return Err(StorageError::UnsupportedDatabase {
            driver: format!("postgres {version}"),
        });
    }
    Ok(())
}

/// Opens a transaction at the default isolation level.
pub(crate) async fn begin(
    connection: &AnyConnection,
) -> Result<AnyTransaction<'static>, StorageError> {
    connection.begin().await.map_err(database_error)
}
