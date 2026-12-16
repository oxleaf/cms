//! The Postgres implementation of the storage contract (cargo feature `postgres`): what differs
//! from SQLite. The statements both databases share live in the files beside this directory.
//!
//! Postgres runs at its default `READ COMMITTED`; structural writes lock their tree's row in
//! `oxleaf_trees` and checked writes are conditional updates.

use laravel::db::{Connection, Transaction};

use super::StorageError;
use super::exec::{Exec, database_error};

/// The oldest supported major version, as `server_version_num` counts it.
const MIN_VERSION_NUM: i64 = 160_000;

/// True when `server_version_num` names a supported major version.
fn supported(version_num: &str) -> bool {
    version_num.parse::<i64>().unwrap_or(0) >= MIN_VERSION_NUM
}

/// Refuses a Postgres older than 16.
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
    if !supported(&num) {
        return Err(StorageError::UnsupportedDatabase {
            driver: format!("PostgreSQL {version}"),
        });
    }
    Ok(())
}

/// Opens a transaction at the default isolation level, or a savepoint inside a transaction of the
/// task.
pub(crate) async fn begin(connection: &Connection) -> Result<Transaction<'static>, StorageError> {
    connection.begin().await.map_err(database_error)
}

/// Opens a transaction of its own on `connection`, the sign-in throttle's `outside_transaction()`
/// handle, in which a wait for a lock ends after 5 seconds with `55P03`, a `Busy`, as the busy
/// timeout ends one on SQLite. `SET LOCAL` lasts only until the transaction ends, so it leaves no
/// session state behind a pooler.
pub(crate) async fn begin_apart(
    connection: &Connection,
) -> Result<Transaction<'static>, StorageError> {
    let mut transaction = connection.begin().await.map_err(database_error)?;
    transaction
        .query("SET LOCAL lock_timeout = '5s'")
        .statement()
        .await
        .map_err(database_error)?;
    Ok(transaction)
}

#[cfg(test)]
mod tests {
    use super::supported;

    #[test]
    fn postgres_16_and_newer_are_supported() {
        assert!(supported("160000"));
        assert!(supported("160016"));
        assert!(supported("190001"));
    }

    #[test]
    fn postgres_15_and_older_are_refused() {
        assert!(!supported("150020"));
        assert!(!supported("140025"));
        assert!(!supported(""));
    }
}
