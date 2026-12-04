//! `OxleafServiceProvider`: the one thing an app adds to switch Oxleaf on
//! (docs/spec/starter-hosting.md 3).

use std::sync::{Arc, OnceLock};

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::middleware::TrustHosts;

use crate::Oxleaf;
use crate::clock::{Clock, SystemClock};
use crate::schema::{SchemaDescription, SchemaErrors};
use crate::site::{HostResolver, SiteConfigErrors, SiteEnvironment, SiteRegistry};

/// The registration function of a site: `configure` in its `src/oxleaf.rs`.
type Configure = Box<dyn Fn(&mut Oxleaf) + Send + Sync>;

/// The Laravel Rust service provider of Oxleaf.
///
/// ```ignore
/// // src/app.rs
/// Application::configure()
///     .with_providers(|providers| providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure)))
/// ```
pub struct OxleafServiceProvider {
    /// `None` when the provider was handed a finished registration (the test kit).
    configure: Option<Configure>,
    /// What `configure` registered. It is filled once, in the first phase, and fixed afterwards.
    registration: OnceLock<Oxleaf>,
    /// What `OXLEAF_FIXTURE` asks for, read in the `config` phase (docs/spec/harness.md 7.3).
    #[cfg(feature = "testing")]
    fixture: OnceLock<FixtureSetting>,
    /// The registration of the fixture `OXLEAF_FIXTURE` names; it takes the place of the app's
    /// own.
    #[cfg(feature = "testing")]
    fixture_registration: OnceLock<Oxleaf>,
    /// What the environment says about the clock, read in the `config` phase.
    clock: OnceLock<ClockSetting>,
    /// The site variables, `OXLEAF_ADMIN_URL` and `APP_URL`, read in the `config` phase.
    site_environment: OnceLock<SiteEnvironment>,
    /// The schema description built from the registration, or why it does not build (boot
    /// check 2). Built once, in the `register` phase.
    schema: OnceLock<Result<Arc<SchemaDescription>, SchemaErrors>>,
    /// The sites built from the registration and the environment, or why they are invalid (boot
    /// check 3). Built once, in the `register` phase.
    sites: OnceLock<Result<Arc<SiteRegistry>, SiteConfigErrors>>,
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

/// What `OXLEAF_FIXTURE` asks for (docs/spec/harness.md 7.3). The variable is read only with the
/// cargo feature `testing` and test mode on.
#[cfg(feature = "testing")]
#[derive(Debug, Clone, PartialEq, Eq)]
enum FixtureSetting {
    /// Unset or empty, or test mode is off: the app's own registration.
    None,
    /// `ux` or `bench-10k`: the registration of `oxleaf::testing::ux::configure`.
    Ux,
    /// Anything else: the boot stops.
    Unknown(String),
}

#[cfg(feature = "testing")]
impl FixtureSetting {
    fn from_env(env: &Env) -> Self {
        if env.get::<String>("OXLEAF_TEST_MODE").as_deref() != Some("1") {
            return Self::None;
        }
        match env.get::<String>("OXLEAF_FIXTURE").as_deref() {
            None | Some("") => Self::None,
            Some("ux" | "bench-10k") => Self::Ux,
            Some(other) => Self::Unknown(other.to_owned()),
        }
    }
}

impl OxleafServiceProvider {
    /// The provider of a configured site. `configure` is the function of the app's `src/oxleaf.rs`.
    pub fn new(configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> Self {
        Self {
            configure: Some(Box::new(configure)),
            registration: OnceLock::new(),
            #[cfg(feature = "testing")]
            fixture: OnceLock::new(),
            #[cfg(feature = "testing")]
            fixture_registration: OnceLock::new(),
            clock: OnceLock::new(),
            site_environment: OnceLock::new(),
            schema: OnceLock::new(),
            sites: OnceLock::new(),
        }
    }

    /// The provider of a registration that has already run: the test kit runs `configure` once
    /// to learn the site handles before it creates the app, and hands the result over here, so
    /// `configure` still runs exactly once per app.
    #[cfg(feature = "testing")]
    pub(crate) fn with_registration(registration: Oxleaf) -> Self {
        Self {
            configure: None,
            registration: OnceLock::from(registration),
            fixture: OnceLock::new(),
            fixture_registration: OnceLock::new(),
            clock: OnceLock::new(),
            site_environment: OnceLock::new(),
            schema: OnceLock::new(),
            sites: OnceLock::new(),
        }
    }

    /// The app's registration: the fixture's when `OXLEAF_FIXTURE` names one, else what
    /// `configure` registered.
    fn registration(&self) -> &Oxleaf {
        #[cfg(feature = "testing")]
        if let Some(fixture) = self.fixture_registration.get() {
            return fixture;
        }
        self.own_registration()
    }

    /// What `configure` registered; the first call runs it.
    fn own_registration(&self) -> &Oxleaf {
        self.registration.get_or_init(|| {
            let mut oxleaf = Oxleaf::new();
            if let Some(configure) = &self.configure {
                configure(&mut oxleaf);
            }
            oxleaf
        })
    }
}

impl ServiceProvider for OxleafServiceProvider {
    fn config(&self, _config: &mut Config, env: &Env) {
        self.clock.get_or_init(|| ClockSetting::from_env(env));
        // `OXLEAF_FIXTURE=ux` replaces the registration with the UX fixture's. Of the app's own
        // `configure` only the delivery registration is kept (docs/spec/harness.md 7.3); Oxleaf
        // has none yet, so `configure` runs, once, and nothing of it is kept.
        #[cfg(feature = "testing")]
        if *self.fixture.get_or_init(|| FixtureSetting::from_env(env)) == FixtureSetting::Ux {
            let _own = self.own_registration();
            self.fixture_registration.get_or_init(|| {
                let mut fixture = Oxleaf::new();
                crate::testing::ux::configure(&mut fixture);
                fixture
            });
        }
        // The names of the site variables come from the registration, so `configure` runs here,
        // in the first phase: exactly once, and everything it registers is fixed afterwards.
        // The variables are read once, at boot (docs/spec/starter-hosting.md 8.2 rule 1).
        let registration = self.registration();
        self.site_environment
            .get_or_init(|| SiteEnvironment::read(registration, env));
    }

