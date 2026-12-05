//! `OxleafServiceProvider`: the one thing an app adds to switch Oxleaf on
//! (docs/spec/starter-hosting.md 3), and the environment it reads ([`environment`], 8.1, 8.2).

mod environment;

use std::sync::{Arc, OnceLock};

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::cookie::EncryptCookies;
use laravel::foundation::ServiceProvider;
use laravel::http::middleware::TrustHosts;

use crate::Oxleaf;
use crate::action::{ActionRegistry, ReadEntry};
use crate::auth::guard::GuardRecord;
use crate::auth::{RoleErrors, Roles};
use crate::clock::{Clock, SystemClock};
use crate::schema::{SchemaDescription, SchemaErrors};
use crate::site::{HostResolver, SiteConfigErrors, SiteEnvironment, SiteRegistry};

use self::environment::EnvError;
pub use self::environment::{
    AssetsDisk, ENVIRONMENT, EnvScope, EnvVar, OxleafConfig, unknown_variables,
};

/// The name of the scheduled task that runs `SchedulerRunner::run` (docs/spec/editorial-access.md
/// 6.5).
const SCHEDULER_TASK: &str = "oxleaf:scheduler";

/// The registration function of a site: `configure` in its `src/oxleaf.rs`.
type Configure = Box<dyn Fn(&mut Oxleaf) + Send + Sync>;

