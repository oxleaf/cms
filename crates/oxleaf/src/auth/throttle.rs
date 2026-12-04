//! Rate limits per key in `oxleaf_throttles` (docs/spec/editorial-access.md 11.4).
//!
//! A limit allows `max` hits within a window that starts at the first hit and lasts `window`, on
//! the app clock. Once a window holds `max` hits, the limit is exceeded until the window ends;
//! the next hit after that starts a new window. Times come from the caller (the app clock read
//! once per operation), so one operation sees one now.
//!
//! The functions run inside the operation's `Tx`: a hit and the operation's other writes commit
//! or roll back together.

use chrono::{DateTime, TimeDelta, Utc};

use super::store;
use crate::action::Error;
use crate::storage::Tx;

/// A rate limit: at most `max` hits within `window`, counted from the first hit of the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Limit {
    pub(crate) max: u32,
    pub(crate) window: TimeDelta,
}

/// Failed sign-ins, failed `session_reauth` and wrong current passwords in `ChangePassword`: 5
/// within 60 seconds, per email (11.4).
pub(crate) const SIGN_IN: Limit = Limit {
    max: 5,
    window: TimeDelta::seconds(60),
};

/// Password reset mails: 3 within 60 minutes, per email (11.4).
pub(crate) const FORGOT: Limit = Limit {
    max: 3,
    window: TimeDelta::minutes(60),
};

/// The throttle key of the sign-in limit: `sign_in:{email_key}`.
pub(crate) fn sign_in_key(email_key: &str) -> String {
    format!("sign_in:{email_key}")
}

/// The throttle key of the reset mail limit: `forgot:{email_key}`.
pub(crate) fn forgot_key(email_key: &str) -> String {
    format!("forgot:{email_key}")
}

/// `Some(seconds left in the window, rounded up)` when the window of `key` already holds
/// `limit.max` hits at `now`; `None` while the limit allows another. A window ends at its start
/// plus `limit.window`; a start after `now` (the test clock moved back) still counts as the
/// current window.
pub(crate) async fn exceeded(
    tx: &mut Tx,
    key: &str,
    limit: Limit,
    now: DateTime<Utc>,
) -> Result<Option<u32>, Error> {
    Ok(store::throttle(tx, key)
        .await?
        .and_then(|row| retry_after(row, limit, now)))
}

/// Counts one hit for `key` at `now`: in the current window, or as the first of a new one when
/// there is none or it ended.
pub(crate) async fn hit(
    tx: &mut Tx,
    key: &str,
    limit: Limit,
    now: DateTime<Utc>,
) -> Result<(), Error> {
    match store::throttle(tx, key).await? {
        None => store::insert_throttle(tx, key, now).await,
        Some(row) if now < row.window_started_at + limit.window => {
            store::count_throttle(tx, key).await
        }
        Some(_) => store::restart_throttle(tx, key, now).await,
    }
}

/// Removes the row of `key`: its count starts again from nothing.
pub(crate) async fn clear(tx: &mut Tx, key: &str) -> Result<(), Error> {
    store::delete_throttle(tx, key).await
}

/// The seconds until the window of `row` ends, rounded up, when it is full at `now`.
fn retry_after(row: store::ThrottleRecord, limit: Limit, now: DateTime<Utc>) -> Option<u32> {
    let ends = row.window_started_at + limit.window;
    if row.count < limit.max || now >= ends {
        return None;
    }
    let millis = (ends - now).num_milliseconds();
    let seconds = millis.div_euclid(1000) + i64::from(millis.rem_euclid(1000) != 0);
    Some(u32::try_from(seconds).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().expect("an RFC 3339 time")
    }

    fn row(start: &str, count: u32) -> store::ThrottleRecord {
        store::ThrottleRecord {
            window_started_at: at(start),
            count,
        }
    }

    #[test]
    fn a_full_window_tells_the_seconds_left_rounded_up() {
        let full = row("2026-12-01T12:00:00Z", 5);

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
    fn a_window_with_room_left_allows_another_hit() {
        assert_eq!(
            retry_after(
                row("2026-12-01T12:00:00Z", 4),
                SIGN_IN,
                at("2026-12-01T12:00:10Z")
            ),
            None
        );
        assert_eq!(sign_in_key("ada@oxleaf.test"), "sign_in:ada@oxleaf.test");
    }

    #[test]
    fn the_reset_mail_limit_allows_three_within_an_hour() {
        let full = row("2026-12-01T12:00:00Z", 3);

        assert_eq!(
            retry_after(
                row("2026-12-01T12:00:00Z", 2),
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
