//! Read access to the database of a test's app: stored state an AC asserts directly, as JSON rows.

use laravel::db::{Connection, DatabaseManager, Row};
use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use laravel::time::civil::{Date, DateTime, Time};
use serde_json::{Map, Number, Value};

use super::database::connection_beside;
use super::{Db, TestApp, paths};
use crate::storage::KitStatement;

/// Read access to the database of a test's app, for stored state an AC asserts directly.
///
/// Its statements run on a connection of the kit's own beside the app's pool, so it sees what the
/// app has committed, and no listener of the app sees them.
#[derive(Clone)]
pub struct TestDatabase {
    app: TestApp,
}

impl TestDatabase {
    pub(crate) const fn new(app: TestApp) -> Self {
        Self { app }
    }

    /// Runs one statement and returns its rows as JSON objects, column name to value. For tables
    /// the calling test's own module defines.
    ///
    /// Placeholders are written `$1`, `$2`, … on both databases. A parameter is bound by its JSON
    /// type, following storage's column types: `null`, a boolean, a whole number (64 bits) or
    /// another number, a string as text, an array or object as its JSON text, which takes its type
    /// from the statement on Postgres (`jsonb` for a `jsonb` column). A string in the form of a UTC
    /// time (`2026-12-01T12:00:00.000Z`, with or without the fraction) is bound as a time: a
    /// `timestamptz` on Postgres, and on SQLite the text of the framework's timestamp form that
    /// storage writes. A string in the form of a UUID (36 lower-case characters) is bound as a
    /// `uuid` on Postgres and as that text on SQLite; cast the placeholder (`$1::text`) where a
    /// Postgres column holds such text as text. Postgres takes the type of a text parameter from
    /// the statement: cast it (`CAST($1 AS text)`) where nothing else gives it one, as in
    /// `$1 IS NULL`.
    ///
    /// Values come back as: `null`; a boolean for a Postgres `boolean`; a number, also for a
    /// SQLite boolean column, which reads as 0 or 1; a string for text, for a UUID, for a date and
    /// for a time (a `timestamptz`, and SQLite text in the framework's timestamp form, both in the
    /// fixed-width form `YYYY-MM-DDTHH:MM:SS.sssZ`); the JSON value of a `json` or `jsonb` column;
    /// lower-case hex for bytes.
    ///
    /// # Panics
    ///
    /// Panics when the statement fails, or when a column has a type this method does not read
    /// (cast it to text in the statement).
    pub async fn query(&self, sql: &str, params: &[Value]) -> Vec<Map<String, Value>> {
        let db = self.app.db();
        let connection = self.connection().await;
        let binds = params.iter().map(super::storage::bound).collect();
        let result = KitStatement::Connection(&connection)
            .rows(sql, binds)
            .await
            .and_then(|rows| rows.iter().map(|row| json_row(db, row)).collect());
        connection.close().await;
        result.unwrap_or_else(|error| panic!("TestDatabase::query failed: {error:#}\n\n{sql}"))
    }

    /// A connection of its own to the app's database, beside the app's pool: on a
    /// `DatabaseManager` of the kit's, so no listener of the app sees its statements, without a
    /// reader, and with one physical connection, so its statements share one session. Close it
    /// (`close().await`) when the test is done with it.
    pub async fn connection(&self) -> Connection {
        let manager = self.app.app().resolve::<DatabaseManager>().await;
        let app = manager
            .default_connection()
            .unwrap_or_else(|error| panic!("the app has no default connection: {error:#}"));
        connection_beside(&app, &self.app.app().config().app.base_path)
    }

    /// The stored row of the audit entry with sequence number `seq`, column name to value as
    /// [`query`](Self::query) returns them, or `None` when no entry has that number. The audit
    /// log's reads return an entry in its wire shape; this is the row behind it, for a check of
    /// what an append stored. Only the audit module names the log's table, so a test reads the
    /// row here instead of naming it in a statement of its own.
    ///
    /// # Panics
    ///
    /// Panics when the statement fails.
    pub async fn audit_row(&self, seq: u64) -> Option<Map<String, Value>> {
        self.query(crate::audit::STORED_ROW, &[Value::from(seq)])
            .await
            .into_iter()
            .next()
    }

    /// The number of rows of a table.
    ///
    /// # Panics
    ///
    /// Panics when `table` is not a plain table name or the table does not exist.
    pub async fn count(&self, table: &str) -> u64 {
        assert!(
            !table.is_empty()
                && table
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                && !table.as_bytes()[0].is_ascii_digit(),
            "TestDatabase::count takes a table name, not {table:?}"
        );
        let rows = self
            .query(&format!("SELECT COUNT(*) AS rows FROM \"{table}\""), &[])
            .await;
        rows.first()
            .and_then(|row| row.get("rows"))
            .and_then(Value::as_u64)
            .unwrap_or_else(|| panic!("TestDatabase::count read no number for the table {table}"))
    }
}