/// The Laravel Rust service provider of Oxleaf.
///
/// ```ignore
/// // src/app.rs
/// Application::configure()
///     .with_providers(|providers| providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure)))
///     .with_auth(|auth, _| oxleaf::auth::register_guard(auth))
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
    /// The parsed environment, or the variables whose values it does not accept (boot check 1).
    /// Read once, in the `config` phase (docs/spec/starter-hosting.md 8.2).
    environment: OnceLock<Result<OxleafConfig, Vec<EnvError>>>,
    /// The `OXLEAF_` variables that are neither in the catalogue nor a registered site's, which
    /// the boot reports with one warning line each (8.2 rule 5).
    unknown_variables: OnceLock<Vec<String>>,
    /// What the generated commands read from the environment (docs/spec/actions.md 11.3): the
    /// agent token of `OXLEAF_TOKEN`. Read once, in the `config` phase.
    cli_environment: OnceLock<crate::cli::CliEnvironment>,
    /// The schema description built from the registration, or why it does not build (boot
    /// check 2). Built once, in the `register` phase.
    schema: OnceLock<Result<Arc<SchemaDescription>, SchemaErrors>>,
    /// The sites built from the registration and the environment, or why they are invalid (boot
    /// check 3). Built once, in the `register` phase.
    sites: OnceLock<Result<Arc<SiteRegistry>, SiteConfigErrors>>,
    /// The roles built from the registration, or why they are invalid (boot check 4). Built
    /// once, in the `register` phase.
    roles: OnceLock<Result<Arc<Roles>, RoleErrors>>,
    /// Whether the app called `oxleaf::auth::register_guard` while it was built (boot check 5).
    guard: GuardRecord,
    /// The action registry built from Oxleaf's actions and the registration's, or why it does not
    /// build (docs/spec/actions.md 3.2). Built once, in the `register` phase.
    actions: OnceLock<Result<Arc<ActionRegistry>, String>>,
    /// The entries of the read registry (actions.md 8.1), or why one does not build.
    reads: OnceLock<Result<Vec<ReadEntry>, String>>,
    /// The test kit's event observers: its capture of `TestApp::events` and its listeners.
    #[cfg(feature = "testing")]
    observers: Vec<crate::action::Observer>,
    /// The seed the test kit loaded into the app's database (docs/spec/harness.md 5.9).
    #[cfg(feature = "testing")]
    seed: Option<crate::testing::Fixture>,
    /// What a test-mode reset empties outside the container: the test kit's captured events.
    #[cfg(feature = "testing")]
    reset_hooks: Vec<crate::testing::mode::ResetHook>,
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
        if env.get::<String>(environment::TEST_MODE).as_deref() != Some("1") {
            return Self::System;
        }
        let test_now = environment::value(env, environment::TEST_NOW);
        match crate::clock::test_clock_start(test_now.as_deref()) {
            Ok(start) => Self::Test(start),
            Err(_) => Self::InvalidTestNow,
        }
    }

    #[cfg(not(feature = "testing"))]
    fn from_env(_env: &Env) -> Self {
        Self::System
    }

    /// Whether test mode is on: the cargo feature `testing` and `OXLEAF_TEST_MODE=1`.
    #[cfg(feature = "testing")]
    fn test_mode(self) -> bool {
        self != Self::System
    }

    /// Whether test mode is on: never without the cargo feature `testing`.
    #[cfg(not(feature = "testing"))]
    #[allow(
        clippy::unused_self,
        reason = "the same signature as with the feature `testing`"
    )]
    fn test_mode(self) -> bool {
        false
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
        if env.get::<String>(environment::TEST_MODE).as_deref() != Some("1") {
            return Self::None;
        }
        match environment::value(env, environment::FIXTURE).as_deref() {
            None => Self::None,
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
            environment: OnceLock::new(),
            unknown_variables: OnceLock::new(),
            cli_environment: OnceLock::new(),
            schema: OnceLock::new(),
            sites: OnceLock::new(),
            roles: OnceLock::new(),
            guard: GuardRecord::default(),
            actions: OnceLock::new(),
            reads: OnceLock::new(),
            #[cfg(feature = "testing")]
            observers: Vec::new(),
            #[cfg(feature = "testing")]
            seed: None,
            #[cfg(feature = "testing")]
            reset_hooks: Vec::new(),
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
            environment: OnceLock::new(),
            unknown_variables: OnceLock::new(),
            cli_environment: OnceLock::new(),
            schema: OnceLock::new(),
            sites: OnceLock::new(),
            roles: OnceLock::new(),
            guard: GuardRecord::default(),
            actions: OnceLock::new(),
            reads: OnceLock::new(),
            observers: Vec::new(),
            seed: None,
            reset_hooks: Vec::new(),
        }
    }

    /// Adds an observer that sees every event the app's dispatcher emits, whatever its type: the
    /// test kit's capture and listeners (docs/spec/harness.md 4.2, 4.3).
    #[cfg(feature = "testing")]
    pub(crate) fn observe(mut self, observer: crate::action::Observer) -> Self {
        self.observers.push(observer);
        self
    }

    /// Records the seed the test kit loaded into the app's database: the seed test mode serves
    /// (docs/spec/harness.md 5.2, 5.9).
    #[cfg(feature = "testing")]
    pub(crate) fn seeded(mut self, seed: Option<crate::testing::Fixture>) -> Self {
        self.seed = seed;
        self
    }

    /// Adds something a test-mode reset empties outside the container (docs/spec/harness.md 5.2
    /// rule 4): the test kit's captured events.
    #[cfg(feature = "testing")]
    pub(crate) fn on_reset(mut self, hook: crate::testing::mode::ResetHook) -> Self {
        self.reset_hooks.push(hook);
        self
    }

    /// The seed test mode serves: the test kit's, else the one `OXLEAF_FIXTURE` names.
    #[cfg(feature = "testing")]
    fn served_seed(&self) -> Option<crate::testing::Fixture> {
        self.seed.or(match self.fixture.get() {
            Some(FixtureSetting::Ux) => Some(crate::testing::Fixture::Ux),
            _ => None,
        })
    }

    /// Whether test mode is on: the cargo feature `testing` and `OXLEAF_TEST_MODE=1`, as the
    /// `config` phase read it.
    #[cfg(feature = "testing")]
    fn test_mode(&self) -> bool {
        self.clock.get().is_some_and(|clock| clock.test_mode())
    }

    /// Test mode is off without the cargo feature `testing`.
    #[cfg(not(feature = "testing"))]
    #[allow(
        clippy::unused_self,
        reason = "the same signature as with the feature `testing`"
    )]
    fn test_mode(&self) -> bool {
        false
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
    fn config(&self, config: &mut Config, env: &Env) {
        let clock = *self.clock.get_or_init(|| ClockSetting::from_env(env));
        // In test mode the app's default mailer is the test kit's mailbox, whatever `MAIL_MAILER`
        // says: every mail is captured and none leaves the process (docs/spec/harness.md 5.7).
        #[cfg(feature = "testing")]
        if clock.test_mode() {
            crate::testing::mail::configure(config);
        }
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
        let sites = self
            .site_environment
            .get_or_init(|| SiteEnvironment::read(registration, env));
        let parsed = self.environment.get_or_init(|| {
            OxleafConfig::read(
                env,
                &config.app.base_path,
                sites.admin_origin(),
                clock.test_mode(),
            )
        });
        if let Ok(parsed) = parsed {
            config.set(parsed.clone());
        }
        self.unknown_variables
            .get_or_init(|| unknown_in(env, registration));
        self.cli_environment
            .get_or_init(|| crate::cli::CliEnvironment {
                token: environment::value(env, environment::TOKEN),
            });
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

        // The roles, as a finished instance too, validated now and reported by `boot` (check 4).
        let roles = self
            .roles
            .get_or_init(|| crate::auth::validate_roles(&registration.roles).map(Arc::new));
        if let Ok(roles) = roles {
            app.instance_as::<Roles>(Arc::clone(roles));
        }

        // The guard (check 5): the app's `with_auth` callback runs after this phase, on this
        // thread, and `register_guard` marks this app's record. The framework collects route
        // files after every registration callback of the app, so the record closes there.
        self.guard.open();
        app.routing().routes(|_router| crate::auth::guard::close());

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

        // The session cookie `oxleaf_session` passes the `web` group's cookie encryption
        // unchanged, so the `Set-Cookie` value of `sign_in` reaches the browser as it is and the
        // plain value comes back ("Framework assumptions to verify" #3). `replace` keeps the
        // position of `EncryptCookies`; an app that replaces it later drops the exemption, and
        // the cookie is then encrypted on the wire but still reads back unchanged in handlers.
        middleware.replace(EncryptCookies::except([crate::auth::session::COOKIE]));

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

        // The parsed environment (docs/spec/starter-hosting.md 8.2), as a finished instance.
        // When a value is refused, `boot` stops with check 1 and there is none.
        if let Some(Ok(parsed)) = self.environment.get() {
            app.instance(parsed.clone());
        }

        // The rate-limit counters of `/mcp` (docs/spec/actions.md 12.9): in memory, one set per
        // app, which a test-mode reset empties (docs/spec/harness.md 5.2 rule 4).
        #[cfg(all(feature = "mcp", any(feature = "postgres", feature = "sqlite")))]
        let mcp_limiter = Arc::new(crate::mcp::RateLimiter::default());

        // The mailbox of test mode and the transport of its mailer (docs/spec/harness.md 5.7),
        // one per app, so two apps in one process capture separately; the fault registry, the
        // held queue jobs and the test-mode endpoints (section 5). What a reset empties outside
        // the container: the test kit's captured events, and the rate-limit counters of `/mcp`.
        #[cfg(feature = "testing")]
        if self.test_mode() {
            crate::testing::mail::register(app);
            #[cfg_attr(
                not(feature = "mcp"),
                allow(unused_mut, reason = "only the feature `mcp` adds a reset hook")
            )]
            let mut hooks = self.reset_hooks.clone();
            #[cfg(feature = "mcp")]
            {
                let limiter = Arc::clone(&mcp_limiter);
                hooks.push(Arc::new(move || limiter.clear()));
            }
            crate::testing::mode::register(app, self.served_seed(), clock.now(), hooks);
        }

        // The action registry (docs/spec/actions.md 3.2): Oxleaf's actions, then the ones the
        // registration added, checked and sorted once; `boot` reports why it does not build. The
        // entries of the read registry (8.1) are built once too.
        let actions = self.actions.get_or_init(|| {
            #[cfg_attr(
                not(feature = "testing"),
                allow(
                    unused_mut,
                    reason = "only the feature `testing` registers further actions"
                )
            )]
            let mut entries = crate::action::catalogue_actions();
            #[cfg(feature = "testing")]
            entries.extend(registration.actions.iter().map(|entry| entry()));
            ActionRegistry::build(entries).map(Arc::new)
        });
        if let Ok(registry) = actions {
            app.instance_as::<ActionRegistry>(Arc::clone(registry));
        }
        let reads = self
            .reads
            .get_or_init(|| crate::action::catalogue_reads().into_iter().collect());
        // The commands (docs/spec/actions.md 11): one generated command per registry entry with
        // `meta.cli`, and the `oxleaf:` commands of the other owners.
        crate::cli::register(
            app,
            actions.as_deref().ok(),
            reads.as_deref().ok(),
            self.cli_environment.get().cloned().unwrap_or_default(),
        );
        // The write log keeps entries only in test mode (actions.md 10 rule 5); the emitter
        // carries the test kit's observers.
        app.instance_as::<crate::action::WriteLog>(Arc::new(crate::action::WriteLog::new(
            self.test_mode(),
        )));
        #[cfg(feature = "testing")]
        let observers = self.observers.clone();
        #[cfg(not(feature = "testing"))]
        let observers = Vec::new();
        app.instance_as::<crate::action::Emitter>(Arc::new(crate::action::Emitter::new(observers)));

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
            // The transactions carry the roles for the auth module's writes; with invalid roles
            // the boot stops (check 4) before anything writes.
            let roles = roles.as_ref().map_or_else(|_| Arc::default(), Arc::clone);
            {
                let (schema, sites, clock, roles) = (
                    Arc::clone(&schema),
                    Arc::clone(&sites),
                    Arc::clone(&clock),
                    Arc::clone(&roles),
                );
                app.singleton_as::<dyn crate::storage::Storage, _, _>(move |container| {
                    let (schema, sites, clock, roles) = (
                        Arc::clone(&schema),
                        Arc::clone(&sites),
                        Arc::clone(&clock),
                        Arc::clone(&roles),
                    );
                    async move { open_storage(&container, schema, sites, clock, roles).await }
                });
            }
            // The audit log (docs/spec/editorial-access.md 14.2): one `AuditLog`, which appends
            // inside the caller's transaction and reads committed state outside any transaction.
            {
                let (schema, sites, clock, roles) = (
                    Arc::clone(&schema),
                    Arc::clone(&sites),
                    Arc::clone(&clock),
                    Arc::clone(&roles),
                );
                app.singleton::<crate::audit::AuditLog, _, _>(move |container| {
                    let (schema, sites, clock, roles) = (
                        Arc::clone(&schema),
                        Arc::clone(&sites),
                        Arc::clone(&clock),
                        Arc::clone(&roles),
                    );
                    async move { open_audit_log(&container, schema, sites, clock, roles).await }
                });
            }
            // Permission evaluation (docs/spec/editorial-access.md 12.11): one `Access`, which
            // reads committed state on the same default connection outside any transaction.
            {
                let (schema, sites, clock, roles) = (
                    Arc::clone(&schema),
                    Arc::clone(&sites),
                    Arc::clone(&clock),
                    Arc::clone(&roles),
                );
                app.singleton::<crate::auth::Access, _, _>(move |container| {
                    let (schema, sites, clock, roles) = (
                        Arc::clone(&schema),
                        Arc::clone(&sites),
                        Arc::clone(&clock),
                        Arc::clone(&roles),
                    );
                    async move { open_access(&container, schema, sites, clock, roles).await }
                });
            }
            // What actions and reads run with (docs/spec/actions.md 3.3, 8.1): the services
            // above, then the dispatcher over the action registry and the read registry. Without
            // a valid registry the boot stops and there is neither.
            // The scheduler runner (docs/spec/editorial-access.md 6.5) with Oxleaf's jobs, and the
            // scheduled task that runs it every minute on one runner ("Framework assumptions to
            // verify" #1: the framework's scheduler runs a package's task, and `on_one_runner`
            // keeps it to one runner when the instances share a cache store with locks).
            {
                let clock = Arc::clone(&clock);
                app.singleton::<crate::editorial::SchedulerRunner, _, _>(move |container| {
                    let clock = Arc::clone(&clock);
                    async move {
                        let storage = container.resolve::<dyn crate::storage::Storage>().await?;
                        let mut runner = crate::editorial::SchedulerRunner::new(clock);
                        runner.add_fixed(Box::new(crate::auth::prune::AuthPrune::new(storage)));
                        Ok(runner)
                    }
                });
            }
            app.schedule()
                .call(
                    |runner: laravel::container::Inject<crate::editorial::SchedulerRunner>| async move {
                        runner.run().await;
                    },
                )
                .name(SCHEDULER_TASK)
                .every_minute()
                .on_one_runner();
            app.singleton::<crate::action::Runtime, _, _>(move |container| {
                let (schema, sites, clock, roles) = (
                    Arc::clone(&schema),
                    Arc::clone(&sites),
                    Arc::clone(&clock),
                    Arc::clone(&roles),
                );
                async move { open_runtime(&container, schema, sites, clock, roles).await }
            });
            if let (Ok(registry), Ok(reads)) = (actions, reads) {
                let registry = Arc::clone(registry);
                app.singleton::<crate::action::Dispatcher, _, _>(move |container| {
                    let registry = Arc::clone(&registry);
                    async move {
                        Ok(crate::action::Dispatcher::new(
                            registry,
                            container.resolve::<crate::action::Runtime>().await?,
                            container.resolve::<crate::action::Emitter>().await?,
                            container.resolve::<crate::action::WriteLog>().await?,
                        ))
                    }
                });
                let reads = reads.clone();
                app.singleton::<crate::action::ReadRegistry, _, _>(move |container| {
                    let reads = reads.clone();
                    async move {
                        Ok(crate::action::ReadRegistry::new(
                            reads,
                            container.resolve::<crate::action::Runtime>().await?,
                        ))
                    }
                });
                // The MCP server over the registries and the dispatcher (docs/spec/actions.md
                // 12): the route `/mcp` and its streamable HTTP service, and the command
                // `oxleaf:mcp`, only with the cargo feature `mcp` (rule 3). Its limits come from
                // the parsed environment; when a value is refused, `boot` stops with check 1 and
                // nothing is served.
                #[cfg(feature = "mcp")]
                if let Some(Ok(config)) = self.environment.get() {
                    crate::mcp::register(app, config, mcp_limiter);
                }
            }
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        // Check 1: the environment variables parse (docs/spec/starter-hosting.md 8.2). Every
        // refused value is one line `oxleaf: <NAME> <reason>`.
        let errors = self.environment_errors();
        if !errors.is_empty() {
            return Err(laravel::Error::msg(environment::boot_message(&errors)));
        }
        // One warning line per unknown `OXLEAF_` variable (8.2 rule 5), and the one of test mode
        // (docs/spec/harness.md 5.1 rule 5). None in a process that runs `oxleaf:mcp` with a log
        // channel on standard output: the command refuses to start, and standard output stays
        // empty (docs/spec/actions.md 12.11 rule 4).
        #[cfg(feature = "mcp")]
        let quiet = crate::mcp::refuses_to_start(app.config());
        #[cfg(not(feature = "mcp"))]
        let quiet = false;
        if !quiet {
            for name in self.unknown_variables.get().into_iter().flatten() {
                tracing::warn!(target: "oxleaf", "{}", environment::unknown_warning(name));
            }
            #[cfg(feature = "testing")]
            if self.test_mode() {
                crate::testing::endpoints::warn();
            }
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

        // Check 4: the roles (docs/spec/editorial-access.md 12.1). The error carries the typed
        // `RoleErrors`; its message starts with `oxleaf: ` and holds one error per line.
        if let Some(Err(errors)) = self.roles.get() {
            return Err(laravel::Error::from(errors.clone()));
        }

        // Check 5: the app called `oxleaf::auth::register_guard` from its `with_auth`.
        if !self.guard.registered() {
            return Err(laravel::Error::msg(GUARD_MISSING));
        }

        // The registries (docs/spec/actions.md 3.2, 8.1): two actions share a struct name or a
        // wire name (`duplicate action wire name: <wire_name>`), or an entry does not fit the
        // naming rule, the audit codes or the input rules of section 5.
        if let Some(Err(problem)) = self.actions.get() {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }
        if let Some(Err(problem)) = self.reads.get() {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }
        // An input field named like a common flag of the generated commands
        // (docs/spec/actions.md 11.2 rule 3).
        if let (Some(Ok(actions)), Some(Ok(reads))) = (self.actions.get(), self.reads.get())
            && let Some(problem) = crate::cli::flag_collision(actions, reads)
        {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }

        // Check 6: the storage opens on the default connection: any driver other than Postgres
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
                // Built now, so handlers and tests get the finished instances.
                app.resolve::<crate::auth::Access>().await?;
                app.resolve::<crate::audit::AuditLog>().await?;
                app.resolve::<crate::action::Dispatcher>().await?;
                app.resolve::<crate::action::ReadRegistry>().await?;
                app.resolve::<crate::editorial::SchedulerRunner>().await?;
                // The one streamable HTTP service of `/mcp`, built at boot.
                #[cfg(feature = "mcp")]
                app.resolve::<crate::mcp::McpHttp>().await?;
            }
        }
        #[cfg(not(any(feature = "postgres", feature = "sqlite")))]
        let _ = app;

        Ok(())
    }
}