    fn register(&self, app: &mut Registrar) {
        let registration = self.registration();

        // The description, as a finished instance: built once, immutable afterwards, and
        // resolvable without waiting for a factory. When it does not build, `boot` stops with
        // the errors (check 2) and there is no description to register.
        let schema = self
            .schema
            .get_or_init(|| crate::schema::build_description(registration));
        if let Ok(description) = schema {
            app.instance_as::<SchemaDescription>(Arc::clone(description));
        }

        // The sites, as a finished instance too. They are validated now and reported by `boot`
        // (check 3); `tree.mixed_routability` needs the description.
        let sites = self.sites.get_or_init(|| {
            let environment = self.site_environment.get_or_init(SiteEnvironment::default);
            crate::site::build_registry(registration, environment, schema.as_deref().ok())
                .map(Arc::new)
        });
        if let Ok(registry) = sites {
            app.instance_as::<SiteRegistry>(Arc::clone(registry));
        }

        // `HostResolver` takes the place of the framework's trusted-hosts check
        // (docs/spec/multisite.md 3.1, FA-1): `replace` matches by type and keeps the position,
        // so it runs where `TrustHosts` ran, before routing and every session or cookie
        // middleware; then `TrustHosts` goes. The app adds nothing, and its own `trust_hosts`
        // changes nothing afterwards. When the sites are invalid the boot stops (check 3) and no
        // request runs.
        let middleware = app.middleware();
        if let Ok(registry) = sites {
            middleware.replace((TrustHosts::new(), HostResolver::new(Arc::clone(registry))));
        }
        middleware.remove::<TrustHosts>();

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
        app.instance_as::<dyn Clock>(Arc::clone(&clock));

        // The content tables (docs/spec/storage.md 3.10): `migrate` runs them with the app's own
        // migrations, in file name order.
        #[cfg(any(feature = "postgres", feature = "sqlite"))]
        app.migrations().add(migrations());

        // Exactly one `Arc<dyn Storage>` (docs/spec/storage.md 5.1, FA-8), built on first
        // resolution from the default connection. `boot` builds it, so handlers, commands and
        // jobs get the finished instance. Without a valid description or valid sites the boot
        // stops (checks 2 and 3) and there is no storage.
        #[cfg(any(feature = "postgres", feature = "sqlite"))]
        if let (Ok(schema), Ok(sites)) = (schema, sites) {
            let (schema, sites) = (Arc::clone(schema), Arc::clone(sites));
            app.singleton_as::<dyn crate::storage::Storage, _, _>(move |container| {
                let (schema, sites, clock) =
                    (Arc::clone(&schema), Arc::clone(&sites), Arc::clone(&clock));
                async move { open_storage(&container, schema, sites, clock).await }
            });
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        // Check 1: the environment variables parse.
        #[cfg(feature = "testing")]
        if self.clock.get() == Some(&ClockSetting::InvalidTestNow) {
            return Err(laravel::Error::msg(crate::clock::INVALID_TEST_NOW));
        }
        #[cfg(feature = "testing")]
        if let Some(FixtureSetting::Unknown(value)) = self.fixture.get() {
            return Err(laravel::Error::msg(format!(
                "oxleaf: unknown fixture \"{value}\""
            )));
        }

        // Check 2: the content model is valid. The error carries the typed `SchemaErrors`; its
        // message starts with `oxleaf: ` and holds one error per line.
        if let Some(Err(errors)) = self.schema.get() {
            return Err(laravel::Error::from(errors.clone()));
        }

        // Check 3: the sites, their hosts, prefixes and variables. The error carries the typed
        // `SiteConfigErrors`; its message starts with `oxleaf: ` and holds one `<code>: <text>`
        // line per error.
        if let Some(Err(errors)) = self.sites.get() {
            return Err(laravel::Error::from(errors.clone()));
        }

        // Check 4: the storage opens on the default connection: any driver other than Postgres
        // and SQLite stops the boot with `UnsupportedDatabase` (docs/spec/storage.md 5.1). No
        // connection is opened here (the database's version is checked on first use), so
        // `migrate` can run before the database exists. An app that defines no database
        // connection at all has no storage.
        #[cfg(any(feature = "postgres", feature = "sqlite"))]
        {
            let manager = app.resolve::<laravel::db::DatabaseManager>().await?;
            let name = manager.default_connection_name();
            if manager.connection_names().contains(&name) {
                app.resolve::<dyn crate::storage::Storage>().await?;
            }
        }
        #[cfg(not(any(feature = "postgres", feature = "sqlite")))]
        let _ = app;

        Ok(())
    }
}

// The content tables of `database/migrations` (docs/spec/storage.md 3.10), embedded when the crate
// compiles.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
laravel::db::migrations!(fn migrations = "database/migrations");

/// Builds the app's storage from its default database connection (docs/spec/storage.md 5.1).
#[cfg(any(feature = "postgres", feature = "sqlite"))]
async fn open_storage(
    container: &Container,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    clock: Arc<dyn Clock>,
) -> laravel::Result<Arc<dyn crate::storage::Storage>> {
    use crate::storage::StorageError;

    let manager = container.resolve::<laravel::db::DatabaseManager>().await?;
    let connection = match manager.default_connection() {
        Ok(connection) => connection,
        // A driver whose framework feature is off: name it as the configuration does.
        Err(error) => {
            let name = manager.default_connection_name();
            let driver = manager
                .configuration(&name)
                .ok()
                .and_then(|config| driver_of(&config.source));
            return Err(match driver {
                Some(driver) => storage_error(StorageError::UnsupportedDatabase { driver }),
                None => error,
            });
        }
    };
    crate::storage::open(connection, schema, sites, clock).map_err(storage_error)
}

/// The driver a database URL names: its scheme (`postgres`, `sqlite`, `mysql`, ...).
#[cfg(any(feature = "postgres", feature = "sqlite"))]
fn driver_of(source: &laravel::config::database::Source) -> Option<String> {
    match source {
        laravel::config::database::Source::Url(url) => url
            .split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase()),
        _ => None,
    }
}

/// A storage error that stops the boot, with Oxleaf's prefix.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
fn storage_error(error: crate::storage::StorageError) -> laravel::Error {
    laravel::Error::msg(format!("oxleaf: {error}"))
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

    /// One site group: an app without one does not boot (`site.no_groups`).
    fn one_site(oxleaf: &mut Oxleaf) {
        oxleaf.site_group("unit", |group| {
            group.site("unit-en", |site| site.locale("en"));
        });
    }

    /// The environment of an app with `one_site`: its site variable, then `envs`.
    fn environment(envs: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut environment = vec![(
            crate::site::url_variable("unit-en"),
            "http://localhost:8000".to_owned(),
        )];
        environment.extend(
            envs.iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned())),
        );
        environment
    }

    fn app(envs: &[(&str, &str)]) -> ApplicationBuilder {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs(environment(envs))
            .with_providers(|providers| {
                providers.add(OxleafServiceProvider::new(one_site));
            })
    }

    #[laravel::test]
    async fn configure_runs_once_per_app() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let app = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs(environment(&[]))
            .with_providers(move |providers| {
                providers.add(OxleafServiceProvider::new(move |oxleaf| {
                    counted.fetch_add(1, Ordering::SeqCst);
                    one_site(oxleaf);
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

    #[cfg(any(feature = "postgres", feature = "sqlite"))]
    #[laravel::test]
    async fn a_database_other_than_postgres_and_sqlite_stops_the_boot() {
        let app = app(&[
            ("DB_CONNECTION", "mysql"),
            ("DATABASE_URL", "mysql://oxleaf@127.0.0.1:1/app"),
        ])
        .create();

        let error = app.boot().await.expect_err("the boot stops");

        assert!(
            format!("{error:#}").contains("oxleaf: unsupported database mysql"),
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
