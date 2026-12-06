//! Reads for the other modules without a `Tx` of their own.
//!
//! The dispatcher opens an action's `Tx` before it authorizes (docs/spec/actions.md 3.4), and on
//! SQLite that `Tx` holds the process-wide write lock (5.5 rule 8), so permission evaluation
//! cannot open a `Tx` of its own to read a principal's role assignments. The [`Reader`] runs its
//! statements on the app's default connection, as the storage handle's own reads do: committed
//! state, or the state of the framework transaction its task runs in, the action's `Tx` inside
//! `Tx::scope` included (5.5 rule 3). Its statements are not counted by
//! `Storage::statements_executed` (13.2): like the statements of `Tx::framework`, they are not
//! storage's own.

use super::StorageError;
use super::exec::{Connection, Exec, Shared};

/// Statements on the default connection without a `Tx` (see the module documentation).
pub(crate) struct Reader {
    connection: Connection,
    shared: Shared,
}

impl Reader {
    /// The reader of an app's default connection, with what a storage handle shares: the
    /// backend, the schema description, the sites, the clock and the roles. It opens no
    /// connection.
    ///
    /// # Errors
    ///
    /// `StorageError::UnsupportedDatabase` for a driver other than Postgres and SQLite, and for a
    /// connection whose `time_precision` is below 3.
    pub(crate) fn open(
        connection: laravel::db::AnyConnection,
        schema: std::sync::Arc<crate::schema::SchemaDescription>,
        sites: std::sync::Arc<crate::site::SiteRegistry>,
        clock: std::sync::Arc<dyn crate::clock::Clock>,
        roles: std::sync::Arc<crate::auth::Roles>,
    ) -> Result<Reader, super::StorageError> {
        let backend = super::backend_of(&connection)?;
        Ok(Reader {
            connection,
            shared: Shared::new(backend, schema, sites, clock, roles),
        })
    }

    /// Runs statements on the default connection.
    pub(crate) fn exec(&self) -> Exec<'_> {
        Exec::connection(&self.connection, &self.shared)
    }

    /// The default connection, for the sign-in throttle, which counts on its
    /// `outside_transaction()` handle (5.5 rule 11).
    pub(crate) fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Runs `work` on `connection`, the sign-in throttle's `outside_transaction()` handle, where
    /// what it writes commits at once (5.5 rule 11). A wait for a lock that another transaction
    /// holds, the caller's own included, ends after 5 seconds with `Busy` on both databases. On
    /// SQLite `work` first takes its turn with storage's transactions (rule 8), and the busy
    /// timeout of the framework's connections ends a wait for the database's lock. On Postgres it
    /// runs in a transaction of its own with a lock timeout: a caller's transaction that cleared
    /// the same key holds its row until it ends, while the caller waits for `work`, and the
    /// framework sets no timeout that would end that wait.
    pub(crate) async fn commit_apart<T, E: From<StorageError>>(
        &self,
        connection: &Connection,
        work: impl AsyncFnOnce(&mut Exec<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        #[cfg(feature = "postgres")]
        if self.shared.backend == super::Backend::Postgres {
            let mut transaction = super::postgres::begin_apart(connection).await?;
            let output = work(&mut Exec::uncounted_transaction(
                &mut transaction,
                &self.shared,
            ))
            .await?;
            transaction
                .commit()
                .await
                .map_err(super::exec::database_error)?;
            return Ok(output);
        }
        let _write_lock = self.write_lock().await;
        work(&mut Exec::uncounted_connection(connection, &self.shared)).await
    }

    /// On SQLite, waits for the process-wide write lock of the database (5.5 rule 8), so that a
    /// write beside storage's transactions takes its turn with them instead of waiting on the
    /// database's own lock; `None` on Postgres.
    async fn write_lock(&self) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        match self.shared.backend {
            #[cfg(feature = "sqlite")]
            super::Backend::Sqlite => Some(
                super::sqlite::write_lock(&self.connection)
                    .lock_owned()
                    .await,
            ),
            _ => None,
        }
    }

    /// The schema description, the sites, the roles and the backend.
    pub(crate) fn shared(&self) -> &Shared {
        &self.shared
    }
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader").finish_non_exhaustive()
    }
}