/// A string in the form of a UTC time: `YYYY-MM-DDTHH:MM:SSZ`, optionally with a fraction of
/// up to nine digits before the `Z`, as a timestamp.
pub(crate) fn utc_time(text: &str) -> Option<Timestamp> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let digits = |part: &str, length: usize| -> Option<i32> {
        (part.len() == length && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };

    let mut date = date.splitn(3, '-');
    let year = digits(date.next()?, 4)?;
    let month = digits(date.next()?, 2)?;
    let day = digits(date.next()?, 2)?;

    let (clock, fraction) = match time.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (time, None),
    };
    let mut clock = clock.splitn(3, ':');
    let hour = digits(clock.next()?, 2)?;
    let minute = digits(clock.next()?, 2)?;
    let second = digits(clock.next()?, 2)?;
    let nanosecond = match fraction {
        None => 0,
        Some(fraction) if (1..=9).contains(&fraction.len()) => {
            digits(fraction, fraction.len())? * 10_i32.pow(9 - u32::try_from(fraction.len()).ok()?)
        }
        Some(_) => return None,
    };

    let date = Date::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
    )
    .ok()?;
    let time = Time::new(
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second).ok()?,
        nanosecond,
    )
    .ok()?;
    laravel::time::tz::Offset::UTC
        .to_timestamp(DateTime::from_parts(date, time))
        .ok()
}

/// SQLite text in the framework's timestamp form (`YYYY-MM-DDTHH:MM:SS`, the fraction in 3, 6 or
/// 9 digits when it is not zero, then `+00:00`;
/// `laravel-rust-database-0.3.0/src/db/temporal.rs:60-97`) in the fixed-width form
/// `YYYY-MM-DDTHH:MM:SS.sssZ` that a Postgres `timestamptz` reads back as; other text as it is.
fn sqlite_text(text: String) -> String {
    let Some(clock) = text.strip_suffix("+00:00") else {
        return text;
    };
    let (seconds, fraction) = match clock.split_once('.') {
        Some((seconds, fraction)) => (seconds, Some(fraction)),
        None => (clock, None),
    };
    let fraction_ok = fraction.is_none_or(|fraction| {
        [3, 6, 9].contains(&fraction.len()) && fraction.bytes().all(|byte| byte.is_ascii_digit())
    });
    match (fraction_ok, utc_time(&format!("{clock}Z")), seconds.len()) {
        (true, Some(at), 19) => time_text(at),
        _ => text,
    }
}

/// A time in the fixed-width form the kit reads times back in: `YYYY-MM-DDTHH:MM:SS.sssZ`.
fn time_text(at: Timestamp) -> String {
    format!("{:.3}", crate::clock::truncate_to_millis(at))
}

