//! The SQLite implementation of the storage contract (cargo feature `sqlite`,
//! docs/spec/storage.md 2.1): what differs from Postgres. The statements both databases share
//! live in the files beside this directory.
//!
//! SQLite has one writer (5.5 rule 8). `Storage::begin` waits for a process-wide write lock of
//! the database and starts the transaction as a write transaction at once; a second process (a
//! CLI command beside the server) waits for the database lock up to the busy timeout of the
//! framework's connections, 5 seconds (FA-7). Foreign keys are enforced on every connection of
//! the framework (FA-7), so storage sets nothing per connection.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError, Weak};

use laravel::db::{AnyConnection, AnyTransaction};
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::StorageError;
use super::exec::database_error;

/// The oldest supported version (RETURNING, partial indexes).
const MIN_VERSION: (u32, u32) = (3, 35);

/// The framework's managed transaction begins with a plain deferred `BEGIN`, and the other
/// modules must be able to join it (FA-1), so storage cannot send `BEGIN IMMEDIATE`. A write as
/// the first statement takes the database's write lock at once, which has the same effect
/// (FA-7). It changes no row. It stands in for `BEGIN IMMEDIATE` and is not counted.
const TAKE_WRITE_LOCK: &str = "UPDATE oxleaf_trees SET tree_version = tree_version WHERE 0";

/// The write lock of every SQLite database this process opened, by the connection's source.
static WRITE_LOCKS: StdMutex<Option<HashMap<String, Weak<Mutex<()>>>>> = StdMutex::new(None);

/// The process-wide write lock of the database behind a connection: every storage handle on
/// the same database in this process shares it.
pub(crate) fn write_lock(connection: &AnyConnection) -> Arc<Mutex<()>> {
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

/// Refuses a SQLite older than 3.35 or without FTS5 (FA-4).
pub(crate) async fn check_version(connection: &AnyConnection) -> Result<(), StorageError> {
    let rows = connection
        .query(
            "SELECT sqlite_version() AS version, sqlite_compileoption_used('ENABLE_FTS5') AS fts5",
        )
        .select()
        .await
        .map_err(database_error)?;
    let row = rows.first().ok_or_else(|| StorageError::Database {
        message: "SQLite returned no version".to_owned(),
    })?;
    let unreadable = |error: laravel::Error| StorageError::Database {
        message: format!("cannot read the SQLite version: {error:#}"),
    };
    let version = row.try_get::<String>("version").map_err(unreadable)?;
    let fts5 = row.try_get::<i64>("fts5").map_err(unreadable)?;
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0));
    let number = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    if number < MIN_VERSION || fts5 != 1 {
        return Err(StorageError::UnsupportedDatabase {
            driver: if fts5 == 1 {
                format!("sqlite {version}")
            } else {
                format!("sqlite {version} without FTS5")
            },
        });
    }
    Ok(())
}

/// Takes the write lock, opens the framework transaction and makes it a write transaction.
pub(crate) async fn begin(
    connection: &AnyConnection,
    lock: &Arc<Mutex<()>>,
) -> Result<(AnyTransaction<'static>, OwnedMutexGuard<()>), StorageError> {
    let guard = Arc::clone(lock).lock_owned().await;
    let mut transaction = connection.begin().await.map_err(database_error)?;
    transaction
        .query(TAKE_WRITE_LOCK)
        .statement()
        .await
        .map_err(database_error)?;
    Ok((transaction, guard))
}
