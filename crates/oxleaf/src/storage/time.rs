//! Times in storage (docs/spec/storage.md 2.2 rule 2): whole milliseconds, UTC. A time binds as
//! `laravel::db::Value::Timestamp`, a native `timestamptz` on Postgres and the framework's
//! timestamp text on SQLite, and decodes as a `Timestamp` on both.

use laravel::time::Timestamp;

/// A time truncated to whole milliseconds, as storage writes and binds it.
pub(crate) fn truncate(at: Timestamp) -> Timestamp {
    crate::clock::truncate_to_millis(at)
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
            truncate(at("2026-12-01T12:00:00.123456Z")),
            at("2026-12-01T12:00:00.123Z")
        );
        assert_eq!(
            truncate(at("2026-11-05T10:00:00.1239Z")),
            at("2026-11-05T10:00:00.123Z")
        );
        assert_eq!(
            truncate(at("0999-11-05T10:00:00.1Z")),
            at("0999-11-05T10:00:00.100Z")
        );
        assert_eq!(
            truncate(at("2026-12-01T12:00:00Z")),
            at("2026-12-01T12:00:00Z")
        );
    }
}