fn float(value: f64) -> Value {
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// A row as a JSON object, column name to value.
fn json_row(db: Db, row: &Row) -> laravel::Result<Map<String, Value>> {
    let mut object = Map::new();
    for (index, column) in row.column_names().into_iter().enumerate() {
        let value = match db {
            Db::Sqlite => sqlite_value(row, index)?,
            Db::Postgres => postgres_value(row, index, column)?,
        };
        object.insert(column.to_owned(), value);
    }
    Ok(object)
}

/// A SQLite value by its storage class. A SQLite row keeps no declared column type, so a
/// boolean column reads as its integer.
fn sqlite_value(row: &Row, index: usize) -> laravel::Result<Value> {
    // The framework's SQLite decoders are strict per storage class: an `i64` only from INTEGER,
    // an `f64` from REAL (INTEGER is read above), a `String` only from TEXT.
    if let Ok(whole) = row.try_get::<Option<i64>>(index) {
        return Ok(whole.map_or(Value::Null, Value::from));
    }
    if let Ok(real) = row.try_get::<f64>(index) {
        return Ok(float(real));
    }
    if let Ok(text) = row.try_get::<String>(index) {
        return Ok(Value::String(sqlite_text(text)));
    }
    let bytes = row.try_get::<Vec<u8>>(index)?;
    Ok(Value::String(paths::hex(&bytes)))
}

/// A Postgres value by its column type. A row exposes no column type, but the framework's typed
/// decoders accept only their own types
/// (`laravel-rust-database-0.3.0/src/db/driver/postgres.rs:889-1080`), so each read below is
/// exact. Text and `json` decode as each other; the type name in the error of a read that fails
/// tells them apart (`postgres.rs:1102-1107`).
fn postgres_value(row: &Row, index: usize, column: &str) -> laravel::Result<Value> {
    match row.try_get::<Option<bool>>(index) {
        Ok(None) => return Ok(Value::Null),
        Ok(Some(value)) => return Ok(Value::Bool(value)),
        Err(_) => {}
    }
    // `smallint`, `integer`, `bigint` and a whole `numeric`.
    if let Ok(whole) = row.try_get::<i64>(index) {
        return Ok(Value::from(whole));
    }
    if let Ok(real) = row.try_get::<f64>(index) {
        return Ok(float(real));
    }
    if let Ok(at) = row.try_get::<Timestamp>(index) {
        return Ok(Value::String(time_text(at)));
    }
    if let Ok(date) = row.try_get::<Date>(index) {
        return Ok(Value::String(date.strftime("%Y-%m-%d").to_string()));
    }
    let type_name = match row.try_get::<Vec<u8>>(index) {
        Ok(bytes) => return Ok(Value::String(paths::hex(&bytes))),
        Err(error) => postgres_type(&error),
    };
    match type_name.as_deref() {
        Some("json" | "jsonb") => row.try_get::<Value>(index),
        Some("numeric") => Ok(numeric(&row.try_get::<Decimal>(index)?.to_string())),
        Some("void") => Ok(Value::Null),
        // Text, a UUID (in its hyphenated form), a name, an enum.
        other => row.try_get::<String>(index).map(Value::String).map_err(|_| {
            laravel::Error::msg(format!(
                "the column {column} has the type {}, which TestDatabase::query does not read; cast it to text in the statement",
                other.unwrap_or("unknown")
            ))
        }),
    }
}

/// The PostgreSQL type a failed typed read names: "… is not compatible with PostgreSQL type
/// `jsonb`".
fn postgres_type(error: &laravel::Error) -> Option<String> {
    let message = format!("{error:#}");
    let (_, rest) = message.split_once("PostgreSQL type `")?;
    let (name, _) = rest.split_once('`')?;
    Some(name.to_owned())
}

/// A `numeric` value as a JSON number where it is one, else as its text.
fn numeric(text: &str) -> Value {
    text.parse::<i64>()
        .map(Value::from)
        .or_else(|_| text.parse::<f64>().map(float))
        .unwrap_or_else(|_| Value::String(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_utc_times_are_bound_as_times() {
        let time = |text| utc_time(text).map(time_text);
        assert_eq!(
            time("2026-12-01T12:00:00Z").as_deref(),
            Some("2026-12-01T12:00:00.000Z")
        );
        assert_eq!(
            time("2027-01-05T08:30:00.123456Z").as_deref(),
            Some("2027-01-05T08:30:00.123Z")
        );
        assert_eq!(
            time("2028-02-29T23:59:59.9Z").as_deref(),
            Some("2028-02-29T23:59:59.900Z")
        );
        for text in [
            "2027-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-00-10T00:00:00Z",
            "2026-12-01",
            "2026-12-01 12:00:00Z",
            "2026-12-01T12:00:00",
            "2026-12-01T12:00:00+01:00",
            "2026-13-01T12:00:00Z",
            "2026-12-01T12:00:00.Z",
            "2026-12-01T12:00Z",
        ] {
            assert_eq!(time(text), None, "{text}");
        }
    }

    #[test]
    fn a_time_reads_back_from_sqlite_in_the_fixed_width_form() {
        for (stored, read) in [
            ("2026-12-01T12:00:00+00:00", "2026-12-01T12:00:00.000Z"),
            ("2026-12-01T12:00:01.500+00:00", "2026-12-01T12:00:01.500Z"),
            (
                "2026-12-01T12:00:00.000250+00:00",
                "2026-12-01T12:00:00.000Z",
            ),
            ("2026-12-01T12:00:00.123Z", "2026-12-01T12:00:00.123Z"),
            ("12:00+00:00", "12:00+00:00"),
            (
                "2026-12-01T12:00:00.12+00:00",
                "2026-12-01T12:00:00.12+00:00",
            ),
            ("hello", "hello"),
        ] {
            assert_eq!(sqlite_text(stored.to_owned()), read, "{stored}");
        }
    }

    #[test]
    fn a_numeric_is_a_number_where_json_has_one() {
        assert_eq!(numeric("42"), Value::from(42));
        assert_eq!(numeric("-1.5"), float(-1.5));
        assert_eq!(numeric("NaN"), Value::Null);
    }

    #[test]
    fn the_type_of_a_failed_postgres_read_is_its_name_in_the_error() {
        let error = laravel::Error::msg(
            "error occurred while decoding column 0: mismatched types; Rust type `Vec<u8>` is not compatible with PostgreSQL type `jsonb`",
        );
        assert_eq!(postgres_type(&error).as_deref(), Some("jsonb"));
        assert_eq!(postgres_type(&laravel::Error::msg("unexpected null")), None);
    }
}
