//! Times in storage (docs/spec/storage.md 2.2 rule 2): whole milliseconds, UTC, and the
//! fixed-width text `YYYY-MM-DDTHH:MM:SS.sssZ` in which a time is bound on both databases and
//! stored on SQLite.

use chrono::{DateTime, NaiveDateTime, Utc};

use super::StorageError;

/// The fixed-width form of a stored time.
const FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3fZ";

/// A time truncated to whole milliseconds, as storage writes and binds it.
#[allow(dead_code, reason = "the primitives of the storage slice use it")]
pub(crate) fn truncate(at: DateTime<Utc>) -> DateTime<Utc> {
    crate::clock::truncate_to_millis(at)
}

/// The fixed-width text of a time, truncated to milliseconds: `2026-12-01T12:00:00.123Z`.
#[cfg_attr(
    not(any(feature = "postgres", feature = "sqlite")),
    allow(dead_code, reason = "nothing binds a time without a database feature")
)]
pub(crate) fn to_text(at: DateTime<Utc>) -> String {
    truncate(at).format(FORMAT).to_string()
}

/// A time read back from its fixed-width text.
#[allow(dead_code, reason = "the reads of the storage slice use it")]
pub(crate) fn from_text(text: &str) -> Result<DateTime<Utc>, StorageError> {
    if text.len() == 24
        && let Ok(at) = NaiveDateTime::parse_from_str(text, FORMAT)
    {
        return Ok(at.and_utc());
    }
    Err(StorageError::Database {
        message: format!("a stored time is not in the form YYYY-MM-DDTHH:MM:SS.sssZ: {text:?}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("a time")
            .with_timezone(&Utc)
    }

    #[test]
    fn a_time_is_truncated_to_milliseconds() {
        assert_eq!(
            to_text(at("2026-12-01T12:00:00.123456Z")),
            "2026-12-01T12:00:00.123Z"
        );
        assert_eq!(
            to_text(at("2026-12-01T12:00:00Z")),
            "2026-12-01T12:00:00.000Z"
        );
        assert_eq!(
            to_text(at("2026-11-05T10:00:00.1239Z")),
            "2026-11-05T10:00:00.123Z"
        );
        assert_eq!(
            truncate(at("2026-11-05T10:00:00.1239Z")),
            at("2026-11-05T10:00:00.123Z")
        );
    }

    #[test]
    fn the_fixed_width_text_reads_back() {
        assert_eq!(
            from_text("2026-12-01T12:00:00.123Z"),
            Ok(at("2026-12-01T12:00:00.123Z"))
        );
        for text in [
            "2026-12-01T12:00:00Z",
            "2026-12-01T12:00:00.123+00:00",
            "2026-12-01 12:00:00.123Z",
            "",
        ] {
            assert!(from_text(text).is_err(), "{text}");
        }
    }
}
