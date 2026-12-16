//! Rate limits per key in `oxleaf_throttles`.
//!
//! A limit allows `max` attempts within a window that starts at the first attempt and lasts
//! `window`, on the app clock. Every attempt is counted before it is checked: [`attempt`] counts it
//! with one atomic statement that commits at once on a connection of its own, the default
//! connection's `outside_transaction()` handle, so that a caller's rollback never erases a counted
//! attempt. On SQLite a caller's transaction already holds the only write lock, so the attempt
//! is refused before checking the password. On Postgres a count can wait up to 5 seconds for
//! another transaction to release the key.
//! An attempt over the limit is refused without a check, and still counts, but never extends the
//! window; the first attempt after the window ended starts a new one. A success clears the key with
//! [`clear`], inside the transaction that records the success. Times come from the caller (the app
//! clock read once per operation), so one operation sees one now.
//!
//! The framework's rate limiter is a token bucket in the default cache store (memory unless
//! configured), which would let more attempts through and forget them on a deploy, so the lockout
//! keeps its own durable, shared fixed window.

use laravel::db::{Connection, Driver};
use laravel::time::{SignedDuration, Timestamp};

use super::store;
use crate::action::{Error, ErrorData, ErrorKind};
use crate::storage::{Exec, Reader, Tx};

/// A rate limit: at most `max` attempts within `window`, counted from the first attempt of the
/// window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Limit {
    pub(crate) max: u32,
    pub(crate) window: SignedDuration,
}

/// Sign-in attempts (`sign_in`, `session_reauth` and the current-password check of
/// `ChangePassword`): 5 within 60 seconds, per email, cleared by a success.
pub(crate) const SIGN_IN: Limit = Limit {
    max: 5,
    window: SignedDuration::from_secs(60),
};

/// Password reset requests, whether or not they send a mail: 3 within 60 minutes, per email.
pub(crate) const FORGOT: Limit = Limit {
    max: 3,
    window: SignedDuration::from_mins(60),
};

/// The throttle key of the sign-in limit: `sign_in:{email_key}`.
pub(crate) fn sign_in_key(email_key: &str) -> String {
    format!("sign_in:{email_key}")
}

/// The throttle key of the reset mail limit: `forgot:{email_key}`.
pub(crate) fn forgot_key(email_key: &str) -> String {
    format!("forgot:{email_key}")
}

/// What [`attempt`] found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Attempt {
    /// The attempt is within the limit: check it.
    Allowed,
    /// The window already held `max` attempts: refuse this one without a check, for the seconds
    /// left in the window, rounded up.
    Limited { retry_after_seconds: u32 },
}

/// SQLite starts a writable transaction with `BEGIN IMMEDIATE`. Waiting on another connection
/// for our own transaction to release the write lock can only time out.
pub(crate) fn connection(reader: &Reader) -> Result<Connection, Error> {
    let connection = reader.connection();
    if connection.driver() == Driver::Sqlite && connection.in_transaction() {
        return Err(not_counted("the caller holds SQLite's write lock"));
    }
    Ok(connection.clone().outside_transaction())
}

/// Counts one attempt for `key` at `now` on the throttle's [`connection`], where it commits at
/// once, and tells whether the attempt is within `limit`. Concurrent attempts each get a count of
/// their own, so no more than `limit.max` of them are allowed within a window. On SQLite it takes
/// its turn with storage's transactions. On Postgres a caller's transaction that cleared the
/// same key blocks the count until the lock timeout (`Reader::commit_apart`).
///
/// # Errors
///
/// `Unavailable` when the attempt cannot be counted and committed: the caller refuses the attempt
/// before any check. The cause is reported, not returned.
pub(crate) async fn attempt(
    reader: &Reader,
    key: &str,
    limit: Limit,
    now: Timestamp,
) -> Result<Attempt, Error> {
    let connection = connection(reader)?;
    let counted = reader.commit_apart(&connection, async |exec: &mut Exec<'_>| {
        store::count_attempt(exec, key, now, now - limit.window).await
    });
    let row = counted
        .await
        .map_err(|error: Error| not_counted(&error.message))?;
    Ok(match retry_after(row, limit, now) {
        None => Attempt::Allowed,
        Some(retry_after_seconds) => Attempt::Limited {
            retry_after_seconds,
        },
    })
}

