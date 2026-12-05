//! Reads of committed state for the other modules, outside any transaction.
//!
//! The dispatcher opens an action's `Tx` before it authorizes (docs/spec/actions.md 3.4), and on
//! SQLite that `Tx` holds the process-wide write lock (5.5 rule 8), so permission evaluation
//! cannot open a `Tx` of its own to read a principal's role assignments. The [`Reader`] runs its
//! statements on the app's default connection opted out of any open transaction, as the storage
//! handle's own reads do: committed state, no write lock. Its statements are not counted by
//! `Storage::statements_executed` (13.2): like the statements of `Tx::framework`, they are not
//! storage's own.

use super::exec::{Connection, Exec, Shared};

/// Statements on committed state, outside any transaction (see the module documentation).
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
            connection: connection.outside_transaction(),
            shared: Shared::new(backend, schema, sites, clock, roles),
        })
    }

    /// Runs statements on committed state.
    pub(crate) fn exec(&self) -> Exec<'_> {
        Exec::connection(&self.connection, &self.shared)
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
