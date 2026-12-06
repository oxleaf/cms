//! What the migrations of `crates/oxleaf/database/migrations/` need beside the framework's
//! schema builder (docs/spec/storage.md 2.2, 3.10, D-FIT-06).
//!
//! A migration builds every table with `tx.schema().create(..)`, one definition for both
//! databases. Two logical types have no builder method of their own on Postgres:
//!
//! - `text` is `text COLLATE "C"`, so text compares by code point. SQLite has no collation named
//!   `C` and compares bytes already, so the collation is set on Postgres only.
//! - `time` is `timestamptz`, while the builder's `timestamp` is `timestamp without time zone`
//!   there (docs/spec/architecture.md section 10). Right after the table is created, and while it
//!   is still empty, one statement changes the table's time columns to `timestamptz`.
//!
//! [`Columns`] adds both kinds of column to a table and issues that statement.

use laravel::db::schema::{Blueprint, ColumnDefinition};
use laravel::db::sqlx::AssertSqlSafe;
use laravel::db::{AnyTransaction, Driver};

/// The `text` and `time` columns of one table that a migration creates.
pub(crate) struct Columns {
    driver: Driver,
    times: Vec<String>,
}

impl Columns {
    /// For a table created in `tx`. Oxleaf's tables need Postgres or SQLite: any other database
    /// is refused before a statement runs.
    pub(crate) fn new(tx: &AnyTransaction<'_>) -> laravel::Result<Self> {
        match tx.driver() {
            driver @ (Driver::Postgres | Driver::Sqlite) => Ok(Self {
                driver,
                times: Vec::new(),
            }),
            driver => Err(laravel::Error::msg(format!(
                "oxleaf: its tables need Postgres or SQLite, not {driver}"
            ))),
        }
    }

    /// Adds a column of the logical type `text`.
    pub(crate) fn text<'b>(
        &self,
        table: &'b mut Blueprint,
        name: &str,
    ) -> &'b mut ColumnDefinition {
        let column = table.text(name);
        if self.driver == Driver::Postgres {
            column.collation("C");
        }
        column
    }

    /// Adds a column of the logical type `time`; [`Self::timestamptz`] completes it on Postgres.
    pub(crate) fn time<'b>(
        &mut self,
        table: &'b mut Blueprint,
        name: &str,
    ) -> &'b mut ColumnDefinition {
        self.times.push(name.to_owned());
        table.timestamp(name)
    }

    /// On Postgres, changes every time column of `table` to `timestamptz` in one statement. Runs
    /// right after the table's `create`, while the table is empty; does nothing on SQLite.
    pub(crate) async fn timestamptz(
        self,
        tx: &mut AnyTransaction<'_>,
        table: &str,
    ) -> laravel::Result<()> {
        if let Some(statement) = self.statement(table) {
            // The names are the migration's own literals, quoted.
            tx.query(AssertSqlSafe(statement)).statement().await?;
        }
        Ok(())
    }

    fn statement(&self, table: &str) -> Option<String> {
        if self.driver != Driver::Postgres || self.times.is_empty() {
            return None;
        }
        let changes: Vec<String> = self
            .times
            .iter()
            .map(|column| format!("ALTER COLUMN {} TYPE timestamptz", quoted(column)))
            .collect();
        Some(format!(
            "ALTER TABLE {} {}",
            quoted(table),
            changes.join(", ")
        ))
    }
}

/// An SQL identifier in double quotes.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(driver: Driver) -> Columns {
        Columns {
            driver,
            times: vec!["created_at".to_owned(), "key".to_owned()],
        }
    }

    #[test]
    fn postgres_gets_one_statement_for_all_time_columns() {
        assert_eq!(
            columns(Driver::Postgres)
                .statement("oxleaf_things")
                .as_deref(),
            Some(
                r#"ALTER TABLE "oxleaf_things" ALTER COLUMN "created_at" TYPE timestamptz, ALTER COLUMN "key" TYPE timestamptz"#
            )
        );
    }

    #[test]
    fn sqlite_and_a_table_without_time_columns_get_no_statement() {
        assert_eq!(columns(Driver::Sqlite).statement("oxleaf_things"), None);
        let none = Columns {
            driver: Driver::Postgres,
            times: Vec::new(),
        };
        assert_eq!(none.statement("oxleaf_things"), None);
    }
}