/// The error of an attempt that could not be counted, whatever the cause: `Unavailable`, which
/// refuses the attempt. The cause is reported, not returned.
pub(crate) fn not_counted(cause: &str) -> Error {
    laravel::report(laravel::Error::msg(format!(
        "oxleaf: an attempt could not be counted: {cause}"
    )));
    Error::new(
        ErrorKind::Unavailable,
        "The attempt could not be counted; try again.",
        ErrorData::None,
    )
}

/// Removes the row of `key`: its count starts again from nothing.
pub(crate) async fn clear(tx: &mut Tx, key: &str) -> Result<(), Error> {
    store::delete_throttle(tx, key).await
}

/// The seconds until the window of `row` ends, rounded up, when `row` counts more than
/// `limit.max` attempts at `now`. A window that started after `now` (the test clock moved back)
/// is still the current one.
fn retry_after(row: store::ThrottleRecord, limit: Limit, now: Timestamp) -> Option<u32> {
    let ends = row.window_started_at + limit.window;
    if row.count <= limit.max || now >= ends {
        return None;
    }
    let millis = ends.duration_since(now).as_millis();
    let seconds = millis.div_euclid(1000) + i128::from(millis.rem_euclid(1000) != 0);
    Some(u32::try_from(seconds).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("an RFC 3339 time")
    }

    fn row(start: &str, count: u32) -> store::ThrottleRecord {
        store::ThrottleRecord {
            window_started_at: at(start),
            count,
        }
    }

    #[test]
    fn an_attempt_over_the_limit_tells_the_seconds_left_rounded_up() {
        let full = row("2026-12-01T12:00:00Z", 6);

        assert_eq!(
            retry_after(full, SIGN_IN, at("2026-12-01T12:00:00Z")),
            Some(60)
        );
        assert_eq!(
            retry_after(full, SIGN_IN, at("2026-12-01T12:00:00.500Z")),
            Some(60)
        );
        assert_eq!(
            retry_after(full, SIGN_IN, at("2026-12-01T12:00:01Z")),
            Some(59)
        );
        assert_eq!(
            retry_after(full, SIGN_IN, at("2026-12-01T12:00:59.999Z")),
            Some(1)
        );
        // The window ends 60 seconds after its first hit.
        assert_eq!(retry_after(full, SIGN_IN, at("2026-12-01T12:01:00Z")), None);
        // A window that started later than now (the clock moved back) is still current.
        assert_eq!(
            retry_after(full, SIGN_IN, at("2026-12-01T11:59:30Z")),
            Some(90)
        );
    }

    #[test]
    fn the_attempts_up_to_the_limit_are_allowed() {
        for count in 1..=5 {
            assert_eq!(
                retry_after(
                    row("2026-12-01T12:00:00Z", count),
                    SIGN_IN,
                    at("2026-12-01T12:00:10Z")
                ),
                None,
                "attempt {count}"
            );
        }
        assert_eq!(sign_in_key("ada@oxleaf.test"), "sign_in:ada@oxleaf.test");
    }

    #[test]
    fn the_reset_mail_limit_allows_three_within_an_hour() {
        let full = row("2026-12-01T12:00:00Z", 4);

        assert_eq!(
            retry_after(
                row("2026-12-01T12:00:00Z", 3),
                FORGOT,
                at("2026-12-01T12:30:00Z")
            ),
            None
        );
        assert_eq!(
            retry_after(full, FORGOT, at("2026-12-01T12:59:59Z")),
            Some(1)
        );
        assert_eq!(retry_after(full, FORGOT, at("2026-12-01T13:00:00Z")), None);
        assert_eq!(forgot_key("eddie@oxleaf.test"), "forgot:eddie@oxleaf.test");
    }
}
