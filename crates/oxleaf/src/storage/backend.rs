//! The two backends and the few SQL forms in which they differ.

use laravel::db::Driver;

use super::StorageError;

/// The database a storage handle runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backend {
    /// `postgres`: PostgreSQL.
    Postgres,
    /// `sqlite`: SQLite with FTS5.
    Sqlite,
}

/// The backend of the framework's driver of a connection: Postgres and SQLite.
///
/// # Errors
///
/// `StorageError::UnsupportedDatabase` naming the database (`MySQL`, `MariaDB`) for any other
/// driver.
impl TryFrom<Driver> for Backend {
    type Error = StorageError;

    fn try_from(driver: Driver) -> Result<Backend, StorageError> {
        match driver {
            Driver::Postgres => Ok(Backend::Postgres),
            Driver::Sqlite => Ok(Backend::Sqlite),
            other => Err(StorageError::UnsupportedDatabase {
                driver: other.to_string(),
            }),
        }
    }
}

impl Backend {
    /// The name of the backend: `postgres` or `sqlite`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Backend::Postgres => "postgres",
            Backend::Sqlite => "sqlite",
        }
    }
}

// The SQL forms that differ between the two databases. Placeholders are written `$n` on both,
// and every typed value binds in its database's form (`laravel::db::Value`); everything else a
// statement needs is the same text on both.
impl Backend {
    /// The placeholder of a `json` parameter, which is bound as canonical JSON text: `$n::jsonb` on
    /// Postgres, `$n` on SQLite.
    pub(crate) fn json_param(self, n: usize) -> String {
        match self {
            Backend::Postgres => format!("${n}::jsonb"),
            Backend::Sqlite => format!("${n}"),
        }
    }

    /// The row lock a read inside a `Tx` takes on the rows of one table of its `FROM` clause: ` FOR
    /// UPDATE OF <alias>` on Postgres. SQLite has one writer: the transaction already holds the
    /// database's write lock, so the clause is empty.
    pub(crate) fn for_update_of(self, alias: &str) -> String {
        match self {
            Backend::Postgres => format!(" FOR UPDATE OF {alias}"),
            Backend::Sqlite => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_param_and_the_row_lock_differ_per_backend() {
        assert_eq!(Backend::Postgres.json_param(1), "$1::jsonb");
        assert_eq!(Backend::Sqlite.json_param(1), "$1");
        assert_eq!(Backend::Postgres.for_update_of("t"), " FOR UPDATE OF t");
        assert_eq!(Backend::Sqlite.for_update_of("t"), "");
    }

    #[test]
    fn only_postgres_and_sqlite_are_backends() {
        assert_eq!(
            Backend::try_from(Driver::MariaDb),
            Err(StorageError::UnsupportedDatabase {
                driver: "MariaDB".to_owned()
            })
        );
    }
}
