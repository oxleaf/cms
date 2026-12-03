//! `OxleafServiceProvider`: the one thing an app adds to switch Oxleaf on
//! (docs/spec/starter-hosting.md 3).

use std::sync::{Arc, OnceLock};

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::Oxleaf;
use crate::clock::{Clock, SystemClock};

/// The Laravel Rust service provider of Oxleaf.
///
/// ```ignore
/// // src/app.rs
/// Application::configure()
///     .with_providers(|providers| providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure)))
/// ```
pub struct OxleafServiceProvider {
    configure: Box<dyn Fn(&mut Oxleaf) + Send + Sync>,
    /// What `configure` registered. It is filled once and fixed afterwards.
    registration: OnceLock<Oxleaf>,
    /// What the environment says about the clock, read in the `config` phase.
    clock: OnceLock<ClockSetting>,
}

/// Which clock the app gets (docs/spec/harness.md 4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClockSetting {
    /// The wall clock: test mode is off.
    System,
    /// Test mode: a `TestClock` that starts at this time.
    #[cfg(feature = "testing")]
    Test(chrono::DateTime<chrono::Utc>),
    /// Test mode with an `OXLEAF_TEST_NOW` that is no RFC 3339 UTC time: the boot stops.
    #[cfg(feature = "testing")]
    InvalidTestNow,
}

impl ClockSetting {
    #[cfg(feature = "testing")]
    fn from_env(env: &Env) -> Self {
        // Test mode needs the cargo feature `testing` and `OXLEAF_TEST_MODE=1`; anything else is off.
        if env.get::<String>("OXLEAF_TEST_MODE").as_deref() != Some("1") {
            return Self::System;
        }
        let test_now = env.get::<String>("OXLEAF_TEST_NOW");
        match crate::clock::test_clock_start(test_now.as_deref()) {
            Ok(start) => Self::Test(start),
            Err(_) => Self::InvalidTestNow,
        }
    }

    #[cfg(not(feature = "testing"))]
    fn from_env(_env: &Env) -> Self {
        Self::System
    }
}

impl OxleafServiceProvider {
    /// The provider of a configured site. `configure` is the function of the app's `src/oxleaf.rs`.
    pub fn new(configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> Self {
        Self {
            configure: Box::new(configure),
            registration: OnceLock::new(),
            clock: OnceLock::new(),
        }
    }
}

impl ServiceProvider for OxleafServiceProvider {
    fn config(&self, _config: &mut Config, env: &Env) {
        self.clock.get_or_init(|| ClockSetting::from_env(env));
    }

    fn register(&self, app: &mut Registrar) {
        // `configure` runs exactly once; everything it registers is fixed afterwards.
        self.registration.get_or_init(|| {
            let mut oxleaf = Oxleaf::new();
            (self.configure)(&mut oxleaf);
            oxleaf
        });

        // Exactly one `Arc<dyn Clock>`, registered as a finished instance so that
        // `oxleaf::clock::now()` can read it without waiting for a factory.
        let clock: Arc<dyn Clock> = match self.clock.get().copied().unwrap_or(ClockSetting::System)
        {
            ClockSetting::System => Arc::new(SystemClock),
            #[cfg(feature = "testing")]
            ClockSetting::Test(start) => test_clock(app, start),
            // The boot stops with the message; until then the clock stands at the fixtures' now.
            #[cfg(feature = "testing")]
            ClockSetting::InvalidTestNow => test_clock(
                app,
                crate::clock::test_clock_start(None).expect("FIXTURE_NOW is an RFC 3339 UTC time"),
            ),
        };
        app.instance_as::<dyn Clock>(clock);
    }

    async fn boot(&self, _app: &Container) -> laravel::Result<()> {
        #[cfg(feature = "testing")]
        if self.clock.get() == Some(&ClockSetting::InvalidTestNow) {
            return Err(laravel::Error::msg(crate::clock::INVALID_TEST_NOW));
        }

        Ok(())
    }
}

/// Registers the test clock under its own type too, so that the test kit and the test-mode
/// endpoints can move the same clock that `Arc<dyn Clock>` reads.
#[cfg(feature = "testing")]
fn test_clock(app: &mut Registrar, start: chrono::DateTime<chrono::Utc>) -> Arc<dyn Clock> {
    let clock = Arc::new(crate::clock::TestClock::new(start));
    app.instance_as::<crate::clock::TestClock>(Arc::clone(&clock));
    clock
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use chrono::{DateTime, Utc};
    use laravel::Application;
    use laravel::foundation::ApplicationBuilder;

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("a valid time")
            .with_timezone(&Utc)
    }

