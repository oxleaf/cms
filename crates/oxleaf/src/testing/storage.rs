//! Test access to the framework transaction handle of a `Tx` (docs/spec/storage.md 5.1).
//!
//! An addition to the kit of docs/spec/harness.md 4.3: AC-STORE-22 writes a row "through the
//! framework transaction handle of the `Tx`", which is `pub(crate)`, from a test in another
//! crate.

use std::borrow::Cow;

use laravel::db::Value as Bound;
use laravel::db::sqlx::AssertSqlSafe;
use serde_json::Value;

use crate::storage::Tx;

/// Runs one statement through the framework transaction handle of `tx`, as another module's
/// write in the same action would, and returns the number of rows it changed. The statement is
/// not storage's own, so `Storage::statements_executed` does not count it.
///
/// Placeholders are written `$1`, `$2`, … on both databases. A parameter is bound by its JSON
/// type: `null` (as text), a boolean, a whole number (64 bits) or another number, a string in
/// the form of a UUID (36 lowercase characters with hyphens) as a `uuid`, a string in the form of
/// a UTC time (`2026-12-01T12:00:00.000Z`) as a time, as storage binds one, any other string as
/// text, an array or object as JSON text.
///
/// # Panics
///
/// Panics when the statement fails.
pub async fn framework_execute(tx: &mut Tx, sql: &str, params: &[Value]) -> u64 {
    let mut query = tx.db().query(AssertSqlSafe(sql.to_owned()));
    for param in params {
        query = query.bind(bound(param));
    }
    match query.statement().await {
        Ok(result) => result.rows_affected(),
        Err(error) => panic!("framework_execute failed: {error:#}\n\n{sql}"),
    }
}

fn bound(param: &Value) -> Bound<'static> {
    match param {
        Value::Null => Bound::Text(None),
        Value::Bool(value) => Bound::Boolean(Some(*value)),
        Value::Number(number) => match number.as_i64() {
            Some(whole) => Bound::BigInteger(Some(whole)),
            None => Bound::Double(number.as_f64()),
        },
        Value::String(text) => match (uuid(text), super::query::utc_time(text)) {
            (Some(uuid), _) => Bound::Uuid(Some(uuid)),
            (None, Some(at)) => Bound::Timestamp(Some(at)),
            (None, None) => Bound::Text(Some(Cow::Owned(text.clone()))),
        },
        json @ (Value::Array(_) | Value::Object(_)) => {
            Bound::Text(Some(Cow::Owned(json.to_string())))
        }
    }
}

/// A UUID in its canonical text form only.
fn uuid(text: &str) -> Option<uuid::Uuid> {
    let parsed = crate::id::parse_uuid(text)?;
    (parsed.hyphenated().to_string() == text).then_some(parsed)
}