impl OxleafServiceProvider {
    /// The errors of boot check 1, in the order of the catalogue: the values the configuration
    /// refused, then `OXLEAF_TEST_NOW` and `OXLEAF_FIXTURE` of test mode.
    fn environment_errors(&self) -> Vec<String> {
        #[cfg_attr(
            not(feature = "testing"),
            allow(unused_mut, reason = "only test mode adds errors of its own")
        )]
        let mut errors: Vec<String> = match self.environment.get() {
            Some(Err(refused)) => refused.iter().map(ToString::to_string).collect(),
            _ => Vec::new(),
        };
        #[cfg(feature = "testing")]
        if self.clock.get() == Some(&ClockSetting::InvalidTestNow) {
            errors.push(crate::clock::INVALID_TEST_NOW.to_owned());
        }
        #[cfg(feature = "testing")]
        if let Some(FixtureSetting::Unknown(value)) = self.fixture.get() {
            errors.push(format!("oxleaf: unknown fixture \"{value}\""));
        }
        errors
    }
}

/// The `OXLEAF_` variables of `env` that are neither in the catalogue nor the variable of a site
/// the registration declares (docs/spec/starter-hosting.md 8.2 rule 5). The test kit's own
/// variables, which its process holds, are no app's.
fn unknown_in(env: &Env, registration: &Oxleaf) -> Vec<String> {
    let handles: Vec<&str> = registration
        .site_groups()
        .iter()
        .flat_map(|group| group.sites())
        .map(crate::site::SiteBuilder::handle)
        .collect();
    let names = environment::oxleaf_names(env).into_iter();
    #[cfg(feature = "testing")]
    let names = names.filter(|name| !crate::testing::KIT_VARIABLES.contains(&name.as_str()));
    unknown_variables(names, &handles)
}

