//! The app clock (docs/spec/harness.md 4.1).
//!
//! [`OxleafServiceProvider`](crate::OxleafServiceProvider) registers exactly one `Arc<dyn Clock>`
//! in the app's container, and every Oxleaf module gets the time from it. Outside test mode it
//! is the [`SystemClock`], which reads the framework clock; in test mode (cargo feature `testing`
//! and `OXLEAF_TEST_MODE=1`) it is a `TestClock`.
//!
//! Every value a clock returns is truncated to whole milliseconds, so a time survives the round
//! trip through both databases unchanged. Time may move backwards in test mode: nothing in
//! Oxleaf may assume that it only grows.
//!
//! This file and `testing/bench.rs` are the only ones under `crates/oxleaf/src` that read the
//! wall clock or the framework clock.

use std::task::Poll;

use laravel::time::{RoundMode, Timestamp, TimestampRound, Unit};

/// The source of the current time for one app.
pub trait Clock: Send + Sync {
    /// The current time, truncated to whole milliseconds.
    fn now(&self) -> Timestamp;
}

/// The system clock, read through the framework. Used unless test mode is on.
///
/// Inside an app context it returns `laravel::now()`, so a test that moves the framework clock
/// with `Application::travel` moves Oxleaf's time too; outside one, the system time.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let now = if laravel::context::Context::current().is_some() {
            laravel::now().timestamp()
        } else {
            Timestamp::now()
        };
        truncate_to_millis(now)
    }
}

/// The current time of the running app, from the container's `Arc<dyn Clock>`.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`), and in
/// an app that did not add `OxleafServiceProvider`.
#[track_caller]
pub fn now() -> Timestamp {
    // The provider registers the clock as a finished instance, never through a factory, so the
    // container hands it out on the first poll and this function can stay synchronous.
    match crate::install::poll_once(laravel::resolve::<dyn Clock>()) {
        Poll::Ready(Ok(clock)) => clock.now(),
        Poll::Ready(Err(error)) => {
            panic!(
                "oxleaf::clock::now() found no app clock; add OxleafServiceProvider to the app: {error}"
            )
        }
        Poll::Pending => {
            panic!(
                "oxleaf::clock::now() needs the app clock registered as an instance, not through a factory"
            )
        }
    }
}

/// Drops everything below a millisecond, towards the past (also before 1970).
pub(crate) fn truncate_to_millis(at: Timestamp) -> Timestamp {
    floor(at, Unit::Millisecond)
}

/// The time at the start of its `unit` (a second, a millisecond), towards the past.
pub(crate) fn floor(at: Timestamp, unit: Unit) -> Timestamp {
    // Rounding down to a unit of a second or less stays inside the range of a timestamp.
    at.round(TimestampRound::new().smallest(unit).mode(RoundMode::Floor))
        .unwrap_or(at)
}

/// Where a `TestClock` starts when `OXLEAF_TEST_NOW` is not set: the now of the fixtures.
#[cfg(feature = "testing")]
pub const FIXTURE_NOW: &str = "2026-12-01T12:00:00Z";

/// Why `OXLEAF_TEST_NOW` is refused when it cannot be parsed: the reason of the framework's
/// environment error (docs/spec/harness.md 4.1 rule 4).
#[cfg(feature = "testing")]
const INVALID_TEST_NOW: &str = "it isn't an RFC 3339 UTC time";

/// The clock of test mode (cargo feature `testing`). It stands still until it is moved.
///
/// It moves only Oxleaf's time. The test kit's handle (`TestApp::clock()`) moves the framework
/// clock with it; the handle lives in the kit because the container holds this clock, and a clock
/// that held the `Application` would keep the app alive.
#[cfg(feature = "testing")]
#[derive(Debug)]
pub struct TestClock {
    at: std::sync::Mutex<Timestamp>,
}

#[cfg(feature = "testing")]
impl TestClock {
    /// A clock that stands at `at`.
    pub fn new(at: Timestamp) -> TestClock {
        TestClock {
            at: std::sync::Mutex::new(at),
        }
    }

    /// Moves the clock to `at`, forwards or backwards.
    pub fn set(&self, at: Timestamp) {
        *self.lock() = at;
    }

    /// Moves the clock forwards by `by`.
    ///
    /// # Panics
    ///
    /// Panics when the result is a time a `Timestamp` cannot hold.
    pub fn advance(&self, by: std::time::Duration) {
        let mut at = self.lock();
        *at = at
            .checked_add(by)
            .expect("TestClock::advance moved the clock out of range");
    }

    /// The time the clock stands at, with what is below a millisecond.
    pub(crate) fn exact(&self) -> Timestamp {
        *self.lock()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Timestamp> {
        // The guarded value is one plain time, so a poisoned lock still holds a usable one.
        self.at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(feature = "testing")]
impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        truncate_to_millis(*self.lock())
    }
}

