//! Times in storage (docs/spec/storage.md 2.2 rule 2): whole milliseconds, UTC, and the
//! fixed-width text `YYYY-MM-DDTHH:MM:SS.sssZ` in which a time is bound on both databases and
//! stored on SQLite.

use laravel::time::Timestamp;

use super::StorageError;

/// The fixed-width form of a stored time: where its separators stand, and its length.
const SEPARATORS: [(usize, u8); 7] = [
    (4, b'-'),
    (7, b'-'),
    (10, b'T'),
    (13, b':'),
    (16, b':'),
    (19, b'.'),
    (23, b'Z'),
];
const LENGTH: usize = 24;

/// A time truncated to whole milliseconds, as storage writes and binds it.
#[allow(dead_code, reason = "the primitives of the storage slice use it")]
pub(crate) fn truncate(at: Timestamp) -> Timestamp {
    crate::clock::truncate_to_millis(at)
}

/// The fixed-width text of a time, truncated to milliseconds: `2026-12-01T12:00:00.123Z`.
#[cfg_attr(
    not(any(feature = "postgres", feature = "sqlite")),
    allow(dead_code, reason = "nothing binds a time without a database feature")
)]
pub(crate) fn to_text(at: Timestamp) -> String {
    format!("{:.3}", truncate(at))
}

/// A time read back from its fixed-width text.
#[allow(dead_code, reason = "the reads of the storage slice use it")]
pub(crate) fn from_text(text: &str) -> Result<Timestamp, StorageError> {
    let bytes = text.as_bytes();
    let fixed_width = bytes.len() == LENGTH
        && bytes.iter().enumerate().all(|(at, byte)| {
            match SEPARATORS.iter().find(|(position, _)| *position == at) {
                Some((_, separator)) => byte == separator,
                None => byte.is_ascii_digit(),
            }
        });
    if fixed_width && let Ok(at) = text.parse::<Timestamp>() {
        return Ok(at);
    }
    Err(StorageError::Database {
        message: format!("a stored time is not in the form YYYY-MM-DDTHH:MM:SS.sssZ: {text:?}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a time")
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
            to_text(at("0999-11-05T10:00:00.1Z")),
            "0999-11-05T10:00:00.100Z"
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
            "2026-12-01t12:00:00.123Z",
            "2026-12-01T12:00:00.123z",
            "2026-13-01T12:00:00.123Z",
            "",
        ] {
            assert!(from_text(text).is_err(), "{text}");
        }
    }
}
