//! The two backends (docs/spec/storage.md 2.1) and the few SQL forms in which they differ.

use super::StorageError;

/// The database a storage handle runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backend {
    Postgres,
    Sqlite,
}

impl Backend {
    /// Maps the app's default database driver name to a backend: `postgres`, `pgsql` and
    /// `postgresql` are Postgres, `sqlite` is SQLite.
    ///
    /// # Errors
    ///
    /// `StorageError::UnsupportedDatabase` for any other name.
    pub fn from_driver(driver: &str) -> Result<Backend, StorageError> {
        match driver {
            "postgres" | "pgsql" | "postgresql" => Ok(Backend::Postgres),
            "sqlite" => Ok(Backend::Sqlite),
            _ => Err(StorageError::UnsupportedDatabase {
                driver: driver.to_owned(),
            }),
        }
    }

    /// The name of the backend: `postgres` or `sqlite`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Backend::Postgres => "postgres",
            Backend::Sqlite => "sqlite",
        }
    }
}

// The SQL forms of the logical types of 2.2 that differ between the two databases. Placeholders
// are written `$n` on both. Everything else a statement needs is the same text on both.
#[allow(
    dead_code,
    reason = "the primitives and reads of the storage slice use them"
)]
impl Backend {
    /// The placeholder of a `time` parameter, which is bound as its fixed-width text
    /// (`YYYY-MM-DDTHH:MM:SS.sssZ`): `$n::timestamptz` on Postgres, `$n` on SQLite.
    pub(crate) fn time_param(self, n: usize) -> String {
        match self {
            Backend::Postgres => format!("${n}::timestamptz"),
            Backend::Sqlite => format!("${n}"),
        }
    }

    /// The placeholder of a `json` parameter, which is bound as canonical JSON text:
    /// `$n::jsonb` on Postgres, `$n` on SQLite.
    pub(crate) fn json_param(self, n: usize) -> String {
        match self {
            Backend::Postgres => format!("${n}::jsonb"),
            Backend::Sqlite => format!("${n}"),
        }
    }

    /// A `time` column read back as its fixed-width text, under its own name.
    pub(crate) fn time_column(self, column: &str) -> String {
        match self {
            Backend::Postgres => {
                let name = column.rsplit('.').next().unwrap_or(column);
                format!(
                    "to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS {name}"
                )
            }
            Backend::Sqlite => column.to_owned(),
        }
    }

    /// A `json` column read back as text, under its own name. Postgres reformats `jsonb`, so
    /// storage parses the text and recomputes canonical forms in Rust (2.5).
    pub(crate) fn json_column(self, column: &str) -> String {
        match self {
            Backend::Postgres => {
                let name = column.rsplit('.').next().unwrap_or(column);
                format!("{column}::text AS {name}")
            }
            Backend::Sqlite => column.to_owned(),
        }
    }

    /// The row lock a read inside a `Tx` takes on the rows of one table of its `FROM` clause:
    /// ` FOR UPDATE OF <alias>` on Postgres (5.5 rules 5 and 6). SQLite has one writer (rule 8):
    /// the transaction already holds the database's write lock, so the clause is empty.
    pub(crate) fn for_update_of(self, alias: &str) -> String {
        match self {
            Backend::Postgres => format!(" FOR UPDATE OF {alias}"),
            Backend::Sqlite => String::new(),
        }
    }

    /// The literal of a `bool`: `true`/`false` on Postgres, `1`/`0` on SQLite.
    pub(crate) const fn bool_literal(self, value: bool) -> &'static str {
        match (self, value) {
            (Backend::Postgres, true) => "true",
            (Backend::Postgres, false) => "false",
            (Backend::Sqlite, true) => "1",
            (Backend::Sqlite, false) => "0",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_and_json_forms_differ_per_backend() {
        assert_eq!(Backend::Postgres.time_param(2), "$2::timestamptz");
        assert_eq!(Backend::Sqlite.time_param(2), "$2");
        assert_eq!(Backend::Postgres.json_param(1), "$1::jsonb");
        assert_eq!(
            Backend::Postgres.time_column("l.draft_updated_at"),
            "to_char(l.draft_updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS draft_updated_at"
        );
        assert_eq!(Backend::Sqlite.time_column("written_at"), "written_at");
        assert_eq!(
            Backend::Postgres.json_column("d.body"),
            "d.body::text AS body"
        );
        assert_eq!(Backend::Sqlite.bool_literal(true), "1");
        assert_eq!(Backend::Postgres.for_update_of("t"), " FOR UPDATE OF t");
        assert_eq!(Backend::Sqlite.for_update_of("t"), "");
    }
}