    fn app(envs: &[(&str, &str)]) -> ApplicationBuilder {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs(envs.iter().copied())
            .with_providers(|providers| {
                providers.add(OxleafServiceProvider::new(|_| {}));
            })
    }

    #[laravel::test]
    async fn configure_runs_once_per_app() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let app = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_providers(move |providers| {
                providers.add(OxleafServiceProvider::new(move |_| {
                    counted.fetch_add(1, Ordering::SeqCst);
                }));
            })
            .create();

        app.boot().await.expect("the app boots");
        app.scope(async || crate::clock::now()).await;
        app.scope(async || crate::clock::now()).await;

        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[laravel::test]
    async fn the_system_clock_is_registered_outside_test_mode() {
        let app = app(&[]).create();

        let before = SystemClock.now();
        let now = app.scope(async || crate::clock::now()).await;
        let resolved = app.resolve::<dyn Clock>().await.now();

        assert!(now >= before, "{now} is before {before}");
        assert!(resolved >= now, "{resolved} is before {now}");
    }

    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn test_mode_registers_one_test_clock_under_both_types() {
        use crate::clock::TestClock;

        let app = app(&[("OXLEAF_TEST_MODE", "1")]).create();

        assert_eq!(
            app.scope(async || crate::clock::now()).await,
            at("2026-12-01T12:00:00Z")
        );

        app.resolve::<TestClock>()
            .await
            .advance(std::time::Duration::from_secs(90));

        assert_eq!(
            app.scope(async || crate::clock::now()).await,
            at("2026-12-01T12:01:30Z")
        );
        assert_eq!(
            app.resolve::<dyn Clock>().await.now(),
            at("2026-12-01T12:01:30Z")
        );
    }

    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn two_apps_in_one_process_have_their_own_clocks() {
        let first = app(&[("OXLEAF_TEST_MODE", "1")]).create();
        let second = app(&[
            ("OXLEAF_TEST_MODE", "1"),
            ("OXLEAF_TEST_NOW", "2027-01-05T08:30:00.123456Z"),
        ])
        .create();

        assert_eq!(
            first.scope(async || crate::clock::now()).await,
            at("2026-12-01T12:00:00Z")
        );
        assert_eq!(
            second.scope(async || crate::clock::now()).await,
            at("2027-01-05T08:30:00.123Z")
        );
    }

    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn test_mode_is_off_unless_the_variable_is_1() {
        for value in ["0", "true", "yes", ""] {
            let app = app(&[
                ("OXLEAF_TEST_MODE", value),
                ("OXLEAF_TEST_NOW", "2001-01-01T00:00:00Z"),
            ])
            .create();

            // The wall clock, not the start time the variable names.
            let now = app.scope(async || crate::clock::now()).await;

            assert!(
                now > at("2026-01-01T00:00:00Z"),
                "OXLEAF_TEST_MODE={value:?} gave {now}"
            );
        }
    }

    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn an_unparsable_test_now_stops_the_boot() {
        let app = app(&[("OXLEAF_TEST_MODE", "1"), ("OXLEAF_TEST_NOW", "yesterday")]).create();

        let error = app.boot().await.expect_err("the boot stops");

        assert!(
            format!("{error:#}").contains("oxleaf: OXLEAF_TEST_NOW is not an RFC 3339 UTC time"),
            "{error:#}"
        );
    }

    #[cfg(not(feature = "testing"))]
    #[laravel::test]
    async fn without_the_testing_feature_test_mode_does_not_exist() {
        let app = app(&[("OXLEAF_TEST_MODE", "1"), ("OXLEAF_TEST_NOW", "yesterday")]).create();

        app.boot().await.expect("the app boots");
        let now = app.scope(async || crate::clock::now()).await;

        assert!(now > at("2026-01-01T00:00:00Z"), "{now}");
    }
}
