//! `OxleafServiceProvider`: the one thing an app adds to switch Oxleaf on, and the environment it
//! reads ([`ENVIRONMENT`]).

mod command;
mod environment;
mod plan;

use std::future::Future;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, Waker};

use laravel::config::filesystems::{DiskConfig, LocalDisk};
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::middleware::TrustHosts;
use laravel::http::{IntoResponse as _, Json, Response};

use crate::Oxleaf;
use crate::action::{ActionRegistry, ReadEntry};
use crate::auth::{RoleErrors, Roles};
use crate::clock::{Clock, SystemClock};
use crate::schema::{SchemaDescription, SchemaErrors};
use crate::site::{HostResolver, SiteConfigErrors, SiteEnvironment, SiteRegistry};

#[cfg(feature = "testing")]
pub(crate) use self::environment::TestModeConfig;
pub use self::environment::{ENVIRONMENT, EnvScope, EnvVar, OxleafConfig, unknown_variables};

/// The storage disk of the assets.
pub(crate) const ASSET_DISK: &str = crate::asset::AssetStore::DISK;

/// Where the app serves the files of the default local asset disk.
const ASSET_MOUNT: &str = "/storage/oxleaf-assets";

/// The registration function of a site: `configure` in its `src/oxleaf.rs`.
type Configure = Box<dyn Fn(&mut Oxleaf) + Send + Sync>;

/// The Laravel Rust service provider of Oxleaf.
///
/// ```ignore
/// // src/app.rs
/// Application::configure()
///     .with_providers(|providers| providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure)))
/// ```
///
/// # Boot checks
///
/// The start stops at the first check that fails. Each of Oxleaf's own messages starts with
/// `oxleaf: ` and holds every error of its check, one per line. The numbers are stable:
///
/// - Check 1: the `OXLEAF_` variables parse. The framework runs it with every configuration section
///   when the application is built, and stops with its own environment error.
/// - Check 2: the content model is valid, the IDs of the content migrations included.
/// - Check 3: the sites, their hosts, prefixes and variables are valid.
/// - Check 4: the roles are valid.
/// - Check 6: the default database connection is Postgres or SQLite and keeps at least
///   milliseconds.
/// - Check 7: the storage disk `oxleaf-assets` is configured and has a public URL, and the asset
///   settings are valid. Only the disk configuration is read; no disk is resolved.
/// - Check 8: the renderer and its delivery options are registered without error (one renderer,
///   valid layout leaves, extensions of routable content types), and a registered renderer's own
///   validation of the pages passes.
/// - Check 9: with the cargo feature `mcp` and `OXLEAF_MCP_RATE_LIMIT` above 0, the default cache
///   store keeps values.
///
/// The registered extensions (their namespaces and keys) are checked between checks 3 and 4; the
/// action registry and the generated commands between checks 4 and 6.
pub struct OxleafServiceProvider {
    /// The provider of `installer()`: it registers `oxleaf:install` and nothing else.
    installer: bool,
    /// `None` when the provider was handed a finished registration (the test kit).
    configure: Option<Configure>,
    /// What `configure` registered. It is filled once, in the first phase, and fixed afterwards.
    registration: OnceLock<Oxleaf>,
    /// The site variables, `OXLEAF_ADMIN_URL` and `APP_URL`, read in the `config` phase.
    site_environment: OnceLock<SiteEnvironment>,
    /// The `OXLEAF_` variables that are neither in the catalogue nor a registered site's, which the
    /// boot reports with one warning line each.
    unknown_variables: OnceLock<Vec<String>>,
    /// What the generated commands read from the environment: the agent token of `OXLEAF_TOKEN`.
    /// Read once, in the `config` phase.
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
    /// The registered extensions, or the first problem of their namespaces and keys. Built once,
    /// in the `register` phase.
    extensions: OnceLock<Result<Arc<crate::action::Extensions>, String>>,
    /// The action registry built from Oxleaf's actions and the registration's, or why it does not
    /// build. Built once, in the `register` phase.
    actions: OnceLock<Result<Arc<ActionRegistry>, String>>,
    /// The entries of the read registry, or why one does not build.
    reads: OnceLock<Result<Vec<ReadEntry>, String>>,
    /// The admin's resource descriptions, checked against the registries; `None` while a registry
    /// does not build.
    resources: OnceLock<Option<Result<Arc<crate::admin::Descriptions>, String>>>,
    /// The asset settings built from the registration, or every rule they break (boot check 7).
    /// Built once, in the `register` phase.
    assets: OnceLock<Result<Arc<crate::asset::AssetSettings>, crate::asset::AssetSettingsError>>,
    /// The disk the provider added as the default asset disk, and whether `OXLEAF_ASSETS_LOCAL_ROOT`
    /// was set: what the production warning compares the final configuration with. `None` when
    /// the configuration already had a disk of that name.
    default_disk: OnceLock<Option<(LocalDisk, bool)>>,
    /// What the test kit hands over, and the registration `OXLEAF_FIXTURE` switches to.
    #[cfg(feature = "testing")]
    kit: crate::testing::mode::Kit,
}