/// The boot error of check 5 (docs/spec/editorial-access.md 11.2 rule 4).
const GUARD_MISSING: &str = "oxleaf: the guard `oxleaf` is not registered: call oxleaf::auth::register_guard in the app's `with_auth`: \
     `.with_auth(|auth, _| oxleaf::auth::register_guard(auth))`";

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
    roles: Arc<Roles>,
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
    crate::storage::open_with_roles(connection, schema, sites, clock, roles).map_err(storage_error)
}

/// Builds the app's permission evaluation over its default database connection
/// (docs/spec/editorial-access.md 12.11), after its storage.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
async fn open_access(
    container: &Container,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    clock: Arc<dyn Clock>,
    roles: Arc<Roles>,
) -> laravel::Result<crate::auth::Access> {
    container.resolve::<dyn crate::storage::Storage>().await?;
    let manager = container.resolve::<laravel::db::DatabaseManager>().await?;
    let connection = manager.default_connection()?;
    let reader = crate::storage::Reader::open(connection, schema, sites, clock, roles)
        .map_err(storage_error)?;
    Ok(crate::auth::Access::new(reader))
}

/// Builds the app's audit log over its default database connection
/// (docs/spec/editorial-access.md 14.2), after its storage.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
async fn open_audit_log(
    container: &Container,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    clock: Arc<dyn Clock>,
    roles: Arc<Roles>,
) -> laravel::Result<crate::audit::AuditLog> {
    container.resolve::<dyn crate::storage::Storage>().await?;
    let manager = container.resolve::<laravel::db::DatabaseManager>().await?;
    let connection = manager.default_connection()?;
    let reader = crate::storage::Reader::open(connection, schema, sites, clock, roles)
        .map_err(storage_error)?;
    Ok(crate::audit::open(reader))
}

