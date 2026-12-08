//! The kit's contract check: an extension writes its declared tables only inside a dispatch.
//!
//! The dispatcher counts its dispatches in flight per app, from step 4 to the end of step 9. Once per
//! app the kit installs a listener with the framework's `db::listen`, which sees every successful
//! statement on every connection of the app, synchronously while the statement runs. While a check
//! watches, an `INSERT`, `UPDATE` or `DELETE` on a table the extension declared is a violation when
//! no dispatch is in flight.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use laravel::db::QueryInfo;

/// The contract check of one app: the dispatcher's count and what a running check watches.
pub(crate) struct Contract {
    in_flight: Arc<AtomicUsize>,
    watch: Mutex<Option<Watch>>,
}

/// What one `assert_writes_in_actions` watches, and the first violation it saw.
struct Watch {
    namespace: &'static str,
    tables: Vec<&'static str>,
    violation: Option<String>,
}

impl Contract {
    /// The check over the dispatcher's count of dispatches in flight.
    pub(crate) fn new(in_flight: Arc<AtomicUsize>) -> Contract {
        Contract {
            in_flight,
            watch: Mutex::new(None),
        }
    }

    /// Starts watching the writes to `tables` of the extension `namespace`.
    pub(crate) fn start(&self, namespace: &'static str, tables: Vec<&'static str>) {
        *self.lock() = Some(Watch {
            namespace,
            tables,
            violation: None,
        });
    }

    /// Stops watching and returns the first violation, as the panic message says it.
    pub(crate) fn finish(&self) -> Option<String> {
        self.lock().take().and_then(|watch| watch.violation)
    }

    /// What the framework's query listener calls for every successful statement of the app.
    pub(crate) fn observe(&self, query: &QueryInfo) {
        let mut guard = self.lock();
        let Some(watch) = guard.as_mut() else {
            return;
        };
        if watch.violation.is_some() {
            return;
        }
        let Some((verb, table)) = write_target(&query.sql) else {
            return;
        };
        let Some(declared) = watch.tables.iter().find(|declared| **declared == table) else {
            return;
        };
        if self.in_flight.load(Ordering::SeqCst) == 0 {
            watch.violation = Some(format!(
                "oxleaf-contract: {verb} on {declared} outside an action of {} (at {})",
                watch.namespace, query.location
            ));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Watch>> {
        self.watch.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The verb and the table of a statement that writes: `INSERT [OR …] INTO <table>`, `UPDATE [OR …]
/// <table>` or `DELETE FROM <table>`, in any case, the table without its identifier quotes or
/// schema. `None` for any other statement.
fn write_target(sql: &str) -> Option<(&'static str, String)> {
    let mut words = sql.split_whitespace();
    let verb = match words.next()?.to_ascii_uppercase().as_str() {
        "INSERT" => "INSERT",
        "UPDATE" => "UPDATE",
        "DELETE" => "DELETE",
        _ => return None,
    };
    let table = match verb {
        "INSERT" => words
            .by_ref()
            .find(|word| word.eq_ignore_ascii_case("into"))
            .and_then(|_| words.next())?,
        "DELETE" => words
            .by_ref()
            .find(|word| word.eq_ignore_ascii_case("from"))
            .and_then(|_| words.next())?,
        _ => {
            let word = words.next()?;
            if word.eq_ignore_ascii_case("or") {
                words.nth(1)?
            } else {
                word
            }
        }
    };
    let name = table.split('(').next().unwrap_or_default();
    let name = name.rsplit('.').next().unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|c| !matches!(c, '"' | '`' | '[' | ']'))
        .collect();
    (!name.is_empty()).then_some((verb, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_names_its_verb_and_table_without_quotes() {
        let cases = [
            (
                "insert into \"kit_stamps\" (\"id\", \"label\") values ($1, $2)",
                Some(("INSERT", "kit_stamps")),
            ),
            (
                "insert into `kit_stamps` (`id`) values (?)",
                Some(("INSERT", "kit_stamps")),
            ),
            (
                "INSERT OR REPLACE INTO kit_stamps(id) VALUES (?)",
                Some(("INSERT", "kit_stamps")),
            ),
            (
                "update \"kit_stamps\" set \"refunded\" = $1 where \"id\" = $2",
                Some(("UPDATE", "kit_stamps")),
            ),
            (
                "UPDATE OR IGNORE kit_stamps SET refunded = 1",
                Some(("UPDATE", "kit_stamps")),
            ),
            (
                "delete from \"public\".\"kit_stamps\" where \"id\" = $1",
                Some(("DELETE", "kit_stamps")),
            ),
            ("select * from \"kit_stamps\"", None),
            ("SAVEPOINT oxleaf_1", None),
            ("", None),
        ];
        for (sql, expected) in cases {
            let got = write_target(sql);
            assert_eq!(
                got.as_ref().map(|(verb, table)| (*verb, table.as_str())),
                expected,
                "{sql}"
            );
        }
    }
}