impl OxleafServiceProvider {
    /// The provider of a configured site. `configure` is the function of the app's `src/oxleaf.rs`.
    pub fn new(configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> Self {
        Self::of(Some(Box::new(configure)), OnceLock::new())
    }

    /// The provider of an app that has not run `oxleaf:install` yet: it registers the command
    /// `oxleaf:install` and nothing else. The app has no other `oxleaf:` command, no Oxleaf route,
    /// middleware, migration or scheduled task, and runs no boot check; in every other respect it
    /// behaves as if Oxleaf were not installed.
    ///
    /// ```ignore
    /// // src/app.rs, before `cargo run -- oxleaf:install`
    /// Application::configure()
    ///     .with_providers(|providers| providers.add(oxleaf::OxleafServiceProvider::installer()))
    /// ```
    ///
    /// The command replaces this line with `OxleafServiceProvider::new(crate::oxleaf::configure)`.
    #[must_use]
    pub fn installer() -> Self {
        Self {
            installer: true,
            ..Self::of(None, OnceLock::new())
        }
    }

    /// The provider of a registration that has already run: the test kit runs `configure` once
    /// to learn the site handles before it creates the app, and hands the result over here, so
    /// `configure` still runs exactly once per app.
    #[cfg(feature = "testing")]
    pub(crate) fn with_registration(registration: Oxleaf) -> Self {
        Self::of(None, OnceLock::from(registration))
    }

    fn of(configure: Option<Configure>, registration: OnceLock<Oxleaf>) -> Self {
        Self {
            installer: false,
            configure,
            registration,
            site_environment: OnceLock::new(),
            unknown_variables: OnceLock::new(),
            cli_environment: OnceLock::new(),
            schema: OnceLock::new(),
            sites: OnceLock::new(),
            roles: OnceLock::new(),
            extensions: OnceLock::new(),
            actions: OnceLock::new(),
            reads: OnceLock::new(),
            resources: OnceLock::new(),
            assets: OnceLock::new(),
            default_disk: OnceLock::new(),
            #[cfg(feature = "testing")]
            kit: crate::testing::mode::Kit::default(),
        }
    }

    /// Adds an observer that sees every event the app's dispatcher emits, whatever its type: the
    /// test kit's capture and listeners.
    #[cfg(feature = "testing")]
    pub(crate) fn observe(mut self, observer: crate::action::Observer) -> Self {
        self.kit.observers.push(observer);
        self
    }

    /// Records the seed the test kit loaded into the app's database: the seed test mode serves.
    #[cfg(feature = "testing")]
    pub(crate) fn seeded(mut self, seed: Option<crate::testing::Fixture>) -> Self {
        self.kit.seed = seed;
        self
    }

    /// The admin bundle the app serves instead of the embedded one: the test kit's empty or
    /// hand-made bundles.
    #[cfg(feature = "testing")]
    pub(crate) fn admin_bundle(mut self, bundle: crate::admin::AdminBundle) -> Self {
        self.kit.admin_bundle = Some(bundle);
        self
    }

    /// Adds something a test-mode reset empties outside the container: the test kit's captured
    /// events.
    #[cfg(feature = "testing")]
    pub(crate) fn on_reset(mut self, hook: crate::testing::mode::ResetHook) -> Self {
        self.kit.reset_hooks.push(hook);
        self
    }

    /// The app's registration: the fixture's when `OXLEAF_FIXTURE` names one, else what
    /// `configure` registered.
    fn registration(&self) -> &Oxleaf {
        #[cfg(feature = "testing")]
        if let Some(fixture) = self.kit.fixture_registration.get() {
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
        if self.installer {
            return;
        }
        // `OxleafConfig`, the section of Oxleaf's variables, and with the cargo feature `testing`
        // test mode's own section: the framework validates them with every other section when the
        // application is built (boot check 1).
        config.discover(env!("CARGO_CRATE_NAME"), env);
        // Test mode's `config` hook: the mailbox becomes the default mailer, and
        // `OXLEAF_FIXTURE=ux`, `ux-follow` or `bench-10k` replaces the registration with the UX
        // fixture's (with following for `ux-follow`). Of the
        // app's own `configure`, which runs once, the delivery registration and the extension
        // registration are kept: the renderer and its options, the extensions and the navigation.
        #[cfg(feature = "testing")]
        if let Some(fixture) = crate::testing::mode::configure(config) {
            let own = self.own_registration();
            self.kit.fixture_registration.get_or_init(|| {
                let mut registration = Oxleaf::new();
                fixture.configure(&mut registration);
                registration.delivery = own.delivery.clone();
                registration.strings = own
                    .strings
                    .as_ref()
                    .map(crate::site::strings::StringFiles::for_fixture);
                registration.extensions = own.extensions.clone();
                registration.navigation = own.navigation.clone();
                registration
            });
        }
        // The names of the site variables come from the registration, so `configure` runs here, in
        // the first phase: exactly once, and everything it registers is fixed afterwards. The
        // variables are read once, at boot.
        let registration = self.registration();
        self.site_environment
            .get_or_init(|| SiteEnvironment::read(registration, env));
        self.unknown_variables
            .get_or_init(|| unknown_in(env, registration));
        self.cli_environment
            .get_or_init(|| crate::cli::CliEnvironment {
                token: environment::value(env, environment::TOKEN),
            });
        let added = add_default_asset_disk(config).map(|disk| {
            (
                disk,
                environment::value(env, environment::ASSETS_LOCAL_ROOT).is_some(),
            )
        });
        self.default_disk.get_or_init(|| added);
    }

    fn register(&self, app: &mut Registrar) {
        if self.installer {
            app.commands().add::<command::InstallCommand>();
            return;
        }
        let registration = self.registration();

        // The services that are `#[singleton]` functions in their modules: permission evaluation,
        // the audit log, the content migrations, the write log, the runtime, the dispatcher, the
        // read registry, the scheduler runner and the MCP service.
        app.discover(env!("CARGO_CRATE_NAME"));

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

        // The registered content migrations, ascending by ID, as a finished instance that needs no
        // storage: the commands that only describe the schema read it without a database. Their
        // IDs are checked with the content model (check 2).
        app.instance(crate::migrate::RegisteredMigrations::new(
            &registration.migrations,
        ));

        // The asset settings, as a finished instance, validated now and reported by `boot`
        // (check 7). Invalid settings leave the defaults in their place, so the services that read
        // them resolve until the boot stops.
        let assets = self.assets.get_or_init(|| {
            crate::asset::AssetSettings::build(&registration.assets, &registration.transforms)
                .map(Arc::new)
        });
        app.instance_as::<crate::asset::AssetSettings>(match assets {
            Ok(settings) => Arc::clone(settings),
            Err(_) => Arc::new(crate::asset::AssetSettings::default()),
        });

        // The transform handles, which `oxleaf:types` reads without a database.
        app.instance(crate::typegen::TransformHandles::new(
            registration
                .transforms
                .iter()
                .map(|transform| transform.handle().to_owned())
                .collect(),
        ));

        // The extensions, checked now and reported by `boot` before the roles: the roles resolve
        // their extension capabilities against them. Without valid extensions the instance is empty
        // until the boot stops.
        let extensions = self.extensions.get_or_init(|| {
            crate::action::Extensions::build(&registration.extensions).map(Arc::new)
        });
        let known = match extensions {
            Ok(extensions) => Arc::clone(extensions),
            Err(_) => Arc::new(crate::action::Extensions::default()),
        };
        app.instance_as::<crate::action::Extensions>(Arc::clone(&known));

        // The roles, as a finished instance too, validated now and reported by `boot` (check 4).
        let roles = self.roles.get_or_init(|| {
            crate::auth::validate_roles(&registration.roles, &known.capabilities()).map(Arc::new)
        });
        if let Ok(roles) = roles {
            app.instance_as::<Roles>(Arc::clone(roles));
        }

        // `oxleaf::Error` in the framework's error handler: a request that expects JSON gets
        // `to_json()` with the kind's status, any other request the framework's error page, which
        // carries no payload member. Oxleaf logs the cause of an `internal` error itself when it
        // conceals the error, so the framework reports none; an error that a bare `?` brings here
        // unconcealed is concealed now, and one that the page answers with a 5xx its kind does not
        // have gets a line of its own, so no 500 is silent. These touch `oxleaf::Error` only; an
        // app's own renderer for it runs first.
        let errors = app.errors();
        errors.dont_report::<crate::Error>();
        errors.render(|error: &crate::Error, request, status| {
            error.report_cause();
            if request.expects_json() {
                return Some(error_response(error));
            }
            if status.is_server_error() && status.as_u16() != error.kind.http_status() {
                laravel::report(laravel::Error::msg(format!(
                    "oxleaf: an error reached the error handler without into_http(), so its page \
                     is a {}: {error}",
                    status.as_u16()
                )));
            }
            None
        });

        // The renderer and its delivery options, as a finished instance: `PropsBuilder` and the site
        // handler read them. Their registration errors are reported by `boot` (check 8). The
        // adapters add their template helpers to the app's views. With a renderer, the site handler
        // is the fallback route of the `web` group, per site host and at the root; without one no
        // site page is served.
        app.instance(registration.delivery.clone());
        crate::render::register(app);
        if registration.delivery.renderer().is_some()
            && let Ok(registry) = sites
        {
            crate::delivery::register_routes(app, registry);
        }

        // Every site's sitemap, with or without a renderer: system routes outside every middleware
        // group, per site host and at the root.
        if let Ok(registry) = sites {
            crate::delivery::register_sitemap(
                app,
                registry,
                registration.delivery.renderer().is_some(),
            );
            crate::site::register_robots(app, registry, registration);
        }

        // The admin's request guard, a container service that
        // `Authenticate::via::<AdminSessions>()` resolves. The app's own auth configuration and its
        // session guard stay as they are.
        app.instance(crate::auth::AdminSessions::new());

        // `HostResolver` takes the place of the framework's trusted-hosts check: `replace` matches
        // by type and keeps the position, so it runs where `TrustHosts` ran, before routing and
        // every session or cookie middleware; then `TrustHosts` goes. The app adds nothing, and its
        // own `trust_hosts` changes nothing afterwards. When the sites are invalid the boot stops
        // (check 3) and no request runs.
        let middleware = app.middleware();
        if let Ok(registry) = sites {
            middleware.replace((TrustHosts::new(), HostResolver::new(Arc::clone(registry))));
        }
        middleware.remove::<TrustHosts>();
        // The catch-up of scheduled changes, at the end of the global middleware: after
        // `HostResolver`, so a refused host never reaches it, and before routing, so every request
        // the app serves reads the state after every schedule whose time has come
        // (editorial-access.md 6.6).
        middleware.append(crate::editorial::CatchUpSchedules);

        // The site context must be available before a numbered sitemap can answer.
        if registration.delivery.renderer().is_some() {
            middleware.append(crate::delivery::numbered_sitemap);
        }

        // Exactly one `Arc<dyn Clock>`, registered as a finished instance so that
        // `oxleaf::clock::now()` can read it without waiting for a factory. Test mode replaces
        // it with its `TestClock` below.
        app.instance_as::<dyn Clock>(Arc::new(SystemClock));

        // The action registry: Oxleaf's actions, then the ones the registration added, checked and
        // sorted once; `boot` reports why it does not build. The entries of the read registry are
        // built once too.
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
            for extension in &registration.extensions {
                entries.extend(extension.action_entries());
            }
            ActionRegistry::build(entries, &known).map(Arc::new)
        });
        if let Ok(registry) = actions {
            app.instance_as::<ActionRegistry>(Arc::clone(registry));
        }
        let reads = self.reads.get_or_init(|| {
            let mut entries = crate::action::catalogue_reads();
            for extension in &registration.extensions {
                entries.extend(extension.read_entries());
            }
            crate::action::read_entries(entries)
        });
        if let Ok(reads) = reads {
            app.instance(crate::action::ReadEntries(reads.clone()));
        }
        // The admin's resource descriptions, checked against the registries once both build;
        // `boot` reports their first problem.
        let descriptions = self.resources.get_or_init(|| match (actions, reads) {
            (Ok(actions), Ok(reads)) => {
                let content_type = |handle: &str| {
                    schema
                        .as_ref()
                        .is_ok_and(|description| description.content_type(handle).is_some())
                };
                Some(
                    crate::admin::Descriptions::build(
                        &known,
                        actions.all(),
                        reads,
                        &registration.navigation,
                        &content_type,
                    )
                    .map(Arc::new),
                )
            }
            _ => None,
        });
        if let Some(Ok(descriptions)) = descriptions {
            app.instance_as::<crate::admin::Descriptions>(Arc::clone(descriptions));
        }
        crate::cli::register(
            app,
            actions.as_deref().ok(),
            reads.as_deref().ok(),
            self.cli_environment.get().cloned().unwrap_or_default(),
        );
        app.commands().add::<command::InstallCommand>();
        #[cfg(feature = "testing")]
        app.commands()
            .add::<crate::admin::contract::ContractCommand>();
        #[cfg(feature = "testing")]
        let observers = self.kit.observers.clone();
        #[cfg(not(feature = "testing"))]
        let observers = Vec::new();
        app.instance_as::<crate::action::Emitter>(Arc::new(crate::action::Emitter::new(observers)));

        // The content tables: `migrate` runs them with the app's own migrations, in file name
        // order.
        app.migrations().add(migrations());

        // Exactly one `Arc<dyn Storage>`, built on first resolution from the default connection
        // over the instances above. `boot` builds it, so handlers, commands and jobs get the
        // finished instance; without a valid description, valid sites or valid roles the boot stops
        // first (checks 2 to 4).
        app.singleton_as::<dyn crate::storage::Storage, _, _>(|container| async move {
            open_storage(&container).await
        });

        schedule_jobs(app);

        // The upload endpoint, on every host, with the body limit and the timeout of the upload
        // limit the app booted with.
        let max_upload_bytes = match assets {
            Ok(settings) => settings.max_upload_bytes,
            Err(_) => crate::asset::AssetSettings::default().max_upload_bytes,
        };
        crate::asset::endpoint::register(app, max_upload_bytes);

        #[cfg(feature = "mcp")]
        if actions.is_ok() && reads.is_ok() {
            let admin_origin = sites
                .as_ref()
                .map_or("", |registry| registry.admin_origin());
            crate::mcp::register(app, admin_origin);
        }

        #[cfg(feature = "testing")]
        crate::testing::mode::register(app, &self.kit, &registration.seeds);

        // The admin: its bundle, the shell document of every screen and its JSON transport, under
        // `/admin` on the admin origin. Without a built bundle the documents answer 503 and the
        // JSON endpoints still work.
        if let Ok(registry) = sites {
            #[cfg(feature = "testing")]
            let bundle = self
                .kit
                .admin_bundle
                .clone()
                .unwrap_or_else(crate::admin::AdminBundle::embedded);
            #[cfg(not(feature = "testing"))]
            let bundle = crate::admin::AdminBundle::embedded();
            let schema_json = schema
                .as_ref()
                .map(|description| description.to_json())
                .unwrap_or_default();
            let resources = known
                .iter()
                .map(|info| {
                    (
                        info.namespace,
                        info.resources
                            .iter()
                            .map(crate::admin::resource::Resource::name)
                            .collect(),
                    )
                })
                .collect();
            let poll_interval_ms = app.config().section::<OxleafConfig>().poll_interval_ms;
            // The schema version hashes the schema description followed by every resource
            // description in its canonical form.
            let resources_json = match descriptions {
                Some(Ok(descriptions)) => descriptions.canonical().to_owned(),
                _ => String::new(),
            };
            crate::admin::register(
                app,
                bundle,
                &format!("{schema_json}{resources_json}"),
                registry.admin_origin(),
                poll_interval_ms,
                resources,
            );
        }

        // On the admin origin a path under `/__oxleaf` that no route serves answers 404, whatever
        // the method, also where a site shares that origin; without test mode that includes the
        // paths of its endpoints.
        if let Ok(registry) = sites {
            crate::site::reserve_oxleaf_paths(app, registry.admin_origin());
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        if self.installer {
            return Ok(());
        }
        // Check 1 already ran: the framework validated `OxleafConfig` when the application was
        // built.
        let config = app.config().section::<OxleafConfig>();

        // One warning line per unknown `OXLEAF_` variable, and the one of test mode. None in a
        // process that runs `oxleaf:mcp` with a log channel on standard output: the command refuses
        // to start, and standard output stays empty.
        #[cfg(feature = "mcp")]
        let quiet = crate::mcp::refuses_to_start(app.config());
        #[cfg(not(feature = "mcp"))]
        let quiet = false;
        if !quiet {
            for name in self.unknown_variables.get().into_iter().flatten() {
                tracing::warn!(target: "oxleaf", "{}", environment::unknown_warning(name));
            }
            #[cfg(feature = "testing")]
            if crate::testing::mode::is_on(app.config()) {
                crate::testing::endpoints::warn();
            }
            if let Some(warning) = self.local_default_warning(app.config()) {
                tracing::warn!(target: "oxleaf", "{warning}");
            }
            if let Some(warning) = memory_cache_warning(app.config()) {
                tracing::warn!(target: "oxleaf", "{warning}");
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

        // The extensions: an invalid, reserved or duplicate namespace, a wire name, read name or
        // audit code that does not follow the namespace, a key of the wrong form or a key
        // registered twice.
        if let Some(Err(problem)) = self.extensions.get() {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }

        // Check 4: the roles. The error carries the typed `RoleErrors`; its message starts with
        // `oxleaf: ` and holds one error per line.
        if let Some(Err(errors)) = self.roles.get() {
            return Err(laravel::Error::from(errors.clone()));
        }

        // The registries: two actions share a struct name or a wire name (`duplicate action wire
        // name: <wire_name>`), or an entry does not fit the naming rule, the audit codes or the
        // input rules.
        if let Some(Err(problem)) = self.actions.get() {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }
        if let Some(Err(problem)) = self.reads.get() {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }
        // The admin's resource descriptions: an unknown read or action, a member or input the
        // registries do not know, a text without Dutch.
        if let Some(Some(Err(problem))) = self.resources.get() {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }
        // An input field named like a common flag of the generated commands.
        if let (Some(Ok(actions)), Some(Ok(reads))) = (self.actions.get(), self.reads.get())
            && let Some(problem) = crate::cli::flag_collision(actions, reads)
        {
            return Err(laravel::Error::msg(format!("oxleaf: {problem}")));
        }

        // Check 6: the storage opens on the default connection: any driver other than Postgres and
        // SQLite, and a `time_precision` below 3, stops the boot with `UnsupportedDatabase`. No
        // connection is opened here (the database's version is checked on first use), so `migrate`
        // can run before the database exists. An app that defines no database connection at all has
        // no storage.
        let manager = app.resolve::<laravel::db::DatabaseManager>().await?;
        let name = manager.default_connection_name();
        if manager.connection_names().contains(&name) {
            app.resolve::<dyn crate::storage::Storage>().await?;
            // Built now, so handlers and tests get the finished instances.
            app.resolve::<crate::auth::Access>().await?;
            app.resolve::<crate::audit::AuditLog>().await?;
            app.resolve::<crate::migrate::Migrations>().await?;
            app.resolve::<crate::action::Dispatcher>().await?;
            app.resolve::<crate::action::ReadRegistry>().await?;
            app.resolve::<crate::editorial::SchedulerRunner>().await?;
            app.resolve::<crate::editorial::DueGate>().await?;
            app.resolve::<crate::delivery::PropsBuilder>().await?;
            app.resolve::<crate::delivery::PreviewTokens>().await?;
            app.resolve::<crate::delivery::SiteHandler>().await?;
            #[cfg(feature = "mcp")]
            app.resolve::<crate::mcp::McpHttp>().await?;
        }

        // Check 7: the asset disk and the asset settings. Only the disk configuration is read: a
        // disk resolved here would stop a test from installing the framework's storage fake.
        let mut asset_errors: Vec<String> = asset_disk_error(app.config()).into_iter().collect();
        if let Some(Err(errors)) = self.assets.get() {
            asset_errors.push(errors.to_string());
        }
        if !asset_errors.is_empty() {
            return Err(laravel::Error::msg(asset_errors.join("\n")));
        }

        // Check 8: the renderer's registration and its own validation of the pages.
        if let Some(Ok(schema)) = self.schema.get() {
            crate::delivery::boot_check(&self.registration().delivery, schema)?;
        }

        // Check 9: the `/mcp` rate limit counts in the default cache store, so with the limit on
        // that store must keep values. Only its configuration is read.
        #[cfg(feature = "mcp")]
        crate::mcp::check_cache_store(&app.config().cache, config.mcp_rate_limit)?;
        #[cfg(not(feature = "mcp"))]
        let _ = config;

        Ok(())
    }
}

/// The output of a future that completes on its first poll, without waiting for it: how a
/// synchronous accessor reads an instance the provider registered from the app's container
/// (`oxleaf::clock::now()`, the site of the current request, the test kit, the fault registry). The
/// framework's public API has no synchronous accessor for an instance.
pub(crate) fn poll_once<F: Future>(future: F) -> Poll<F::Output> {
    std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop()))
}

/// An `oxleaf::Error` as JSON: the kind's HTTP status and the body `Error::to_json()` as
/// `application/json`. The renderer and the stages of `/mcp` that answer before `rmcp` runs build
/// their error responses with it.
pub(crate) fn error_response(error: &crate::Error) -> Response {
    Json(error.to_json()).with_status(error.kind.http_status())
}

/// The `OXLEAF_` variables of `env` that are neither in the catalogue nor the variable of a site
/// the registration declares. The test kit's own variables, which its process holds, are no app's.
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

/// The local public disk `oxleaf-assets` at `OXLEAF_ASSETS_LOCAL_ROOT`, added only when the
/// configuration has no disk of that name: a bucket Laravel Cloud attached under that name is
/// already there, and the app's own storage configuration runs after the provider and replaces this
/// one. The framework resolves a relative root against the app's base path. The root is the one
/// read from the environment: the framework has no provider phase after the app's configuration in
/// which the configuration can still change, so the section's root is read-only. Returns the disk it
/// added.
fn add_default_asset_disk(config: &mut Config) -> Option<LocalDisk> {
    if config.filesystems.disks.contains_key(ASSET_DISK) {
        return None;
    }
    let root = config
        .section::<OxleafConfig>()
        .assets_local_root()
        .to_path_buf();
    let disk = LocalDisk::new(root).mount(ASSET_MOUNT).public();
    config.filesystems.add_disk(ASSET_DISK, disk.clone());
    Some(disk)
}

/// The error of boot check 7 for the disk configuration: no disk `oxleaf-assets`, or one without a
/// public URL. A public URL has a local disk that is public and has a mount, an S3 disk, and a
/// Laravel Cloud disk with a public URL.
fn asset_disk_error(config: &Config) -> Option<String> {
    let public = match config.filesystems.disks.get(ASSET_DISK) {
        None => {
            return Some(format!(
                "oxleaf: storage disk \"{ASSET_DISK}\" is not configured"
            ));
        }
        Some(DiskConfig::Local(disk)) => disk.public && disk.mount.is_some(),
        Some(DiskConfig::S3(_)) => true,
        Some(DiskConfig::LaravelCloud(disk)) => disk.public_url.is_some(),
        Some(_) => false,
    };
    (!public).then(|| format!("oxleaf: storage disk \"{ASSET_DISK}\" has no public URL"))
}

impl OxleafServiceProvider {
    /// The warning of a production app whose asset disk is still the provider's local default
    /// without `OXLEAF_ASSETS_LOCAL_ROOT`: its files would live on the instance's own filesystem.
    fn local_default_warning(&self, config: &Config) -> Option<String> {
        let (added, root_set) = self.default_disk.get()?.as_ref()?;
        if *root_set || !config.app.env.is_production() {
            return None;
        }
        match config.filesystems.disks.get(ASSET_DISK) {
            Some(DiskConfig::Local(disk))
                if disk.root == added.root
                    && disk.mount == added.mount
                    && disk.public == added.public =>
            {
                let root = config.app.base_path.join(&disk.root);
                Some(format!(
                    "oxleaf: storage disk \"{ASSET_DISK}\" is the local default at {}; production \
                     needs a bucket or a directory that every instance shares and that survives \
                     deploys",
                    root.display()
                ))
            }
            _ => None,
        }
    }
}

/// The warning of a production app whose default cache store uses the `memory` driver: each
/// process would keep its own rate-limit buckets and scheduler locks, so a limit multiplies with
/// the number of instances and a task can run on two at once. It reads the cache configuration,
/// never the store.
fn memory_cache_warning(config: &Config) -> Option<String> {
    let store = config.cache.stores.get(&config.cache.default)?;
    (config.app.env.is_production() && store.driver() == "memory").then(|| {
        "oxleaf: the default cache store uses the memory driver; production needs a store that \
         every process shares (CACHE_STORE=database or redis)"
            .to_owned()
    })
}

/// One framework task per job of the scheduler runner, named `oxleaf:<job>`, at minutes 0, 1 and 2
/// of every hour, on one runner when the instances share a cache store with locks. The framework
/// runs due tasks concurrently, so a slow job does not delay another.
///
/// No task runs more often, so a host that wakes a sleeping app for its scheduled tasks wakes it
/// once an hour (D-COST-01, D-COST-02). The window has three minutes because `schedule:work`
/// starts its first `schedule:run` at the next minute boundary and `schedule:run` does not make up
/// a minute it missed: a process started during minute 0 still runs the tasks, and a later run in
/// the window finds nothing to do. Scheduled publishing does not wait for these tasks: the
/// catch-up executes a due schedule on the first request after its time (editorial-access.md 6.5,
/// 6.6).
fn schedule_jobs(app: &mut Registrar) {
    /// Minutes 0 to 2 of every hour.
    const OXLEAF_TASKS_CRON: &str = "0-2 * * * *";

    use laravel::container::Inject;
    use laravel::time::ToSpan as _;

    use crate::editorial::SchedulerRunner;

    for job in crate::editorial::OXLEAF_JOBS {
        let name = job.name;
        let task = app
            .schedule()
            .call(move |runner: Inject<SchedulerRunner>| async move {
                runner.run_job(name).await;
            })
            .name(format!("oxleaf:{name}"))
            .cron(OXLEAF_TASKS_CRON)
            .on_one_runner();
        if job.without_overlapping {
            task.without_overlapping_for(10.minutes());
        }
    }
}

laravel::db::migrations!(fn migrations = "database/migrations");

/// Builds the app's storage from its default database connection and the instances of its
/// container. The transactions carry the roles for the auth module's writes.
async fn open_storage(container: &Container) -> laravel::Result<Arc<dyn crate::storage::Storage>> {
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
    crate::storage::open_with_roles(
        connection,
        container.resolve::<SchemaDescription>().await?,
        container.resolve::<SiteRegistry>().await?,
        container.resolve::<dyn Clock>().await?,
        container.resolve::<Roles>().await?,
    )
    .map_err(storage_error)
}

/// A reader of the app's default connection, opened after its storage: what permission evaluation,
/// the audit log and the runtime of actions read with. Its reads join a framework transaction that
/// their task has open.
pub(crate) async fn storage_reader(
    container: &Container,
) -> laravel::Result<crate::storage::Reader> {
    container.resolve::<dyn crate::storage::Storage>().await?;
    let manager = container.resolve::<laravel::db::DatabaseManager>().await?;
    crate::storage::Reader::open(
        manager.default_connection()?,
        container.resolve::<SchemaDescription>().await?,
        container.resolve::<SiteRegistry>().await?,
        container.resolve::<dyn Clock>().await?,
        container.resolve::<Roles>().await?,
    )
    .map_err(storage_error)
}

/// The driver a database URL names: its scheme (`postgres`, `sqlite`, `mysql`, ...).
fn driver_of(source: &laravel::config::database::Source) -> Option<String> {
    match source {
        laravel::config::database::Source::Url(url) => url
            .split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase()),
        _ => None,
    }
}