/// Builds what actions and reads run with (docs/spec/actions.md 3.3, 8.1): the app's storage,
/// permission evaluation, audit log and clock, and a reader of committed state on its default
/// connection.
#[cfg(any(feature = "postgres", feature = "sqlite"))]
async fn open_runtime(
    container: &Container,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    clock: Arc<dyn Clock>,
    roles: Arc<Roles>,
) -> laravel::Result<crate::action::Runtime> {
    let storage = container.resolve::<dyn crate::storage::Storage>().await?;
    let access = container.resolve::<crate::auth::Access>().await?;
    let audit = container.resolve::<crate::audit::AuditLog>().await?;
    let manager = container.resolve::<laravel::db::DatabaseManager>().await?;
    let connection = manager.default_connection()?;
    let reader = crate::storage::Reader::open(
        connection,
        Arc::clone(&schema),
        Arc::clone(&sites),
        Arc::clone(&clock),
        roles,
    )
    .map_err(storage_error)?;
    Ok(crate::action::Runtime {
        storage,
        access,
        audit,
        schema,
        sites,
        clock,
        reader,
    })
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

    /// One site group, because an app without one does not boot (`site.no_groups`), and the
    /// default role `admin` of the test schemas, because one role must hold `users.manage`.
    fn one_site(oxleaf: &mut Oxleaf) {
        oxleaf.site_group("unit", |group| {
            group.site("unit-en", |site| site.locale("en"));
        });
        oxleaf.role(crate::auth::Role::test_admin());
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
            .with_auth(|auth, _| crate::auth::register_guard(auth))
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
            .with_auth(|auth, _| crate::auth::register_guard(auth))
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

    /// An app with `one_site` and whatever `roles` registers, without the guard wiring.
    fn unguarded(roles: fn(&mut Oxleaf)) -> ApplicationBuilder {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs(environment(&[]))
            .with_providers(move |providers| {
                providers.add(OxleafServiceProvider::new(move |oxleaf| {
                    oxleaf.site_group("unit", |group| {
                        group.site("unit-en", |site| site.locale("en"));
                    });
                    roles(oxleaf);
                }));
            })
    }

    #[laravel::test]
    async fn invalid_roles_stop_the_boot_at_check_4_before_check_5() {
        let app = unguarded(|oxleaf| {
            oxleaf.role(crate::auth::Role::new("Viewer"));
        })
        .create();

        let error = format!("{:#}", app.boot().await.expect_err("the boot stops"));

        assert!(error.contains("oxleaf: the roles are invalid:"), "{error}");
        assert!(error.contains("invalid role handle \"Viewer\""), "{error}");
        assert!(error.contains("no role holds users.manage"), "{error}");
        assert!(!error.contains("register_guard"), "{error}");
    }

    #[laravel::test]
    async fn an_app_without_the_guard_stops_at_check_5() {
        let app = unguarded(|oxleaf| {
            oxleaf.role(crate::auth::Role::test_admin());
        })
        .create();

        let error = format!("{:#}", app.boot().await.expect_err("the boot stops"));

        assert!(
            error.contains("oxleaf: the guard `oxleaf` is not registered"),
            "{error}"
        );
        assert!(error.contains("oxleaf::auth::register_guard"), "{error}");
    }

    #[laravel::test]
    async fn the_guard_record_belongs_to_the_app_that_called_register_guard() {
        // Two apps built before either boots, booted in the other order: only the one whose
        // `with_auth` called `register_guard` passes check 5.
        let with_guard = app(&[]).create();
        let without_guard = unguarded(|oxleaf| {
            oxleaf.role(crate::auth::Role::test_admin());
        })
        .create();
        // An app without Oxleaf that calls `register_guard`, built after both, marks neither.
        let _foreign = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_auth(|auth, _| crate::auth::register_guard(auth))
            .create();

        let without_guard = without_guard.boot().await;
        let with_guard = with_guard.boot().await;

        with_guard.expect("the app that called register_guard boots");
        let error = format!("{:#}", without_guard.expect_err("the other app stops"));
        assert!(error.contains("oxleaf::auth::register_guard"), "{error}");
    }

    /// The session cookie passes the `web` group's cookie encryption unchanged both ways ("Framework
    /// assumptions to verify" #3): the value a handler sets reaches the client as it was written,
    /// next to the framework's own cookies, and the plain value the client sends back reads back
    /// in a handler. Another cookie is still encrypted.
    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn the_session_cookie_passes_the_cookie_encryption_unchanged() {
        use laravel::axum::body::Body;
        use laravel::http::{Request, Response};
        use tower_service::Service as _;

        const SET: &str = "oxleaf_session=fixtureSessionTokenFixtureSessionTokenFixtu; Path=/admin; \
                           Max-Age=604800; HttpOnly; Secure; SameSite=Lax";
        let app = app(&[(
            "APP_KEY",
            "base64:b3hsZWFmLWZpeGVkLXRlc3Qta2V5LTAxMjM0NTY3ODk=",
        )])
        .with_routing(|routing, _| {
            routing.web(|router| {
                router.get("/admin/set", |_request: Request| async {
                    // `with_header` replaces every `Set-Cookie` the response holds so far;
                    // `with_cookie` adds one.
                    Response::new("set")
                        .with_header("set-cookie", SET)
                        .with_cookie(("other", "plain"))
                });
                router.get("/admin/read", |request: Request| async move {
                    Response::new(request.cookie("oxleaf_session").unwrap_or_default())
                });
            });
        })
        .create();
        app.boot().await.expect("the app boots");

        let send = async |path: &str, cookie: Option<&str>| {
            let mut request = laravel::axum::http::Request::builder()
                .uri(format!("http://localhost:8000{path}"))
                .header("host", "localhost:8000")
                .body(Body::empty())
                .expect("a request");
            if let Some(cookie) = cookie {
                request
                    .headers_mut()
                    .insert("cookie", cookie.parse().expect("a header value"));
            }
            let response = match app.clone().into_router().call(request).await {
                Ok(response) => response,
                Err(never) => match never {},
            };
            let cookies: Vec<String> = response
                .headers()
                .get_all("set-cookie")
                .iter()
                .map(|value| value.to_str().expect("visible ASCII").to_owned())
                .collect();
            let body = laravel::axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("a body");
            (cookies, String::from_utf8_lossy(&body).into_owned())
        };

        let (cookies, _) = send("/admin/set", None).await;
        assert!(cookies.iter().any(|cookie| cookie == SET), "{cookies:?}");
        // The framework's session cookie is set beside it; another cookie is encrypted.
        assert!(
            cookies
                .iter()
                .any(|cookie| cookie.starts_with("laravel_session=")),
            "{cookies:?}"
        );
        assert!(
            cookies
                .iter()
                .any(|cookie| cookie.starts_with("other=") && !cookie.starts_with("other=plain")),
            "{cookies:?}"
        );

        let (_, body) = send(
            "/admin/read",
            Some("oxleaf_session=fixtureSessionTokenFixtureSessionTokenFixtu"),
        )
        .await;
        assert_eq!(body, "fixtureSessionTokenFixtureSessionTokenFixtu");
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
