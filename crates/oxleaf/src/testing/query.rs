//! Read access to the database of a test's app: stored state an AC asserts directly, as JSON rows.

use laravel::db::sqlx::error::BoxDynError;
use laravel::db::sqlx::postgres::{PgArgumentBuffer, PgRow, PgTypeInfo, PgValueRef};
use laravel::db::sqlx::sqlite::{SqliteRow, SqliteValueRef};
use laravel::db::sqlx::types::time::{Date, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};
use laravel::db::sqlx::types::{BigDecimal, Json, Uuid};
use laravel::db::sqlx::{
    self, AssertSqlSafe, Column as _, Decode, Postgres, Row as _, Sqlite, TypeInfo as _,
    ValueRef as _,
};
use serde_json::{Map, Number, Value};

use super::{Db, TestApp, paths};

/// Read access to the database of a test's app, for stored state an AC asserts directly.
///
/// It uses the app's own connection pool, so it sees what the app has committed.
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
    /// another number, a string as text, an array or object as JSON (`jsonb` on Postgres, text on
    /// SQLite). A string in the form of a UTC time (`2026-12-01T12:00:00.000Z`, with or without the
    /// fraction) is bound as a time: a `timestamptz` on Postgres, and on SQLite the text of the
    /// framework's timestamp form that storage writes. On Postgres a string in the form of a UUID
    /// (36 lower-case characters) is bound as `uuid`; cast the placeholder (`$1::text`) where a
    /// column holds such text as text.
    ///
    /// Values come back as: `null`; a boolean (Postgres `boolean`, a SQLite column declared
    /// `BOOLEAN`); a number; a string for text, for a UUID, for a date and for a time (a
    /// `timestamptz`, and SQLite text in the framework's timestamp form, both in the fixed-width
    /// form `YYYY-MM-DDTHH:MM:SS.sssZ`); the JSON value of a `json` or `jsonb` column; lower-case
    /// hex for bytes.
    ///
    /// # Panics
    ///
    /// Panics when the statement fails, or when a column has a type this method does not read
    /// (cast it to text in the statement).
    pub async fn query(&self, sql: &str, params: &[Value]) -> Vec<Map<String, Value>> {
        let result = match self.app.db() {
            Db::Sqlite => self.query_sqlite(sql, params).await,
            Db::Postgres => self.query_postgres(sql, params).await,
        };
        result.unwrap_or_else(|error| panic!("TestDatabase::query failed: {error}\n\n{sql}"))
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

    async fn query_sqlite(
        &self,
        sql: &str,
        params: &[Value],
    ) -> Result<Vec<Map<String, Value>>, BoxDynError> {
        let manager = self
            .app
            .app()
            .resolve::<laravel::db::DatabaseManager>()
            .await;
        let mut connection = manager
            .default_connection()?
            .typed::<Sqlite>()?
            .acquire()
            .await?;
        let mut query = sqlx::query(AssertSqlSafe(sql.to_owned()));
        for param in params {
            query = match param {
                Value::Null => query.bind(None::<String>),
                Value::Bool(value) => query.bind(*value),
                Value::Number(number) => match (number.as_i64(), number.as_f64()) {
                    (Some(whole), _) => query.bind(whole),
                    (None, value) => query.bind(value),
                },
                Value::String(text) => match utc_time(text) {
                    Some(at) => query.bind(sqlite_time_text(at)),
                    None => query.bind(text.clone()),
                },
                json @ (Value::Array(_) | Value::Object(_)) => query.bind(json.to_string()),
            };
        }
        let rows = query.fetch_all(&mut *connection).await?;
        rows.iter().map(sqlite_row).collect()
    }

    async fn query_postgres(
        &self,
        sql: &str,
        params: &[Value],
    ) -> Result<Vec<Map<String, Value>>, BoxDynError> {
        let manager = self
            .app
            .app()
            .resolve::<laravel::db::DatabaseManager>()
            .await;
        let mut connection = manager
            .default_connection()?
            .typed::<Postgres>()?
            .acquire()
            .await?;
        let mut query = sqlx::query(AssertSqlSafe(sql.to_owned()));
        for param in params {
            query = match param {
                Value::Null => query.bind(UntypedNull),
                Value::Bool(value) => query.bind(*value),
                Value::Number(number) => match (number.as_i64(), number.as_f64()) {
                    (Some(whole), _) => query.bind(whole),
                    (None, value) => query.bind(value),
                },
                Value::String(text) => match (as_uuid(text), as_time(text)) {
                    (Some(uuid), _) => query.bind(uuid),
                    (None, Some(time)) => query.bind(time),
                    (None, None) => query.bind(text.clone()),
                },
                json @ (Value::Array(_) | Value::Object(_)) => query.bind(Json(json.clone())),
            };
        }
        let rows = query.fetch_all(&mut *connection).await?;
        rows.iter().map(postgres_row).collect()
    }
}