/// Where the test clock starts when `OXLEAF_TEST_NOW` is `value`: an RFC 3339 time with the `Z`
/// suffix, in whole milliseconds.
///
/// # Errors
///
/// Returns the reason `it isn't an RFC 3339 UTC time` when the value is not such a time.
#[cfg(feature = "testing")]
pub(crate) fn test_clock_start(value: &str) -> Result<Timestamp, &'static str> {
    if !value.ends_with('Z') {
        return Err(INVALID_TEST_NOW);
    }
    crate::time::parse(value)
        .map(truncate_to_millis)
        .map_err(|_| INVALID_TEST_NOW)
}

/// [`FIXTURE_NOW`] as a time: where the test clock starts when `OXLEAF_TEST_NOW` is not set.
#[cfg(feature = "testing")]
pub(crate) fn fixture_now() -> Timestamp {
    test_clock_start(FIXTURE_NOW).expect("FIXTURE_NOW is an RFC 3339 UTC time")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a valid time")
    }

    #[test]
    fn truncation_drops_what_is_below_a_millisecond() {
        assert_eq!(
            truncate_to_millis(at("2027-01-05T08:30:00.123456Z")),
            at("2027-01-05T08:30:00.123Z")
        );
        assert_eq!(
            truncate_to_millis(at("2027-01-05T08:30:00.999999999Z")),
            at("2027-01-05T08:30:00.999Z")
        );
        assert_eq!(
            truncate_to_millis(at("2027-01-05T08:30:00Z")),
            at("2027-01-05T08:30:00Z")
        );
    }

    #[test]
    fn truncation_rounds_towards_the_past_before_1970() {
        assert_eq!(
            truncate_to_millis(at("1969-12-31T23:59:59.999900Z")),
            at("1969-12-31T23:59:59.999Z")
        );
        assert_eq!(
            floor(at("1960-01-01T00:00:00.5Z"), Unit::Second),
            at("1960-01-01T00:00:00Z")
        );
    }

    #[test]
    fn the_system_clock_returns_whole_milliseconds_near_the_wall_clock() {
        let before = Timestamp::now();
        let now = SystemClock.now();
        let after = Timestamp::now();

        assert_eq!(now.subsec_nanosecond() % 1_000_000, 0);
        // Truncation can move the value up to a millisecond before `before`.
        assert!(now >= truncate_to_millis(before));
        assert!(now <= after);
    }

    #[cfg(feature = "testing")]
    mod test_clock {
        use std::time::Duration;

        use super::super::*;
        use super::at;

        #[test]
        fn it_stands_still_until_it_is_moved() {
            let clock = TestClock::new(at(FIXTURE_NOW));

            assert_eq!(clock.now(), at("2026-12-01T12:00:00Z"));
            std::thread::sleep(Duration::from_millis(5));
            assert_eq!(clock.now(), at("2026-12-01T12:00:00Z"));

            clock.advance(Duration::from_secs(90));
            assert_eq!(clock.now(), at("2026-12-01T12:01:30Z"));
        }

        #[test]
        fn set_may_move_it_backwards() {
            let clock = TestClock::new(at(FIXTURE_NOW));

            clock.set(at("2020-02-29T00:00:00Z"));

            assert_eq!(clock.now(), at("2020-02-29T00:00:00Z"));
        }

        #[test]
        fn it_returns_whole_milliseconds_and_keeps_smaller_steps() {
            let clock = TestClock::new(at("2027-01-05T08:30:00.123456Z"));
            assert_eq!(clock.now(), at("2027-01-05T08:30:00.123Z"));

            // Two steps of 600 microseconds add up to more than one millisecond.
            clock.advance(Duration::from_micros(600));
            clock.advance(Duration::from_micros(600));
            assert_eq!(clock.now(), at("2027-01-05T08:30:00.124Z"));

            clock.set(at("2027-01-05T08:30:00.000999Z"));
            assert_eq!(clock.now(), at("2027-01-05T08:30:00Z"));
        }

        #[test]
        fn the_start_is_the_fixture_now_unless_a_time_is_given() {
            assert_eq!(fixture_now(), at("2026-12-01T12:00:00Z"));
            assert_eq!(
                test_clock_start("2027-01-05T08:30:00.123456Z"),
                Ok(at("2027-01-05T08:30:00.123Z"))
            );
        }

        #[test]
        fn a_start_that_is_not_an_rfc_3339_utc_time_is_refused() {
            for value in [
                "yesterday",
                "",
                "2027-01-05",
                "2027-01-05T08:30:00",
                "2027-01-05T08:30:00+01:00",
                "2027-01-05T08:30:00+00:00",
                "2027-13-05T08:30:00Z",
                "2027-01-05T08:30Z",
                "2027-01-05T08:30:00+01",
                "2027-01-05T08:30:00+01:00[Europe/Amsterdam]",
                "20270105T083000Z",
                "2027-01-05 08:30:00Z",
            ] {
                assert_eq!(
                    test_clock_start(value),
                    Err("it isn't an RFC 3339 UTC time"),
                    "{value:?}"
                );
            }
        }
    }
}
