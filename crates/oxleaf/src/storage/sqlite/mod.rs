//! The SQLite implementation of the storage contract (cargo feature `sqlite`): what differs from
//! Postgres. The statements both databases share live in the files beside this directory.
//!
//! SQLite has one writer. `Storage::begin` waits for a process-wide write lock. Laravel starts
//! writable SQLite transactions with `BEGIN IMMEDIATE`, so a second process waits for the database
//! lock up to the connection's busy timeout of 5 seconds. Inside a framework transaction the
//! `Tx` is a savepoint and the caller already holds the database lock. The framework enforces
//! foreign keys on every connection.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError, Weak};

use laravel::db::{Connection, Transaction};
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::StorageError;
use super::exec::{Exec, database_error};

/// The oldest supported version (RETURNING, partial indexes).
const MIN_VERSION: (u32, u32) = (3, 35);

/// The write lock of every SQLite database this process opened, by the connection's source.
static WRITE_LOCKS: StdMutex<Option<HashMap<String, Weak<Mutex<()>>>>> = StdMutex::new(None);

/// The process-wide write lock of the database behind a connection: every storage handle on
/// the same database in this process shares it.
pub(crate) fn write_lock(connection: &Connection) -> Arc<Mutex<()>> {
    let key = format!("{:?}", connection.configuration().source);
    let mut locks = WRITE_LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    let locks = locks.get_or_insert_with(HashMap::new);
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = locks.get(&key).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(Mutex::new(()));
    locks.insert(key, Arc::downgrade(&lock));
    lock
}

/// Refuses a SQLite older than 3.35 or without FTS5.
pub(crate) async fn check_version(exec: &mut Exec<'_>) -> Result<(), StorageError> {
    let (version, fts5) = exec
        .fetch_optional::<(String, i64)>(
            "SELECT sqlite_version() AS version, sqlite_compileoption_used('ENABLE_FTS5') AS fts5",
            Vec::new(),
        )
        .await?
        .ok_or_else(|| StorageError::Database {
            message: "SQLite returned no version".to_owned(),
        })?;
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0));
    let number = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    if number < MIN_VERSION || fts5 != 1 {
        return Err(StorageError::UnsupportedDatabase {
            driver: if fts5 == 1 {
                format!("SQLite {version}")
            } else {
                format!("SQLite {version} without FTS5")
            },
        });
    }
    Ok(())
}

/// A nested `Tx` holds the process-wide lock until its savepoint ends.
///
/// A root transaction must release the lock before a listener can dispatch another action.
/// Laravel runs savepoint callbacks in order before the root's callbacks, so the first savepoint
/// releases the lock as soon as the database commits. Rolling back or dropping the transaction
/// drops the callback and its guard.
pub(crate) async fn begin(
    connection: &Connection,
    lock: &Arc<Mutex<()>>,
) -> Result<(Transaction<'static>, Option<OwnedMutexGuard<()>>), StorageError> {
    let guard = Arc::clone(lock).lock_owned().await;
    let mut transaction = connection.begin().await.map_err(database_error)?;
    if transaction.level() > 1 {
        return Ok((transaction, Some(guard)));
    }
    let first = transaction.begin().await.map_err(database_error)?;
    first
        .after_commit(move || async move {
            drop(guard);
            Ok(())
        })
        .await
        .map_err(database_error)?;
    first.commit().await.map_err(database_error)?;
    Ok((transaction, None))
}