/// A `NULL` parameter whose type Postgres takes from the statement.
struct UntypedNull;

impl sqlx::Type<Postgres> for UntypedNull {
    fn type_info() -> PgTypeInfo {
        // Type 0 is "unspecified": the server infers the parameter's type.
        PgTypeInfo::with_oid(sqlx::postgres::types::Oid(0))
    }
}

impl sqlx::Encode<'_, Postgres> for UntypedNull {
    fn encode_by_ref(
        &self,
        _buffer: &mut PgArgumentBuffer,
    ) -> Result<sqlx::encode::IsNull, BoxDynError> {
        Ok(sqlx::encode::IsNull::Yes)
    }
}

/// A string in the canonical form of a UUID: 36 lower-case characters with four hyphens.
fn as_uuid(text: &str) -> Option<Uuid> {
    let canonical = text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
        });
    canonical.then(|| Uuid::parse_str(text).ok()).flatten()
}

/// A string in the form of a UTC time (see [`as_time`]), as a timestamp.
pub(crate) fn utc_time(text: &str) -> Option<laravel::time::Timestamp> {
    let at = as_time(text)?;
    laravel::time::Timestamp::from_nanosecond(at.unix_timestamp_nanos()).ok()
}

/// A time as SQLite stores a bound `laravel::db::Value::Timestamp`: `YYYY-MM-DDTHH:MM:SS`, the
/// fraction in 3, 6 or 9 digits when it is not zero, then `+00:00`
/// (`laravel-rust-database-0.2.0/src/db/neutral/temporal.rs:184-226`).
fn sqlite_time_text(at: laravel::time::Timestamp) -> String {
    let civil = laravel::time::tz::Offset::UTC.to_datetime(at);
    let nanos = civil.subsec_nanosecond();
    let fraction = if nanos == 0 {
        String::new()
    } else if nanos % 1_000_000 == 0 {
        format!(".{:03}", nanos / 1_000_000)
    } else if nanos % 1_000 == 0 {
        format!(".{:06}", nanos / 1_000)
    } else {
        format!(".{nanos:09}")
    };
    format!("{}{fraction}+00:00", civil.strftime("%Y-%m-%dT%H:%M:%S"))
}

/// SQLite text in the framework's timestamp form (see [`sqlite_time_text`]) in the fixed-width
/// form `YYYY-MM-DDTHH:MM:SS.sssZ` that a Postgres `timestamptz` reads back as; other text as it
/// is.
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
        (true, Some(at), 19) => format!("{:.3}", crate::clock::truncate_to_millis(at)),
        _ => text,
    }
}

/// A string in the form of a UTC time: `YYYY-MM-DDTHH:MM:SSZ`, optionally with a fraction of
/// up to nine digits before the `Z`.
fn as_time(text: &str) -> Option<OffsetDateTime> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let digits = |part: &str, length: usize| -> Option<u32> {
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
            digits(fraction, fraction.len())? * 10_u32.pow(9 - u32::try_from(fraction.len()).ok()?)
        }
        Some(_) => return None,
    };

    let date =
        Date::from_ordinal_date(i32::try_from(year).ok()?, day_of_year(year, month, day)?).ok()?;
    let time = Time::from_hms_nano(
        u8::try_from(hour).ok()?,
        u8::try_from(minute).ok()?,
        u8::try_from(second).ok()?,
        nanosecond,
    )
    .ok()?;
    Some(PrimitiveDateTime::new(date, time).assume_utc())
}

/// The number of a day within its year, from 1; `None` when the month has no such day.
fn day_of_year(year: u32, month: u32, day: u32) -> Option<u16> {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let lengths = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let month = usize::try_from(month.checked_sub(1)?).ok()?;
    let length = *lengths.get(month)?;
    if day == 0 || day > length {
        return None;
    }
    u16::try_from(lengths[..month].iter().sum::<u32>() + day).ok()
}

/// A time in the fixed-width form the kit reads times back in: `YYYY-MM-DDTHH:MM:SS.sssZ`.
fn time_text(at: PrimitiveDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
        at.millisecond()
    )
}

