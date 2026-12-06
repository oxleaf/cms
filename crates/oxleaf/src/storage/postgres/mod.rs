//! The Postgres implementation of the storage contract (cargo feature `postgres`,
//! docs/spec/storage.md 2.1): what differs from SQLite. The statements both databases share live
//! in the files beside this directory.
//!
//! Postgres runs at its default `READ COMMITTED` (5.5 rule 3); structural writes lock their
//! tree's row in `oxleaf_trees` (rule 6) and checked writes are conditional updates (rule 5).

use laravel::db::{AnyConnection, AnyTransaction};

use super::StorageError;
use super::exec::{Exec, database_error};

/// The oldest supported major version, as `server_version_num` counts it.
const MIN_VERSION_NUM: i64 = 140_000;

/// Refuses a Postgres older than 14 (FA-9).
pub(crate) async fn check_version(exec: &mut Exec<'_>) -> Result<(), StorageError> {
    let (num, version) = exec
        .fetch_optional::<(String, String)>(
            "SELECT current_setting('server_version_num') AS num, current_setting('server_version') AS version",
            Vec::new(),
        )
        .await?
        .ok_or_else(|| StorageError::Database {
            message: "Postgres returned no version".to_owned(),
        })?;
    if num.parse::<i64>().unwrap_or(0) < MIN_VERSION_NUM {
        return Err(StorageError::UnsupportedDatabase {
            driver: format!("PostgreSQL {version}"),
        });
    }
    Ok(())
}

/// Opens a transaction at the default isolation level, or a savepoint inside a transaction of the
/// task (5.5 rule 4).
pub(crate) async fn begin(
    connection: &AnyConnection,
) -> Result<AnyTransaction<'static>, StorageError> {
    connection.begin().await.map_err(database_error)
}

/// Opens a transaction of its own on `connection`, the sign-in throttle's `outside_transaction()`
/// handle, in which a wait for a lock ends after 5 seconds with `55P03`, a `Busy` (5.5 rules 9
/// and 11), as the busy timeout ends one on SQLite. `SET LOCAL` lasts only until the transaction
/// ends, so it leaves no session state behind a pooler (5.6 rule 2).
pub(crate) async fn begin_apart(
    connection: &AnyConnection,
) -> Result<AnyTransaction<'static>, StorageError> {
    let mut transaction = connection.begin().await.map_err(database_error)?;
    transaction
        .query("SET LOCAL lock_timeout = '5s'")
        .statement()
        .await
        .map_err(database_error)?;
    Ok(transaction)
}
