//! The SQLite implementation of the storage contract (cargo feature `sqlite`,
//! docs/spec/storage.md 2.1): what differs from Postgres. The statements both databases share
//! live in the files beside this directory.
//!
//! SQLite has one writer (5.5 rule 8). `Storage::begin` waits for a process-wide write lock of
//! the database and starts the transaction as a write transaction at once; a second process (a
//! CLI command beside the server) waits for the database lock up to the busy timeout of the
//! framework's connections, 5 seconds (FA-7). A `Tx` of its own releases the lock once the
//! database has committed, before any after-commit work runs. Inside a framework transaction of
//! its task the `Tx` is a savepoint (rule 4): it takes the same lock and makes the same first
//! write, so the enclosing transaction holds the database's write lock from then on until it
//! ends, and the `Tx` holds the process-wide lock until it ends itself. Foreign keys
//! are enforced on every connection of the framework (FA-7), so storage sets nothing per
//! connection.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError, Weak};

use laravel::db::{AnyConnection, AnyTransaction};
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::StorageError;
use super::exec::{Exec, database_error};

/// The oldest supported version (RETURNING, partial indexes).
const MIN_VERSION: (u32, u32) = (3, 35);

/// The framework's managed transaction begins with a plain deferred `BEGIN` and cannot begin
/// `IMMEDIATE` (docs/spec/architecture.md section 10), and the other modules must be able to
/// join it (FA-1). A write as the first statement takes the database's write lock at once, which
/// has the same effect (5.5 rule 8). It changes no row. It stands in for `BEGIN IMMEDIATE` and is
/// not counted.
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

/// Takes the write lock, opens the framework transaction (a savepoint inside a transaction of the
/// task) and makes it a write transaction. The no-op first write is part of `BEGIN`, so it
/// bypasses `Exec` and is not counted (storage.md 2.1, 13.2). When it fails, `Busy` included, the
/// transaction is dropped, which rolls it back: a `Tx` that did not take the lock never exists.
///
/// A savepoint returns the lock for the `Tx` to hold until it ends. A transaction of its own
/// returns none: the framework's commit returns only after the transaction's after-commit work
/// has run (`laravel-rust-database-0.2.0/src/db/transaction.rs:394-431`), and that work may open a
/// `Tx` (a listener that dispatches an action), which would wait for the lock for ever. The first
/// write therefore runs in a savepoint whose one after-commit callback releases the lock: the
/// framework runs the work of a transaction's savepoints before its own, in the order they began
/// (`laravel-rust-core-0.2.0/src/db/callbacks.rs:279-301`), so the lock is released once the
/// database has committed and before any other after-commit work. A rollback, or dropping the
/// transaction, discards the callback, which releases the lock too (5.5 rule 8).
pub(crate) async fn begin(
    connection: &AnyConnection,
    lock: &Arc<Mutex<()>>,
) -> Result<(AnyTransaction<'static>, Option<OwnedMutexGuard<()>>), StorageError> {
    let guard = Arc::clone(lock).lock_owned().await;
    let mut transaction = connection.begin().await.map_err(database_error)?;
    if transaction.level() > 1 {
        take_write_lock(&mut transaction).await?;
        return Ok((transaction, Some(guard)));
    }
    let mut first = transaction.begin().await.map_err(database_error)?;
    take_write_lock(&mut first).await?;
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

async fn take_write_lock(transaction: &mut AnyTransaction<'_>) -> Result<(), StorageError> {
    transaction
        .query(TAKE_WRITE_LOCK)
        .statement()
        .await
        .map(drop)
        .map_err(database_error)
}