fn date_text(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn float(value: f64) -> Value {
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

fn sqlite_row(row: &SqliteRow) -> Result<Map<String, Value>, BoxDynError> {
    let mut object = Map::new();
    for column in row.columns() {
        let index = column.ordinal();
        let raw = row.try_get_raw(index)?;
        let value = if raw.is_null() {
            Value::Null
        } else {
            // The storage class of this value; the column's declared type tells a boolean from
            // a whole number.
            let class = raw.type_info().name().to_owned();
            let boolean = column.type_info().name() == "BOOLEAN";
            match class.as_str() {
                "INTEGER" if boolean => Value::Bool(sqlite::<i64>(raw)? != 0),
                "INTEGER" => Value::from(sqlite::<i64>(raw)?),
                "REAL" => float(sqlite::<f64>(raw)?),
                "TEXT" => Value::String(sqlite_text(sqlite::<String>(raw)?)),
                "BLOB" => Value::String(paths::hex(&sqlite::<Vec<u8>>(raw)?)),
                other => return Err(unreadable(column.name(), other)),
            }
        };
        object.insert(column.name().to_owned(), value);
    }
    Ok(object)
}

fn sqlite<'r, T: Decode<'r, Sqlite>>(raw: SqliteValueRef<'r>) -> Result<T, BoxDynError> {
    T::decode(raw)
}

fn postgres_row(row: &PgRow) -> Result<Map<String, Value>, BoxDynError> {
    let mut object = Map::new();
    for column in row.columns() {
        let index = column.ordinal();
        let raw = row.try_get_raw(index)?;
        let value = if raw.is_null() {
            Value::Null
        } else {
            let type_name = raw.type_info().name().to_owned();
            match type_name.as_str() {
                "BOOL" => Value::Bool(postgres::<bool>(raw)?),
                "INT2" => Value::from(postgres::<i16>(raw)?),
                "INT4" => Value::from(postgres::<i32>(raw)?),
                "INT8" => Value::from(postgres::<i64>(raw)?),
                "FLOAT4" => float(f64::from(postgres::<f32>(raw)?)),
                "FLOAT8" => float(postgres::<f64>(raw)?),
                "NUMERIC" => numeric(&postgres::<BigDecimal>(raw)?.to_string()),
                "TEXT" | "VARCHAR" | "CHAR" | "NAME" => Value::String(postgres::<String>(raw)?),
                "UUID" => Value::String(postgres::<Uuid>(raw)?.to_string()),
                "JSON" | "JSONB" => postgres::<Value>(raw)?,
                "TIMESTAMPTZ" => {
                    let at = postgres::<OffsetDateTime>(raw)?.to_offset(UtcOffset::UTC);
                    Value::String(time_text(PrimitiveDateTime::new(at.date(), at.time())))
                }
                "TIMESTAMP" => Value::String(time_text(postgres::<PrimitiveDateTime>(raw)?)),
                "DATE" => Value::String(date_text(postgres::<Date>(raw)?)),
                "BYTEA" => Value::String(paths::hex(&postgres::<Vec<u8>>(raw)?)),
                "VOID" => Value::Null,
                other => return Err(unreadable(column.name(), other)),
            }
        };
        object.insert(column.name().to_owned(), value);
    }
    Ok(object)
}

fn postgres<'r, T: Decode<'r, Postgres>>(raw: PgValueRef<'r>) -> Result<T, BoxDynError> {
    T::decode(raw)
}

/// A `numeric` value as a JSON number where it is one, else as its text.
fn numeric(text: &str) -> Value {
    text.parse::<i64>()
        .map(Value::from)
        .or_else(|_| text.parse::<f64>().map(float))
        .unwrap_or_else(|_| Value::String(text.to_owned()))
}

fn unreadable(column: &str, type_name: &str) -> BoxDynError {
    format!("the column {column} has the type {type_name}, which TestDatabase::query does not read; cast it to text in the statement").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_uuids_and_utc_times_are_bound_by_their_type() {
        assert!(as_uuid("0b9f4a6e-1c2d-4e3f-8a9b-0c1d2e3f4a5b").is_some());
        assert!(as_uuid("0B9F4A6E-1C2D-4E3F-8A9B-0C1D2E3F4A5B").is_none());
        assert!(as_uuid("0b9f4a6e1c2d4e3f8a9b0c1d2e3f4a5b").is_none());
        assert!(as_uuid("hello").is_none());

        let time =
            |text| as_time(text).map(|at| time_text(PrimitiveDateTime::new(at.date(), at.time())));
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
        let at = |text: &str| utc_time(text).expect("a time");
        assert_eq!(
            sqlite_time_text(at("2026-12-01T12:00:00.000Z")),
            "2026-12-01T12:00:00+00:00"
        );
        assert_eq!(
            sqlite_time_text(at("2026-12-01T12:00:01.5Z")),
            "2026-12-01T12:00:01.500+00:00"
        );
        assert_eq!(
            sqlite_time_text(at("2026-12-01T12:00:01.000250Z")),
            "2026-12-01T12:00:01.000250+00:00"
        );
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
}