/// A storage error that stops the boot, with Oxleaf's prefix.
fn storage_error(error: crate::storage::StorageError) -> laravel::Error {
    laravel::Error::msg(format!("oxleaf: {error}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use laravel::Application;
    use laravel::foundation::ApplicationBuilder;
    use laravel::time::Timestamp;

    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a valid time")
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
    #[test]
    fn an_unparsable_test_now_stops_the_start_with_the_framework_error() {
        let Err(error) =
            app(&[("OXLEAF_TEST_MODE", "1"), ("OXLEAF_TEST_NOW", "yesterday")]).try_create()
        else {
            panic!("the start stops");
        };

        assert!(
            matches!(error, laravel::foundation::StartupError::Env(_)),
            "{error}"
        );
        assert!(
            error.to_string().contains(
                "`OXLEAF_TEST_NOW` is set to `yesterday`, which is invalid: it isn't an RFC 3339 UTC time"
            ),
            "{error}"
        );
    }

    #[laravel::test]
    async fn the_section_is_discovered_and_an_app_may_change_its_fields() {
        let app = app(&[("OXLEAF_MCP_RATE_LIMIT", "5")])
            .with_config(|config, _| {
                config.section_mut::<OxleafConfig>().mcp_timeout_ms = 7;
            })
            .create();

        let config = app.config().section::<OxleafConfig>();

        assert_eq!(config.mcp_rate_limit, 5);
        assert_eq!(config.mcp_timeout_ms, 7);
    }

    /// Test mode is no field of the section an app may change, so an app that replaces the
    /// section changes nothing about it.
    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn an_app_that_replaces_the_section_keeps_the_test_mode_of_the_environment() {
        for (value, test_clock) in [("1", true), ("", false)] {
            let app = app(&[("OXLEAF_TEST_MODE", value)])
                .with_config(|config, _| {
                    config.set(OxleafConfig::default());
                })
                .create();

            let now = app.scope(async || crate::clock::now()).await;

            assert_eq!(
                now == at("2026-12-01T12:00:00Z"),
                test_clock,
                "OXLEAF_TEST_MODE={value:?} gave {now}"
            );
        }
    }

    #[laravel::test]
    async fn the_default_asset_disk_is_added_only_when_the_configuration_has_none() {
        use laravel::config::filesystems::{DiskConfig, LocalDisk};

        let default = app(&[("OXLEAF_ASSETS_LOCAL_ROOT", " storage/assets ")]).create();
        let Some(DiskConfig::Local(disk)) = default.config().filesystems.disks.get(ASSET_DISK)
        else {
            panic!("the provider adds a local disk {ASSET_DISK}");
        };
        assert_eq!(disk.root, std::path::Path::new("storage/assets"));
        assert_eq!(disk.mount.as_deref(), Some("/storage/oxleaf-assets"));
        assert!(disk.public);

        // The app's own disk of that name, set after the provider ran, replaces the default.
        let own = app(&[])
            .with_config(|config, _| {
                config.filesystems.add_disk(
                    ASSET_DISK,
                    LocalDisk::new("/srv/assets").mount("/files").public(),
                );
            })
            .create();
        let Some(DiskConfig::Local(disk)) = own.config().filesystems.disks.get(ASSET_DISK) else {
            panic!("the app's disk {ASSET_DISK}");
        };
        assert_eq!(disk.root, std::path::Path::new("/srv/assets"));
    }

    /// An app with the site of `one_site` and whatever `roles` registers.
    fn with_roles(roles: fn(&mut Oxleaf)) -> ApplicationBuilder {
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
    async fn invalid_roles_stop_the_boot_at_check_4() {
        let app = with_roles(|oxleaf| {
            oxleaf.role(crate::auth::Role::new("Viewer"));
        })
        .create();

        let error = format!("{:#}", app.boot().await.expect_err("the boot stops"));

        assert!(error.contains("oxleaf: the roles are invalid:"), "{error}");
        assert!(error.contains("invalid role handle \"Viewer\""), "{error}");
        assert!(error.contains("no role holds users.manage"), "{error}");
    }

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
