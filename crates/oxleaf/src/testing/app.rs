//! Building an app in a test and the handle to it.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, PoisonError, Weak};

use laravel::Application;
use laravel::container::Inject;
use laravel::foundation::StartupError;
use laravel::http::{Method, Request, Response, header};
use laravel::routing::{Router, Routing};
use laravel::testing::{MakesConsoleRequests, RunsJobs};
use serde_json::Value;

use super::bin::BinCommand;
use super::database::{Purpose, TestDb};
use super::events::CapturedEvent;
use super::faults::FaultRegistry;
use super::mail::{CapturedMail, Mailbox};
use super::mcp::McpClient;
use super::mode::{QueuedJobs, RecordedJob};
use super::query::TestDatabase;
use super::request::TestRequest;
use super::seed::{Known, Names, SeedWriter, Target};
use super::users::{self, Acting, SeedUser};
use super::{Db, Fixture, current_db, paths};
use crate::action::{ContentEvent, Observer, Principal, WriteLog, WriteLogEntry};
use crate::audit::AuditLog;
use crate::auth::{SessionStarted, UserStatus};
use crate::clock::{Clock, TestClock};
use crate::editorial::{ExecutedJob, SchedulerRunner};
use crate::id::{TokenId, UserId};
use crate::install::OxleafConfig;
use crate::schema::SchemaDescription;
use crate::site::{AdminOrigin, SiteRegistry};
use crate::storage::Storage;
use crate::{Oxleaf, OxleafServiceProvider};

/// The fixed test key of every app the kit builds: the 32 bytes `oxleaf-fixed-test-key-0123456789`.
/// The Playwright workers' apps use the same value (`TEST_APP_KEY` in `tests/harness/lib/worker.ts`).
const TEST_APP_KEY: &str = "base64:b3hsZWFmLWZpeGVkLXRlc3Qta2V5LTAxMjM0NTY3ODk=";

/// `APP_URL` and `OXLEAF_ADMIN_URL` of every app the kit builds, unless the test sets another.
/// Also the default origin of the sites of a registration's first site group.
const TEST_APP_URL: &str = "http://localhost:8000";

/// The headers in which a route registered with [`TestAppBuilder::route`] answers the app clock
/// and the URL of the request as the app saw it.
const NOW_HEADER: &str = "oxleaf-test-now";
const URL_HEADER: &str = "oxleaf-test-url";

/// The framework's health route, registered by every app the kit builds as the fixture apps
/// register it (`Routing::health`). The framework answers it before any middleware.
const HEALTH_PATH: &str = "/up";

type Configure = Arc<dyn Fn(&mut Oxleaf) + Send + Sync>;

/// The body of a [`TestAppBuilder::json_route`], computed inside the request.
type Compute = Arc<dyn Fn() -> Value + Send + Sync>;

/// The routes of [`TestAppBuilder::routing`], registered as the app's `with_routing` registers
/// them.
type AppRouting = Arc<dyn Fn(&mut Routing) + Send + Sync>;

/// The listeners of [`TestAppBuilder::events`], registered as the app's `with_events` registers
/// them.
type AppEvents = Arc<dyn Fn(&mut laravel::event::Dispatcher) + Send + Sync>;

/// The error handler configuration of [`TestAppBuilder::errors`], registered as the app's
/// `with_errors` registers it.
type AppErrors = Arc<dyn Fn(&mut laravel::errors::Errors) + Send + Sync>;

/// The options of [`TestAppBuilder::delivery`], run on the app's `Delivery` after the renderer is
/// registered.
type DeliveryOptions = Arc<dyn Fn(&mut crate::delivery::Delivery) + Send + Sync>;

/// A further framework service provider of the app, added as the app's `with_providers` adds a
/// package's provider.
type AppProvider = Box<dyn FnOnce(&mut laravel::foundation::Providers) + Send>;

/// An app built for one test: a shared handle. The app ends when the last clone is dropped;
/// its database is removed then.
#[derive(Clone)]
pub struct TestApp {
    inner: Arc<Inner>,
}

tokio::task_local! {
    static STATEMENTS: (Weak<Inner>, Cell<u64>);
}

struct Inner {
    // Dropped in this order: the app with its connection pool first (the clock handle holds the
    // last clone of the app), then its database.
    app: Application,
    /// `None` when the test switched test mode off.
    clock: Option<TestAppClock>,
    /// The mails the app handed to its mailer; `None` when the test switched test mode off.
    mailbox: Option<Arc<Mailbox>>,
    /// The app's fault registry; `None` when the test switched test mode off.
    faults: Option<Arc<FaultRegistry>>,
    /// The app's sites; the kit's requests take their hosts from it.
    sites: Arc<SiteRegistry>,
    /// The app's storage, built at boot.
    storage: Arc<dyn Storage>,
    /// The symbolic names of the app's seed and of what tests seeded through `seed()`, and the
    /// users tests act as.
    names: Names,
    /// Every event the app's dispatcher emitted, oldest first.
    events: Arc<Mutex<Vec<CapturedEvent>>>,
    _directory: Directory,
    /// Shared with the [`TestStore`]s of the app and the apps built over them with `reuse`.
    database: Arc<TestDb>,
    /// Shared like the database.
    assets: Arc<AssetDirectory>,
    /// The seed the database was loaded with.
    seed: Option<Fixture>,
    /// The fixture whose registration the app has, when it was built from one
    /// (`TestApp::fixture`): a fixture app's binary serves it through `OXLEAF_FIXTURE`.
    registration_of: Option<Fixture>,
    /// The environment the app was built with, in order (a later value wins): what a fixture
    /// app's binary gets to run against the same database and asset disk.
    environment: Vec<(String, String)>,
    /// The framework keeps a listener for the lifetime of the app.
    statement_listener: Once,
    /// The contract check, once its query listener is installed in the app.
    contract: Mutex<Option<Arc<super::contract::Contract>>>,
    /// The image and poster jobs the app's queue fake recorded: in test mode the
    /// container's, which a reset forgets, else the app's own.
    jobs: Arc<QueuedJobs>,
    /// The stub SSR sidecar of `ssr_stub`.
    ssr: Option<super::ssr::SsrStub>,
}

/// The clock handle of a test-mode app: it moves the app's `TestClock` and the framework clock of
/// its `Application` together, so Oxleaf's time and the time that framework features read (rate
/// limits, sessions, signed URLs) agree in a kit test.
///
/// The handle lives here, not inside `TestClock`: the container holds the clock, and a clock that
/// held the `Application` would keep the app and its database pool alive.
pub struct TestAppClock {
    clock: Inject<TestClock>,
    app: Application,
}

impl TestAppClock {
    /// The `TestClock`'s time, truncated to whole milliseconds.
    #[must_use]
    pub fn now(&self) -> laravel::time::Timestamp {
        self.clock.now()
    }

    /// Moves the clock to `at`, forwards or backwards, and the framework clock with it.
    ///
    /// # Panics
    ///
    /// Panics, as `Application::travel_to` does, when `at` is before 1970 or after 2554.
    pub fn set(&self, at: laravel::time::Timestamp) {
        self.clock.set(at);
        self.travel();
    }

    /// Moves the clock forwards by `by`, and the framework clock to the new time.
    ///
    /// # Panics
    ///
    /// Panics when the new time is before 1970 or after 2554.
    pub fn advance(&self, by: std::time::Duration) {
        self.clock.advance(by);
        self.travel();
    }

    /// Moves the framework clock to the `TestClock`'s time.
    fn travel(&self) {
        self.app.travel_to(self.clock.exact());
    }
}

impl Clock for TestAppClock {
    fn now(&self) -> laravel::time::Timestamp {
        self.clock.now()
    }
}

/// The database and the asset directory of an app, kept alive for an app built over them with
/// [`TestAppBuilder::reuse`]: another registration (schema, sites, roles) on the same stored
/// content. Both are removed when the last app and the last store that hold them are dropped.
#[derive(Clone)]
pub struct TestStore {
    database: Arc<TestDb>,
    assets: Arc<AssetDirectory>,
    /// The seed the database was loaded with, which test mode serves.
    seed: Option<Fixture>,
    /// The symbolic names and users the earlier app knew, so `id` and `as_user` answer the same
    /// in the new one.
    names: Known,
}

/// The asset directory of one app: `target/harness/assets/t_<the hex of its database>/`, handed to
/// the app as `OXLEAF_ASSETS_LOCAL_ROOT`. An app built from a seed starts with a copy of the seed
/// template's asset disk content, which is also its fixture snapshot `<dir>.snapshot/`; any other
/// app starts empty. Dropping the value removes the directory and its snapshot.
struct AssetDirectory(PathBuf);

impl AssetDirectory {
    fn create(id: &str, template: Option<&Path>) -> Self {
        let path = paths::harness_subdirectory("assets").join(format!("t_{id}"));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        if let Some(template) = template.filter(|template| template.is_dir()) {
            let snapshot = super::snapshot::beside(&path);
            for target in [&path, &snapshot] {
                std::fs::create_dir_all(target)
                    .and_then(|()| super::snapshot::copy_dir(template, target))
                    .unwrap_or_else(|error| {
                        panic!(
                            "cannot copy {} to {}: {error}",
                            template.display(),
                            target.display()
                        )
                    });
            }
        }
        Self(path)
    }
}

/// Where an app's disk `oxleaf-assets` comes from.
enum AssetDisk {
    /// The provider's default local disk, at the app's asset directory.
    Default,
    /// None: the app's own configuration removes the disk after the provider's `config`.
    Without,
    /// The app's own disk, set after the provider's `config`.
    Own(Box<laravel::config::filesystems::DiskConfig>),
}

impl Drop for AssetDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_dir_all(super::snapshot::beside(&self.0));
    }
}

/// The base path of one app: an empty directory of its own, so no `.env` file of the repository
/// reaches the app. Dropping the value removes the directory.
struct Directory(PathBuf);

impl Directory {
    fn create(name: &str) -> Self {
        let path = paths::harness_subdirectory("tmp").join(name);
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds a [`TestApp`]: `TestApp::builder().configure(…).build().await`.
#[must_use = "a builder does nothing until `build` or `try_build` is called"]
pub struct TestAppBuilder {
    configure: Option<Configure>,
    /// The fixture whose registration `configure` is, when it came from `fixture`.
    registration_of: Option<Fixture>,
    /// The seed whose content the app's database starts with.
    seed: Option<Fixture>,
    db: Option<Db>,
    /// Whom the app's database serves: its name tells a benchmark's from a test's.
    purpose: Purpose,
    /// The database of an earlier app to build over, instead of a copy of a template.
    reuse: Option<TestStore>,
    env: Vec<(String, String)>,
    routes: Vec<Route>,
    /// The app's own routes with their own handlers, groups and middleware.
    routing: Vec<AppRouting>,
    /// The users to provision once the app has booted.
    users: Vec<SeedUser>,
    /// The observers of content events registered at boot.
    listeners: Vec<Observer>,
    /// The app's own listeners on the framework's event bus.
    events: Vec<AppEvents>,
    /// The app's own configuration of the framework's error handler.
    errors: Vec<AppErrors>,
    /// Where the app's asset disk comes from.
    asset_disk: AssetDisk,
    /// Whether the framework's storage fake replaces the asset disk.
    fake_asset_disk: bool,
    /// The app's further service providers, added after Oxleaf's.
    providers: Vec<AppProvider>,
    /// The renderer when `configure` registers none; `None` gives the default.
    renderer: Option<Arc<dyn crate::delivery::Renderer>>,
    /// The app registers no renderer at all.
    without_renderer: bool,
    /// Further delivery options, in order.
    delivery: Vec<DeliveryOptions>,
    /// Server-side rendering through a stub sidecar.
    ssr_stub: bool,
    /// The admin bundle to serve instead of the embedded one.
    admin_bundle: Option<crate::admin::AdminBundle>,
    /// The app removes the framework's global `SecurityHeaders` middleware.
    without_security_headers: bool,
    /// View files: their paths below `resources/views/` and their contents.
    views: Vec<(String, String)>,
}

#[derive(Clone)]
struct Route {
    method: Method,
    path: String,
    answer: Answer,
    /// Registered with `oxleaf::site::AdminOrigin`, as every route under a system path is.
    admin_origin: bool,
}

/// What a route of the kit answers.
#[derive(Clone)]
enum Answer {
    /// A fixed status and body.
    Fixed { status: u16, body: &'static str },
    /// 200 with the JSON a function computes inside the request.
    Json(Compute),
}

/// Why an app did not boot.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BootFailure {
    /// The framework's environment error when a variable is refused (boot check 1), the text of any
    /// other error of the app's creation, or the cause of a boot error: Oxleaf's own message.
    pub message: String,
    /// The errors of boot check 3 when the sites are invalid, in the order of the checks; empty for
    /// other failures.
    pub site_errors: Vec<crate::site::SiteConfigError>,
    /// The errors of boot check 2 when the content model is invalid; empty for other failures.
    pub schema_errors: Vec<crate::schema::SchemaError>,
}

impl BootFailure {
    fn new(message: String, error: Option<&laravel::Error>) -> BootFailure {
        BootFailure {
            message,
            site_errors: error
                .and_then(laravel::Error::downcast_ref::<crate::site::SiteConfigErrors>)
                .map(|errors| errors.0.clone())
                .unwrap_or_default(),
            schema_errors: error
                .and_then(laravel::Error::downcast_ref::<crate::schema::SchemaErrors>)
                .map(|errors| errors.0.clone())
                .unwrap_or_default(),
        }
    }
}

/// What a console command left behind.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CommandOutput {
    /// The exit code; `-1` when a binary was ended by a signal.
    pub exit_code: i32,
    /// Everything the command wrote to its standard output.
    pub stdout: String,
    /// Everything the command wrote to its standard error.
    pub stderr: String,
}

impl TestApp {
    /// Starts building an app. Without [`configure`](TestAppBuilder::configure) the app has an
    /// empty registration.
    pub fn builder() -> TestAppBuilder {
        TestAppBuilder {
            configure: None,
            registration_of: None,
            seed: None,
            db: None,
            purpose: Purpose::Test,
            reuse: None,
            env: Vec::new(),
            routes: Vec::new(),
            routing: Vec::new(),
            users: Vec::new(),
            listeners: Vec::new(),
            events: Vec::new(),
            errors: Vec::new(),
            asset_disk: AssetDisk::Default,
            fake_asset_disk: false,
            providers: Vec::new(),
            renderer: None,
            without_renderer: false,
            delivery: Vec::new(),
            ssr_stub: false,
            admin_bundle: None,
            without_security_headers: false,
            views: Vec::new(),
        }
    }

    /// An app built from a seed that lives in the crate: its registration and its content.
    /// `TestApp::builder().fixture(f).build().await`.
    ///
    /// # Panics
    ///
    /// As [`TestAppBuilder::build`].
    pub async fn fixture(f: Fixture) -> TestApp {
        TestApp::builder().fixture(f).build().await
    }

    /// The UUID of a symbolic name of the app's seed, or of a name a test seeded through
    /// [`seed`](Self::seed): `app.id("leaf.about")`.
    ///
    /// # Panics
    ///
    /// Panics with `unknown fixture name: <name>` for a name no seed of this app used.
    #[must_use]
    pub fn id(&self, name: &str) -> uuid::Uuid {
        self.inner
            .names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .names
            .get(name)
            .copied()
            .unwrap_or_else(|| panic!("unknown fixture name: {name}"))
    }

    /// A writer that seeds content into this app below the dispatcher. Each of its calls is one
    /// committed transaction; the names it uses become known to [`id`](Self::id).
    ///
    /// # Panics
    ///
    /// Panics when the app was built with test mode off: a seed moves the app clock.
    #[must_use]
    pub fn seed(&self) -> SeedWriter<'_> {
        SeedWriter::new(
            Target {
                storage: self.storage(),
                clock: &self.clock().clock,
                app: Some(self.app()),
                schema: self.resolve::<SchemaDescription>(),
                sites: Arc::clone(&self.inner.sites),
                audit: self.resolve::<AuditLog>(),
            },
            &self.inner.names,
        )
    }

    /// The database this app runs on.
    #[must_use]
    pub fn db(&self) -> Db {
        self.inner.database.db()
    }

    /// The app's clock handle. It stands at `FIXTURE_NOW` until the test moves it; its `set` and
    /// `advance` move the framework clock too.
    ///
    /// # Panics
    ///
    /// Panics when the test built the app with test mode off (`OXLEAF_TEST_MODE` other than `1`):
    /// such an app runs on the system clock, which follows the framework clock
    /// (`app.app().travel_to(…)`).
    #[must_use]
    pub fn clock(&self) -> &TestAppClock {
        self.inner.clock.as_ref().unwrap_or_else(|| {
            panic!("the app has no test clock: it was built with OXLEAF_TEST_MODE other than 1")
        })
    }

    /// The framework application of this app: its request builder
    /// (`laravel::testing::MakesHttpRequests`), its database assertions, `travel` and `swap`. A
    /// swap after the build does not reach the services the app already built, such as Oxleaf's
    /// dispatcher and stores. Host, origin, CSRF and wire-level tests use
    /// [`request`](Self::request) instead.
    #[must_use]
    pub fn app(&self) -> &Application {
        &self.inner.app
    }

    /// The mails the app handed to its mailer, oldest first: in test mode the app's default mailer
    /// captures every mail, and none is sent.
    ///
    /// # Panics
    ///
    /// Panics when the test built the app with test mode off: its mail goes to the app's own
    /// default mailer.
    #[must_use]
    pub fn mailbox(&self) -> Vec<CapturedMail> {
        self.mailbox_of_test_mode().mails()
    }

    /// Makes the next hand-off of a mail to the app's mailer fail: the operation that sends it
    /// gets the error, and the mail is not captured. Later hand-offs succeed again.
    ///
    /// # Panics
    ///
    /// As [`mailbox`](Self::mailbox).
    pub fn fail_next_mail(&self) {
        self.mailbox_of_test_mode().fail_next();
    }

    fn mailbox_of_test_mode(&self) -> &Mailbox {
        self.inner.mailbox.as_deref().unwrap_or_else(|| {
            panic!("the app has no mailbox: it was built with OXLEAF_TEST_MODE other than 1")
        })
    }

    /// The app's fault registry: what `POST /__oxleaf/test/faults` fills, and what the modules that
    /// apply faults take from.
    ///
    /// # Panics
    ///
    /// Panics when the test built the app with test mode off: such an app has no faults.
    #[must_use]
    pub fn faults(&self) -> &FaultRegistry {
        self.inner.faults.as_deref().unwrap_or_else(|| {
            panic!("the app has no fault registry: it was built with OXLEAF_TEST_MODE other than 1")
        })
    }

    /// The app's configuration section `OxleafConfig`, read from its configuration.
    #[must_use]
    pub fn config(&self) -> OxleafConfig {
        self.inner.app.config().section::<OxleafConfig>().clone()
    }

    /// Runs every scheduled job once at the app clock's now: `SchedulerRunner::run`, as `POST
    /// /__oxleaf/test/scheduler/run` does. Returns one entry per system operation it ran. Queued
    /// jobs the run produced stay recorded until [`run_queue`](Self::run_queue).
    pub async fn run_scheduler(&self) -> Vec<ExecutedJob> {
        let runner = self.resolve::<SchedulerRunner>();
        self.scope(async move || runner.run().await).await
    }

    /// Runs the queued jobs the app recorded, transforms first, until none is left, also those the jobs
    /// dispatch themselves; returns how many ran. Every app the kit builds records
    /// `GenerateTransforms` and `CopyEmbedPoster` with the framework's queue fake instead of pushing it, and each
    /// recorded job runs once, as one attempt of `app.job`. A job that fails is not tried again:
    /// its rows say how it ended.
    pub async fn run_queue(&self) -> usize {
        let jobs = Arc::clone(&self.inner.jobs);
        let mut ran = 0;
        loop {
            let next = Arc::clone(&jobs);
            let Some(job) = self.scope(async move || next.next()).await else {
                break;
            };
            match job {
                RecordedJob::Transform(job) => {
                    let _ = self.inner.app.job(job).await;
                }
                RecordedJob::Poster(job) => {
                    let _ = self.inner.app.job(job).await;
                }
            }
            ran += 1;
        }
        ran
    }

    /// A singleton of the app's container: the schema description and the other services
    /// Oxleaf registers at boot. `app.resolve::<SchemaDescription>()`.
    ///
    /// Synchronous: the app has booted, and Oxleaf registers its boot-time singletons as finished
    /// instances, so resolving one completes at once.
    ///
    /// # Panics
    ///
    /// Panics when no provider registered `T`, and when `T` is built by an asynchronous factory
    /// that has not run yet (resolve such a service with the framework's async resolution).
    #[must_use]
    pub fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> Arc<T> {
        match crate::install::poll_once(self.inner.app.resolve::<T>()) {
            std::task::Poll::Ready(service) => service.into(),
            std::task::Poll::Pending => panic!(
                "`{}` is not a finished instance of the app's container",
                std::any::type_name::<T>()
            ),
        }
    }

    /// The app's storage: the one `Arc<dyn Storage>` of its container. `app.storage().begin()`
    /// gives the transaction of one action.
    #[must_use]
    pub fn storage(&self) -> Arc<dyn Storage> {
        Arc::clone(&self.inner.storage)
    }

    /// The app's sites, as the provider built them at boot.
    pub(crate) fn sites(&self) -> &SiteRegistry {
        &self.inner.sites
    }

    /// The user the app knows from its seed or from [`TestAppBuilder::user`] with this identifier.
    pub(crate) fn known_user(&self, user: UserId) -> Option<users::KnownUser> {
        self.inner
            .names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .users
            .iter()
            .find(|known| known.id == user.as_uuid())
            .cloned()
    }

    /// The app's database, asset directory and stored content, for an app built over them with
    /// [`TestAppBuilder::reuse`]: `TestApp::builder().configure(…).reuse(&app.store())`.
    #[must_use]
    pub fn store(&self) -> TestStore {
        TestStore {
            database: Arc::clone(&self.inner.database),
            assets: Arc::clone(&self.inner.assets),
            seed: self.inner.seed,
            names: self
                .inner
                .names
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        }
    }

    /// Read access to the app's database.
    #[must_use]
    pub fn database(&self) -> TestDatabase {
        TestDatabase::new(self.clone())
    }

    /// The asset disk's fault and recording layer of this app: every operation of its
    /// `AssetStore` passes through it.
    ///
    /// # Panics
    ///
    /// Panics when the test built the app with test mode off: such an app has no fault layer.
    #[must_use]
    pub fn asset_faults(&self) -> crate::asset::testing::Faults {
        assert!(
            self.inner.faults.is_some(),
            "the app has no asset fault layer: it was built with OXLEAF_TEST_MODE other than 1"
        );
        (*self.resolve::<crate::asset::testing::Faults>()).clone()
    }

    /// The asset directory the kit made for this app, `target/harness/assets/t_<hex>/`, which the
    /// app gets as `OXLEAF_ASSETS_LOCAL_ROOT` unless the test sets that variable itself. It is
    /// removed when the last handle of the app (and of a [`TestStore`] of it) is dropped.
    #[must_use]
    pub fn asset_root(&self) -> &Path {
        &self.inner.assets.0
    }

    /// Acts as a user the app knows from its seed or from [`TestAppBuilder::user`], with the
    /// source `admin`: `app.as_user("ada")`. The user is named by the fixture name (the
    /// lower-case first word of the name), the lower-case whole name, its kebab-case form, or the
    /// email in any case. A user who cannot sign in (`ivy`, `dirk`) still yields a principal.
    ///
    /// # Panics
    ///
    /// Panics with `unknown user: <name>` when the app knows no such user.
    #[must_use]
    pub fn as_user(&self, name: &str) -> Acting<'_> {
        let user = {
            let known = self
                .inner
                .names
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            users::resolve_user(&known.users, name)
        };
        Acting::new(self, Principal::admin(user))
    }

    /// Acts as an agent token the app's seed wrote, by its symbolic name, with the source `mcp`:
    /// `app.as_token("token.contentAgent")`. The owner comes from what the seed writer remembered,
    /// so no read is needed. `.source(Source::Cli)` acts through the CLI instead.
    ///
    /// # Panics
    ///
    /// Panics with `unknown token: <name>` when no seed of the app wrote such a token.
    #[must_use]
    pub fn as_token(&self, name: &str) -> Acting<'_> {
        let token = self
            .inner
            .names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tokens
            .get(name)
            .copied()
            .unwrap_or_else(|| panic!("unknown token: {name}"));
        Acting::new(
            self,
            Principal::mcp(
                TokenId::from_uuid(token.id).expect("a fixture id is never nil"),
                UserId::from_uuid(token.owner).expect("a fixture id is never nil"),
            ),
        )
    }

    /// Acts as any principal: `app.as_principal(Principal::cli_user(user))`.
    #[must_use]
    pub fn as_principal(&self, principal: Principal) -> Acting<'_> {
        Acting::new(self, principal)
    }

    /// Acts as the `system` actor through the CLI: (System, Cli).
    #[must_use]
    pub fn as_system(&self) -> Acting<'_> {
        Acting::new(self, Principal::system_cli())
    }

    /// Acts through the admin in a signed-in session: `app.with_session(&started)`, with what
    /// `oxleaf::auth::sign_in` returned. Each call is a request with the session's cookie, as
    /// Oxleaf's admin transport handles one: `oxleaf::auth::authenticate` first (`Unauthenticated`
    /// for a session that ended, and the session's activity refreshed), then the call as the
    /// session's user, with the source `admin`, inside the session context that `session_get`
    /// reads.
    #[must_use]
    pub fn with_session(&self, session: &SessionStarted) -> Acting<'_> {
        let pair = session.cookie.split(';').next().unwrap_or_default();
        Acting::through_session(
            self,
            Some(Principal::admin(session.user)),
            Some(pair.to_owned()),
        )
    }

    /// Acts through the admin with a request whose `Cookie` header is `cookie`, or that has no
    /// `Cookie` header: as [`with_session`](Self::with_session), for a cookie that may hold no
    /// valid session (`Some("oxleaf_session=<random>")`, `None`).
    #[must_use]
    pub fn with_session_cookie(&self, cookie: Option<&str>) -> Acting<'_> {
        Acting::through_session(self, None, cookie.map(str::to_owned))
    }

    /// The events the app's dispatcher emitted since the app was built, oldest first: each as it
    /// was at emission, with its name, meta and JSON form. [`CapturedEvent`] implements
    /// `oxleaf::action::ContentEvent`.
    #[must_use]
    pub fn events(&self) -> Vec<CapturedEvent> {
        self.inner
            .events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The app's write log, oldest first. Empty when the app was built with test mode off.
    #[must_use]
    pub fn write_log(&self) -> Vec<WriteLogEntry> {
        self.resolve::<WriteLog>().entries()
    }

    /// The components the app's stub SSR sidecar was asked to render, oldest first.
    ///
    /// # Panics
    ///
    /// Panics when the app was built without [`ssr_stub`](TestAppBuilder::ssr_stub).
    #[must_use]
    pub fn ssr_requests(&self) -> Vec<String> {
        self.inner
            .ssr
            .as_ref()
            .expect("the app was built without ssr_stub")
            .requests()
    }

    /// Runs `f` inside the app, as a request handler or a console command runs: code that gets the
    /// app's services from the app context (`oxleaf::clock::now()`, the free functions of
    /// `oxleaf::auth`) works inside it.
    pub async fn scope<T>(&self, f: impl AsyncFnOnce() -> T) -> T {
        self.inner.app.scope(f).await
    }

    /// Runs `work` and returns its output and the number of successful SQL statements
    /// reported by Laravel on this app's connections, including transaction control.
    /// Only statements executed while polling this future count. Other tasks, nested
    /// measurements and the test kit's separate database connection are outside the scope.
    pub async fn count_statements<F: Future>(&self, work: F) -> (F::Output, u64) {
        self.scope(async || {
            self.inner.statement_listener.call_once(|| {
                let owner = Arc::downgrade(&self.inner);
                laravel::db::listen(move |_| {
                    let _ = STATEMENTS.try_with(|(app, count)| {
                        if owner.ptr_eq(app) {
                            count.set(count.get() + 1);
                        }
                    });
                });
            });
        })
        .await;

        let counter = (Arc::downgrade(&self.inner), Cell::new(0));
        STATEMENTS
            .scope(counter, async {
                let output = work.await;
                (output, STATEMENTS.with(|(_, count)| count.get()))
            })
            .await
    }

    /// The contract check of an extension's rule "state changes only through actions": runs `f`
    /// and panics when, while `f` ran, a statement wrote (`INSERT`, `UPDATE` or `DELETE`) a table
    /// that `E` declared with `table` while no dispatch of this app was in flight. The panic message
    /// is `oxleaf-contract: <verb> on <table> outside an action of <namespace> (at <location>)`, for
    /// the first such statement, with the location where it was built. Otherwise it returns `f`'s
    /// output. Run no unrelated dispatch concurrently inside `f`.
    ///
    /// # Panics
    ///
    /// Panics on a violation, and when `E` is not registered in this app.
    pub async fn assert_writes_in_actions<E: crate::Extension, F: std::future::Future>(
        &self,
        f: F,
    ) -> F::Output {
        let tables: Vec<&'static str> = self
            .resolve::<crate::action::Extensions>()
            .iter()
            .find(|extension| extension.namespace == E::NAMESPACE)
            .unwrap_or_else(|| {
                panic!(
                    "the extension {} is not registered in this app",
                    E::NAMESPACE
                )
            })
            .tables
            .clone();
        let contract = self.contract().await;
        contract.start(E::NAMESPACE, tables);
        let output = f.await;
        if let Some(violation) = contract.finish() {
            panic!("{violation}");
        }
        output
    }

    /// The app's contract check: its query listener is installed with the first call, once per
    /// app (a listener cannot be removed).
    async fn contract(&self) -> Arc<super::contract::Contract> {
        if let Some(contract) = self.lock_contract().as_ref() {
            return Arc::clone(contract);
        }
        let dispatcher: Arc<crate::action::Dispatcher> = self
            .inner
            .app
            .resolve::<crate::action::Dispatcher>()
            .await
            .into();
        let mut slot = self.lock_contract();
        if let Some(contract) = slot.as_ref() {
            return Arc::clone(contract);
        }
        let contract = Arc::new(super::contract::Contract::new(dispatcher.in_flight()));
        let listening = Arc::clone(&contract);
        let installed = self.inner.app.scope(async move || {
            laravel::db::listen(move |query| listening.observe(query));
        });
        assert!(
            crate::install::poll_once(installed).is_ready(),
            "installing the contract check's query listener did not complete at once"
        );
        *slot = Some(Arc::clone(&contract));
        contract
    }

    fn lock_contract(&self) -> std::sync::MutexGuard<'_, Option<Arc<super::contract::Contract>>> {
        self.inner
            .contract
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A request to the app. It goes through the app's whole HTTP layer, global middleware
    /// included, without a socket. `path` is the path and query, such as `/about?page=2`.
    pub fn request(&self, method: &str, path: &str) -> TestRequest<'_> {
        TestRequest::new(self, method, path)
    }

    /// Runs a console command of this app, in the test's process:
    /// `app.command(&["migrate:status"])`. Its console captures the output, so a generated command
    /// prints its compact forms whatever the test process's own streams are. A generated command
    /// runs the catch-up of scheduled changes before its dispatch or read, as the binary does: a
    /// test that moved the clock past a schedule has it executed first.
    pub async fn command(&self, argv: &[&str]) -> CommandOutput {
        let result =
            crate::cli::captured_output(self.inner.app.command_args(argv.iter().copied())).await;
        CommandOutput {
            exit_code: i32::from(result.exit_code()),
            stdout: result.output().to_owned(),
            stderr: result.error_output().to_owned(),
        }
    }

    /// Runs a console command of this app in the test's process, as [`TestApp::command`] does, with
    /// `stdin` as its standard input, which is not a terminal:
    /// `app.command_with_stdin(&["oxleaf:user", …, "--password-stdin"], "correct-horse-42\n")`. The
    /// command's writes to the state that lives in memory, per app (the write log, the mailbox),
    /// land in this app, where a binary run through [`TestApp::bin`] keeps them in its own process.
    pub async fn command_with_stdin(&self, argv: &[&str], stdin: &str) -> CommandOutput {
        crate::cli::scripted_stdin(stdin, self.command(argv)).await
    }

    /// Every console command of the app, sorted: the framework's, Oxleaf's and the generated ones.
    ///
    /// # Panics
    ///
    /// Panics when the app's scope does not complete at once (it reads the registered commands
    /// only).
    #[must_use]
    pub fn command_names(&self) -> Vec<String> {
        let listing = self.inner.app.scope(async || {
            laravel::console::commands()
                .get_subcommands()
                .map(|command| command.get_name().to_owned())
                .collect::<Vec<String>>()
        });
        let std::task::Poll::Ready(mut names) = crate::install::poll_once(listing) else {
            panic!("the app's command list is not ready at once");
        };
        names.sort();
        names
    }

    /// The MCP client of this app: it posts to `/mcp` on the admin origin through
    /// [`request`](Self::request).
    pub fn mcp(&self) -> McpClient<'_> {
        McpClient::new(self)
    }

    /// A fixture app's binary, run against this app's database and asset disk:
    /// `app.bin("starter").args(&["oxleaf:user:list", "--as", "ada@oxleaf.test"]).run().await`.
    pub fn bin(&self, app: &str) -> BinCommand<'_> {
        BinCommand::new(self, app)
    }

    /// The environment the app was built with, in order.
    pub(crate) fn environment(&self) -> &[(String, String)] {
        &self.inner.environment
    }

    /// The fixture whose registration the app has, when it was built from one.
    pub(crate) fn registration_of(&self) -> Option<Fixture> {
        self.inner.registration_of
    }

    /// The app clock's now, when the app has a test clock.
    pub(crate) fn clock_now(&self) -> Option<laravel::time::Timestamp> {
        self.inner.clock.as_ref().map(TestAppClock::now)
    }
}

impl TestAppBuilder {
    /// The schema, sites, panels, roles and transforms of a seed that lives in the crate, and its
    /// content. The later parts of the seed arrive with their modules.
    pub fn fixture(mut self, f: Fixture) -> Self {
        self.configure = Some(Arc::new(move |ox: &mut Oxleaf| f.configure(ox)));
        self.registration_of = Some(f);
        self.seed = Some(f);
        self
    }

    /// The registration of the app, as a site writes it in `oxleaf.rs`. Replaces a fixture's
    /// registration; its content stays.
    pub fn configure(mut self, f: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> Self {
        self.configure = Some(Arc::new(f));
        self.registration_of = None;
        self
    }

    /// Load a seed's content into an app whose registration came from `configure`. The content is
    /// written by handle, so the registration needs the seed's content type and site handles.
    pub fn seed(mut self, f: Fixture) -> Self {
        self.seed = Some(f);
        self
    }

    /// Use this database whatever `OXLEAF_TEST_DB` says (for tests of the kit itself).
    pub fn db(mut self, db: Db) -> Self {
        self.db = Some(db);
        self
    }

    /// A benchmark's app: its database is named `bench_<12 hex>.sqlite` or `oxleaf_bench_<12 hex>`
    /// (`oxleaf::testing::bench::app`).
    pub(crate) fn bench_database(mut self) -> Self {
        self.purpose = Purpose::Bench;
        self
    }

    /// Build over the database of an earlier app ([`TestApp::store`]): another registration on the
    /// same content. No template is copied, no seed is loaded (a `seed` or `fixture` content is
    /// ignored) and no stored row changes; the app's migrations have already run on that database.
    /// The earlier app may stay alive beside the new one.
    pub fn reuse(mut self, store: &TestStore) -> Self {
        self.reuse = Some(store.clone());
        self
    }

    /// An environment value for this app only: `OXLEAF_*`, `APP_ENV`, `APP_KEY`, `LOG_CHANNEL`, ...
    /// It wins over the kit's defaults. The database variables belong to the kit. An empty value
    /// counts as unset, so `env("OXLEAF_SITE_DEMO_NL_URL", "")` leaves a site without its origin
    /// (the kit gives a default origin only to a site whose variable the test does not name).
    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_owned(), value.to_owned()));
        self
    }

    /// A route of the app itself, registered before Oxleaf's site handler. It answers `status`
    /// and `body`, with two headers that show what the handler saw: `oxleaf-test-now`, the app
    /// clock's current time (`oxleaf::clock::now()`, read inside the request), and
    /// `oxleaf-test-url`, the URL of the request with its host and query.
    ///
    /// # Panics
    ///
    /// Panics when `method` is not an HTTP method.
    pub fn route(self, method: &str, path: &str, status: u16, body: &'static str) -> Self {
        self.add_route(method, path, Answer::Fixed { status, body }, false)
    }

    /// A route of the app itself that answers 200 with the JSON `compute` returns, computed inside
    /// the request, with the two headers of [`route`](Self::route). `compute` takes no request: it
    /// reads what code inside a request can read, such as `oxleaf::site::current()`. For routes
    /// whose answer a static body cannot express (the `Hosts` routes).
    ///
    /// # Panics
    ///
    /// Panics when `method` is not an HTTP method.
    pub fn json_route(
        self,
        method: &str,
        path: &str,
        compute: impl Fn() -> Value + Send + Sync + 'static,
    ) -> Self {
        self.add_route(method, path, Answer::Json(Arc::new(compute)), false)
    }

    /// A route like [`route`](Self::route), registered as every route under a system path is:
    /// inside the route domain of the admin's host and with `oxleaf::site::AdminOrigin`. It runs on
    /// the admin origin only; on another host name the path is unrouted, and on another origin of
    /// the admin's host name it answers 404. It stands in until Oxleaf's own system routes exist.
    ///
    /// # Panics
    ///
    /// Panics when `method` is not an HTTP method.
    pub fn admin_route(self, method: &str, path: &str, status: u16, body: &'static str) -> Self {
        self.add_route(method, path, Answer::Fixed { status, body }, true)
    }

    /// Routes of the app itself with their own handlers, groups and middleware, registered as the
    /// app's `with_routing` registers them, after the routes of [`route`](Self::route): for example
    /// a route behind `Authenticate::via::<AdminSessions>()`.
    pub fn routing(mut self, f: impl Fn(&mut Routing) + Send + Sync + 'static) -> Self {
        self.routing.push(Arc::new(f));
        self
    }

    /// An observer registered at boot: it sees every content event the app's dispatcher emits,
    /// after the commit, in emission order, before the framework's bus. An observer that panics is
    /// logged and changes nothing.
    pub fn listener(mut self, f: impl Fn(&dyn ContentEvent) + Send + Sync + 'static) -> Self {
        self.listeners.push(Arc::new(f));
        self
    }

    /// Listeners of the app itself on the framework's event bus, registered as the app's
    /// `with_events` registers them: `events.listen(..)`, or
    /// `events.discover(env!("CARGO_CRATE_NAME"))` for the `#[listener]` and `#[listener(queued)]`
    /// functions of a test crate.
    pub fn events(
        mut self,
        f: impl Fn(&mut laravel::event::Dispatcher) + Send + Sync + 'static,
    ) -> Self {
        self.events.push(Arc::new(f));
        self
    }

    /// The app's own configuration of the framework's error handler, registered as the app's
    /// `with_errors` registers it, after Oxleaf's provider: for example a reporter that records
    /// what the app reports.
    pub fn errors(
        mut self,
        f: impl Fn(&mut laravel::errors::Errors) + Send + Sync + 'static,
    ) -> Self {
        self.errors.push(Arc::new(f));
        self
    }

    /// A user with role assignments, created through `oxleaf::auth::provision` once the app has
    /// booted and before it is returned: active, with the password `FIXTURE_PASSWORD`, created
    /// at the app clock's time, its identifier `fixture_id("user.<fixture name>")`. The builder
    /// panics when provisioning refuses the user.
    pub fn user(mut self, user: SeedUser) -> Self {
        self.users.push(user);
        self
    }

    /// No storage disk `oxleaf-assets`: the app's own configuration removes it after the provider's
    /// `config` ran, as an app whose own `filesystems` section has no such disk does.
    pub fn without_asset_disk(mut self) -> Self {
        self.asset_disk = AssetDisk::Without;
        self
    }

    /// The app's own disk `oxleaf-assets`, set by the app's own configuration after the provider's
    /// `config` ran, in place of the provider's default local disk.
    pub fn asset_disk(mut self, disk: impl Into<laravel::config::filesystems::DiskConfig>) -> Self {
        self.asset_disk = AssetDisk::Own(Box::new(disk.into()));
        self
    }

    /// The framework's storage fake in place of the disk `oxleaf-assets`
    /// (`laravel::storage::fake`), installed while the app is built and before anything resolves a
    /// disk; the seed's asset objects are copied into it and the record of the app's asset `Faults`
    /// is cleared. Not with [`reuse`](Self::reuse), which keeps the per-test directory.
    pub fn fake_asset_disk(mut self) -> Self {
        self.fake_asset_disk = true;
        self
    }

    /// A further framework service provider of the app, added after `OxleafServiceProvider`, as an
    /// app adds a package's provider with `with_providers`: an extension's migrations, commands
    /// and routes. Its migrations run on the app's database (`migrate --force`) once the app has
    /// booted, before the builder provisions its users and returns it; with
    /// [`reuse`](Self::reuse) only the migrations that have not run yet do.
    pub fn provider(mut self, p: impl laravel::foundation::ServiceProvider + 'static) -> Self {
        self.providers.push(Box::new(move |providers| {
            providers.add(p);
        }));
        self
    }

    /// The renderer of the app when `configure` registers none. Without this call the app gets
    /// [`PropsJsonRenderer`](super::PropsJsonRenderer); an app built from `Fixture::Ux` or
    /// `Fixture::Bench10k` also gets the layout leaves `main_menu` (`/_data/main-menu`) and
    /// `settings` (`/_data/settings`) and the not-found page `NotFound`.
    ///
    /// An app whose renderer is an adapter with a middleware of its own runs that middleware in its
    /// `web` group, with the defaults and a root view that holds the page's head and body, as a
    /// site's app runs its own.
    pub fn renderer(mut self, r: impl crate::delivery::Renderer + 'static) -> Self {
        self.renderer = Some(Arc::new(r));
        self
    }

    /// No renderer at all, unless `configure` registers one: the app serves no site pages, as an
    /// app that never calls `Oxleaf::renderer`.
    pub fn without_renderer(mut self) -> Self {
        self.without_renderer = true;
        self
    }

    /// Further options on the `Delivery` value that `Oxleaf::renderer` returned: layout leaves,
    /// props extensions, the not-found page, the transform of the sharing image, the sitemap page
    /// size. They run after the renderer is registered, in the order of the calls.
    pub fn delivery(
        mut self,
        f: impl Fn(&mut crate::delivery::Delivery) + Send + Sync + 'static,
    ) -> Self {
        self.delivery.push(Arc::new(f));
        self
    }

    /// The admin bundle to serve (`AdminBundle::from_dir` on an empty or hand-made directory).
    /// Default: the embedded one.
    pub fn admin_bundle(mut self, bundle: crate::admin::AdminBundle) -> Self {
        self.admin_bundle = Some(bundle);
        self
    }

    /// Removes the framework's global `SecurityHeaders` middleware, as an app does whose proxy sets
    /// the security headers or that moves the middleware into the `web` and `api` groups
    /// (`laravel-rust-0.4.0/docs/middleware.md`, "Security headers").
    pub fn without_security_headers(mut self) -> Self {
        self.without_security_headers = true;
        self
    }

    /// View files of the app, for the framework's view layer: each written below `resources/views/`
    /// of the app's own base path, as `views(&[("page.html", "<h1>{{ leaf.title }}</h1>")])`. A
    /// path uses `/` for directories (`blocks/quote.html` is the view `blocks.quote`). A later file
    /// with the same path replaces an earlier one.
    pub fn views(mut self, files: &[(&str, &str)]) -> Self {
        for (path, contents) in files {
            self.views.retain(|(known, _)| known != path);
            self.views
                .push(((*path).to_owned(), (*contents).to_owned()));
        }
        self
    }

    /// Every file below `directory`, such as an app's own `resources/views`, as view files of the
    /// app ([`views`](Self::views)), with their paths relative to `directory`.
    ///
    /// # Panics
    ///
    /// Panics when the directory cannot be read or holds a file that is not UTF-8.
    pub fn views_from(self, directory: impl AsRef<Path>) -> Self {
        let files = paths::files_below(directory.as_ref());
        let pairs: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, contents)| (path.as_str(), contents.as_str()))
            .collect();
        self.views(&pairs)
    }

    /// Switches the page adapter's server-side rendering on and points it at a stub sidecar of
    /// this app's own, which records the component of every page it is asked to render
    /// ([`TestApp::ssr_requests`]) and answers with the page object and an app element that names
    /// the component. The app runs the adapter's middleware in its `web` group. Without the
    /// adapter's cargo feature nothing renders on the server and the stub records nothing.
    pub fn ssr_stub(mut self) -> Self {
        self.ssr_stub = true;
        self
    }

    fn add_route(mut self, method: &str, path: &str, answer: Answer, admin_origin: bool) -> Self {
        let method = Method::from_bytes(method.as_bytes())
            .unwrap_or_else(|_| panic!("{method:?} is not an HTTP method"));
        self.routes.push(Route {
            method,
            path: path.to_owned(),
            answer,
            admin_origin,
        });
        self
    }

    /// Builds the app.
    ///
    /// # Panics
    ///
    /// Panics with the boot error when the app does not boot; with
    /// `OXLEAF_TEST_DB must be "sqlite" or "postgres"` when that variable holds another value;
    /// and with `OXLEAF_TEST_PG_URL is not set; run: pnpm harness pg start` when a Postgres app
    /// finds that variable unset.
    pub async fn build(self) -> TestApp {
        match self.try_build().await {
            Ok(app) => app,
            Err(failure) => panic!("{}", failure.message),
        }
    }

    /// Builds the app, or returns why it does not boot.
    ///
    /// # Errors
    ///
    /// Returns the boot error.
    ///
    /// # Panics
    ///
    /// Panics as [`build`](Self::build) does for the two database variables.
    pub async fn try_build(self) -> Result<TestApp, BootFailure> {
        assert!(
            !(self.fake_asset_disk && self.reuse.is_some()),
            "fake_asset_disk cannot be combined with reuse, which keeps the per-test directory"
        );
        let (database, assets, directory, names, seed) = match &self.reuse {
            Some(store) => {
                let database = Arc::clone(&store.database);
                let directory =
                    Directory::create(&format!("t_{}_{}", database.id(), paths::random_hex()));
                (
                    database,
                    Arc::clone(&store.assets),
                    directory,
                    store.names.clone(),
                    store.seed,
                )
            }
            None => {
                let database =
                    TestDb::create(self.db.unwrap_or_else(current_db), self.seed, self.purpose)
                        .await;
                let assets = AssetDirectory::create(database.id(), database.assets_template());
                let directory = Directory::create(&format!("t_{}", database.id()));
                let names = match self.seed {
                    Some(seed) => seed.names().await,
                    None => Known::default(),
                };
                (
                    Arc::new(database),
                    Arc::new(assets),
                    directory,
                    names,
                    self.seed,
                )
            }
        };

        write_views(&directory.0, &self.views);

        // `configure` runs once, here: the default site origins need the site handles before the
        // app exists, and the provider takes the finished registration.
        let mut registration = Oxleaf::new();
        if let Some(configure) = &self.configure {
            configure(&mut registration);
        }
        add_delivery(
            &mut registration,
            self.renderer.clone(),
            self.without_renderer,
            self.registration_of,
            &self.delivery,
        );
        let page_middleware = self.ssr_stub
            || registration
                .delivery
                .renderer()
                .is_some_and(|renderer| crate::render::kit::has_page_middleware(renderer.name()));
        let ssr = self.ssr_stub.then(|| {
            let stub = super::ssr::SsrStub::start();
            stub.point_app_at(&directory.0);
            stub
        });

        // With `OXLEAF_FIXTURE` the provider registers the fixture's sites instead of the
        // registration's, and they get the fixture's default origins.
        let mut chosen = default_environment();
        chosen.extend(self.env.iter().cloned());
        let test_mode = last_value(&chosen, "OXLEAF_TEST_MODE") == Some("1");
        let switched = last_value(&chosen, "OXLEAF_FIXTURE")
            .filter(|_| test_mode)
            .and_then(|name| super::FixtureRegistration::from_name(name.trim()));
        let site_defaults = match switched {
            Some(fixture) => {
                let mut sites = Oxleaf::new();
                fixture.configure(&mut sites);
                site_defaults(&sites, &self.env, Some(fixture.seed()))
            }
            None => site_defaults(&registration, &self.env, self.registration_of),
        };

        let mut environment = default_environment();
        environment.extend(site_defaults);
        environment.push((
            "OXLEAF_ASSETS_LOCAL_ROOT".to_owned(),
            assets.0.to_string_lossy().into_owned(),
        ));
        if ssr.is_some() {
            let (name, value) = crate::render::kit::SSR_ON;
            environment.push((name.to_owned(), value.to_owned()));
        }
        environment.extend(self.env);
        environment.extend(database_environment(database.db(), &database.url()));
        let built_with = environment.clone();

        // The kit captures every event first, then hands it to the test's listeners. A test-mode
        // reset empties the capture.
        let events = Arc::new(Mutex::new(Vec::new()));
        let capture = Arc::clone(&events);
        let emptied = Arc::clone(&events);
        let mut provider = OxleafServiceProvider::with_registration(registration);
        if let Some(bundle) = self.admin_bundle.clone() {
            provider = provider.admin_bundle(bundle);
        }
        let mut provider = provider
            .seeded(seed)
            .on_reset(Arc::new(move || {
                emptied
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clear();
            }))
            .observe(Arc::new(move |event: &dyn ContentEvent| {
                capture
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(CapturedEvent::of(event));
            }));
        for listener in self.listeners {
            provider = provider.observe(listener);
        }
        let migrates = !self.providers.is_empty();
        let app = create(
            &directory,
            environment,
            provider,
            AppParts {
                routes: self.routes,
                routing: self.routing,
                events: self.events,
                errors: self.errors,
                asset_disk: self.asset_disk,
                providers: self.providers,
                page_middleware,
                security_headers: !self.without_security_headers,
            },
        )
        // Boot check 1 is the framework's: a refused variable stops the app's creation with its
        // environment error (`StartupError::Env`), a failure like any other of the creation.
        .map_err(|error| BootFailure::new(error.to_string(), None))?;
        app.boot()
            .await
            .map_err(|error| BootFailure::new(boot_message(&error), Some(&error)))?;
        // The database came from a template that only Oxleaf's migrations built, so the further
        // providers' migrations run now; those that already ran are skipped.
        if migrates {
            let result = app.command_args(["migrate", "--force"]).await;
            if result.exit_code() != 0 {
                return Err(BootFailure::new(
                    format!(
                        "the migrations of the app's providers failed: `migrate --force` exited \
                         with {}\n{}\n{}",
                        result.exit_code(),
                        result.output(),
                        result.error_output()
                    ),
                    None,
                ));
            }
        }
        if self.fake_asset_disk {
            let install: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> =
                Box::pin(install_fake_asset_disk(&app, &assets.0, test_mode));
            install.await;
        }
        // Every app the kit builds records image and poster jobs instead of pushing it; the fake is
        // active while the app lives.
        let jobs: Arc<QueuedJobs> = if test_mode {
            app.resolve::<QueuedJobs>().await.into()
        } else {
            Arc::new(QueuedJobs::default())
        };
        let fake = app
            .scope(async || {
                laravel::queue::fake()
                    .only::<crate::asset::GenerateTransforms>()
                    .only::<crate::embed::CopyEmbedPoster>()
            })
            .await;
        jobs.install(fake);
        let (clock, mailbox, faults) = if test_mode {
            let clock = TestAppClock {
                clock: app.resolve::<TestClock>().await,
                app: app.clone(),
            };
            // Both clocks start at the same instant.
            clock.travel();
            (
                Some(clock),
                Some(app.resolve::<Mailbox>().await.into()),
                Some(app.resolve::<FaultRegistry>().await.into()),
            )
        } else {
            (None, None, None)
        };
        // The provider registers the sites and builds the storage whenever the app boots.
        let sites: Arc<SiteRegistry> = app.resolve::<SiteRegistry>().await.into();
        let storage: Arc<dyn Storage> = app.resolve::<dyn Storage>().await.into();

        let mut names = names;
        for user in &self.users {
            let symbolic = user.symbolic_name();
            let id = super::fixture_id(&symbolic);
            users::provision_user(
                &storage,
                &sites,
                UserId::from_uuid(id).expect("a fixture id is never nil"),
                user,
                UserStatus::Active,
                Some(super::ux::FIXTURE_PASSWORD),
                None,
            )
            .await;
            names.names.insert(symbolic, id);
            names.know_user(id, user);
        }

        Ok(TestApp {
            inner: Arc::new(Inner {
                app,
                clock,
                mailbox,
                faults,
                sites,
                storage,
                names: Mutex::new(names),
                events,
                _directory: directory,
                database,
                assets,
                seed,
                registration_of: self.registration_of,
                environment: built_with,
                statement_listener: Once::new(),
                contract: Mutex::new(None),
                jobs,
                ssr,
            }),
        })
    }
}

/// Writes the view files below `resources/views/` of an app's base path.
fn write_views(base: &Path, files: &[(String, String)]) {
    let root = base.join("resources").join("views");
    for (path, contents) in files {
        let file = root.join(path);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)
                .unwrap_or_else(|error| panic!("cannot create {}: {error}", parent.display()));
        }
        std::fs::write(&file, contents)
            .unwrap_or_else(|error| panic!("cannot write {}: {error}", file.display()));
    }
}

/// The kit's delivery registration: the test's renderer, or `PropsJsonRenderer`, when `configure`
/// registered none and the test did not opt out; for a fixture's registration also the fixture's
/// layout leaves and not-found page (`not-found` for the template adapter, `NotFound` for every
/// other renderer); then the test's own options.
fn add_delivery(
    registration: &mut Oxleaf,
    renderer: Option<Arc<dyn crate::delivery::Renderer>>,
    without_renderer: bool,
    fixture: Option<Fixture>,
    options: &[DeliveryOptions],
) {
    if registration.delivery.renderer().is_none() && !without_renderer {
        let renderer = renderer.unwrap_or_else(|| Arc::new(super::PropsJsonRenderer::new()));
        let not_found = crate::render::kit::not_found_page(renderer.name());
        registration.delivery.set_renderer(renderer);
        if fixture.is_some() {
            registration
                .delivery
                .layout_leaf("main_menu", "/_data/main-menu")
                .layout_leaf("settings", "/_data/settings")
                .not_found_page(not_found);
        }
    }
    for option in options {
        option(&mut registration.delivery);
    }
}

/// The message of a boot error: its cause. The framework wraps the error a provider's `boot`
/// returns under its context line, `` booting `<provider>` failed ``, so the cause is Oxleaf's own
/// message, which starts with `oxleaf: `, with its own causes after it.
fn boot_message(error: &laravel::Error) -> String {
    let causes: Vec<String> = error.chain().skip(1).map(ToString::to_string).collect();
    if causes.is_empty() {
        error.to_string()
    } else {
        causes.join(": ")
    }
}

/// The defaults of every app the kit builds, unless the test overrides them. A default arrives with
/// the module it belongs to.
fn default_environment() -> Vec<(String, String)> {
    [
        ("OXLEAF_TEST_MODE", "1"),
        ("APP_ENV", "testing"),
        ("APP_KEY", TEST_APP_KEY),
        ("APP_URL", TEST_APP_URL),
        ("OXLEAF_ADMIN_URL", TEST_APP_URL),
        ("OXLEAF_ADMIN_POLL_INTERVAL_MS", "1000"),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
}

/// The default origin of every site whose variable the test does not set: the sites of the first
/// site group get `http://localhost:8000`, those of the n-th further group
/// `http://group<n>.localhost:8000` (the second group's sites `http://group1.localhost:8000`),
/// unless the registration is a fixture's that gives the site its own (`brand-b-en` of the UX
/// fixture: `http://brand-b.localhost:8000`). A site whose handle is not a type handle gets none:
/// the provider does not read its variable.
fn site_defaults(
    registration: &Oxleaf,
    set: &[(String, String)],
    fixture: Option<Fixture>,
) -> Vec<(String, String)> {
    let mut defaults: Vec<(String, String)> = Vec::new();
    for (n, group) in registration.site_groups().iter().enumerate() {
        let origin = match n {
            0 => TEST_APP_URL.to_owned(),
            n => format!("http://group{n}.localhost:8000"),
        };
        for site in group.sites() {
            if !crate::site::is_type_handle(site.handle()) {
                continue;
            }
            let variable = crate::site::url_variable(site.handle());
            let named = |(name, _): &(String, String)| *name == variable;
            if !set.iter().any(named) && !defaults.iter().any(named) {
                let own = fixture.and_then(|fixture| fixture.origin(site.handle()));
                defaults.push((variable, own.map_or_else(|| origin.clone(), str::to_owned)));
            }
        }
    }
    defaults
}

/// The registration of the app that builds a template: one site group with one site, because an app
/// without a site group does not boot (`site.no_groups`), and the default role `admin` of the test
/// schemas, because an app in which no role holds `users.manage` does not boot. The migrations do
/// not depend on the registration.
fn template_registration() -> Oxleaf {
    let mut registration = Oxleaf::new();
    registration.site_group("template", |group| {
        group.site("template", |site| site.locale("en"));
    });
    registration.role(crate::auth::Role::test_admin());
    registration
}

/// The variables that point the framework's default connection at one database.
fn database_environment(db: Db, url: &str) -> Vec<(String, String)> {
    vec![
        ("DB_CONNECTION".to_owned(), db.name().to_owned()),
        ("DATABASE_URL".to_owned(), url.to_owned()),
    ]
}

/// The value a later entry gives a variable wins, as it does in the app.
fn last_value<'a>(environment: &'a [(String, String)], key: &str) -> Option<&'a str> {
    environment
        .iter()
        .rev()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

/// What the app itself adds beside Oxleaf's provider.
struct AppParts {
    routes: Vec<Route>,
    routing: Vec<AppRouting>,
    events: Vec<AppEvents>,
    errors: Vec<AppErrors>,
    asset_disk: AssetDisk,
    providers: Vec<AppProvider>,
    /// Whether the app runs the page adapter's middleware in its `web` group.
    page_middleware: bool,
    /// Whether the framework's global `SecurityHeaders` middleware stays in the app.
    security_headers: bool,
}

impl AppParts {
    fn none() -> AppParts {
        AppParts {
            routes: Vec::new(),
            routing: Vec::new(),
            events: Vec::new(),
            errors: Vec::new(),
            asset_disk: AssetDisk::Default,
            providers: Vec::new(),
            page_middleware: false,
            security_headers: true,
        }
    }
}

/// Installs the framework's storage fake for the disk `oxleaf-assets` of a booted app that has not
/// resolved a disk yet, copies the files of the app's asset directory into it, and clears the
/// record of the app's asset `Faults`.
async fn install_fake_asset_disk(app: &Application, root: &Path, test_mode: bool) {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let key = path
                .strip_prefix(root)
                .expect("below the root")
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            files.push((key, bytes));
        }
    }
    app.scope(async || {
        let disk = laravel::storage::fake(crate::asset::AssetStore::DISK)
            .unwrap_or_else(|error| panic!("the asset disk's fake cannot be installed: {error:#}"));
        for (key, bytes) in files {
            let put: std::pin::Pin<
                Box<dyn std::future::Future<Output = laravel::Result<()>> + Send>,
            > = Box::pin(disk.put(&key, bytes));
            put.await
                .unwrap_or_else(|error| panic!("cannot copy {key} to the fake disk: {error:#}"));
        }
    })
    .await;
    if test_mode {
        app.resolve::<crate::asset::testing::Faults>().await.clear();
    }
}

/// Assembles the framework application, with no `with_auth` call: Oxleaf needs no auth wiring in
/// the app. Not async: the framework's builder holds callbacks that cannot move between threads,
/// and it must not live across an await of the kit's futures.
fn create(
    directory: &Directory,
    environment: Vec<(String, String)>,
    provider: OxleafServiceProvider,
    parts: AppParts,
) -> Result<Application, StartupError> {
    let AppParts {
        routes,
        routing: app_routing,
        events: app_events,
        errors: app_errors,
        asset_disk,
        providers: app_providers,
        page_middleware,
        security_headers,
    } = parts;
    Application::configure()
        .for_testing(&directory.0)
        .with_envs(environment)
        .with_providers(move |providers| {
            providers.add(provider);
            for add in app_providers {
                add(providers);
            }
        })
        .with_config(move |config, _| match asset_disk {
            AssetDisk::Default => {}
            AssetDisk::Without => {
                config
                    .filesystems
                    .disks
                    .remove(crate::asset::AssetStore::DISK);
            }
            AssetDisk::Own(disk) => {
                config
                    .filesystems
                    .add_disk(crate::asset::AssetStore::DISK, *disk);
            }
        })
        .with_middleware(move |middleware, _| {
            if page_middleware {
                crate::render::kit::add_page_middleware(middleware);
            }
            if !security_headers {
                middleware.remove::<laravel::http::middleware::SecurityHeaders>();
            }
        })
        .with_events(move |events, _| {
            for listeners in &app_events {
                listeners(events);
            }
        })
        .with_errors(move |errors, _| {
            for configure in &app_errors {
                configure(errors);
            }
        })
        .with_routing(move |routing, config| {
            routing.health(HEALTH_PATH);
            // The routes of `admin_route` sit where the system routes sit: in the route domain of
            // the admin's host, behind `AdminOrigin`.
            let admin_origin = config.section::<OxleafConfig>().admin_origin().to_owned();
            let (system, own): (Vec<Route>, Vec<Route>) =
                routes.into_iter().partition(|route| route.admin_origin);
            routing.routes(move |router| {
                for route in own {
                    register_route(router, route);
                }
                crate::site::admin_routes(router, &admin_origin, |router| {
                    for route in system {
                        register_route(router, route).middleware(AdminOrigin);
                    }
                });
            });
            for routes in &app_routing {
                routes(routing);
            }
        })
        .try_create()
}

/// Registers a route of the kit.
fn register_route(router: &mut Router, route: Route) -> &mut laravel::routing::Route {
    let Route {
        method,
        path,
        answer,
        admin_origin: _,
    } = route;
    router.on(&[method], &path, move |request: Request| {
        let answer = answer.clone();
        async move { respond(&answer, &request) }
    })
}

/// The response of a kit route, with the app clock and the URL as the handler saw them.
fn respond(answer: &Answer, request: &Request) -> Response {
    let response = match answer {
        Answer::Fixed { status, body } => Response::new(*body).with_status(*status),
        Answer::Json(compute) => Response::new(compute().to_string())
            .with_header(header::CONTENT_TYPE, "application/json"),
    };
    let now = crate::time::wire(crate::clock::now());
    response
        .with_header(NOW_HEADER, now)
        .with_header(URL_HEADER, request.full_url())
}

/// Runs every migration on the database at `url`: how a template is built. The app has the minimal
/// registration of [`template_registration`]; the migrations are the ones the provider registers.
///
/// # Panics
///
/// Panics when the app does not boot or `migrate` fails.
pub(crate) async fn migrate(db: Db, url: &str) {
    let directory = Directory::create(&format!("template_{}", paths::random_hex()));
    let registration = template_registration();
    let mut environment = default_environment();
    environment.extend(site_defaults(&registration, &[], None));
    environment.extend(database_environment(db, url));
    let app = create(
        &directory,
        environment,
        OxleafServiceProvider::with_registration(registration),
        AppParts::none(),
    )
    .unwrap_or_else(|error| panic!("the template's app cannot be created: {error}"));

    let result = app.command_args(["migrate", "--force"]).await;
    assert!(
        result.exit_code() == 0,
        "building a template: `migrate --force` exited with {}\n{}\n{}",
        result.exit_code(),
        result.output(),
        result.error_output()
    );
    // Every session must be gone before the template is renamed and copied.
    app.resolve::<laravel::db::DatabaseManager>()
        .await
        .shutdown()
        .await;
}

/// Loads a seed into the database at `url`, whose migrations have run, and its asset objects into
/// the directory `assets`: the second step of building a seed's template. The app has the seed's
/// registration and its default origins, in test mode; the seed writes through its storage.
///
/// # Panics
///
/// Panics when the app does not boot or the seed cannot be stored.
pub(crate) async fn load_seed(db: Db, url: &str, seed: Fixture, assets: &Path) {
    let directory = Directory::create(&format!("template_{}", paths::random_hex()));
    let mut registration = Oxleaf::new();
    seed.configure(&mut registration);
    let mut environment = default_environment();
    environment.extend(site_defaults(&registration, &[], Some(seed)));
    environment.push((
        "OXLEAF_ASSETS_LOCAL_ROOT".to_owned(),
        assets.to_string_lossy().into_owned(),
    ));
    environment.extend(database_environment(db, url));
    let app = create(
        &directory,
        environment,
        OxleafServiceProvider::with_registration(registration),
        AppParts::none(),
    )
    .unwrap_or_else(|error| panic!("the {} seed's app cannot be created: {error}", seed.name()));
    app.boot()
        .await
        .unwrap_or_else(|error| panic!("the {} seed's app does not boot: {error:#}", seed.name()));

    let clock = app.resolve::<TestClock>().await;
    let names = Names::default();
    let mut writer = SeedWriter::new(
        Target {
            storage: app.resolve::<dyn Storage>().await.into(),
            clock: &clock,
            app: None,
            schema: app.resolve::<SchemaDescription>().await.into(),
            sites: app.resolve::<SiteRegistry>().await.into(),
            audit: app.resolve::<AuditLog>().await.into(),
        },
        &names,
    );
    // In the app's context: the asset library writes the seed's files to the app's asset disk.
    app.scope(async || seed.load(&mut writer).await).await;
    drop(writer);
    // The fixture snapshot, so a test-mode reset of an app copied from this template restores the
    // seed: on Postgres the schema `oxleaf_snapshot`, which every copy of the template holds. On
    // SQLite each copy gets the template file itself as its snapshot (`database.rs`).
    if db == Db::Postgres {
        let manager = app.resolve::<laravel::db::DatabaseManager>().await;
        let connection = manager
            .default_connection()
            .unwrap_or_else(|error| panic!("the {} seed's database: {error:#}", seed.name()));
        let base_path = app.config().app.base_path.clone();
        super::snapshot::write_database(crate::storage::Backend::Postgres, &connection, &base_path)
            .await
            .unwrap_or_else(|error| {
                panic!(
                    "the {} seed's snapshot cannot be written: {error:#}",
                    seed.name()
                )
            });
    }
    // Every session must be gone before the template is renamed and copied.
    app.resolve::<laravel::db::DatabaseManager>()
        .await
        .shutdown()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>(_: &T) {}

    #[test]
    fn the_futures_of_the_kit_can_move_between_threads() {
        // Never polled: the futures only have to be `Send`.
        assert_send(&TestApp::builder().build());
        assert_send(&TestApp::builder().try_build());
        assert_send(&migrate(Db::Sqlite, "sqlite::memory:"));
        assert_send(&load_seed(
            Db::Sqlite,
            "sqlite::memory:",
            Fixture::Ux,
            Path::new("unused"),
        ));
        assert_send(&TestApp::fixture(Fixture::Ux));
        fn uses(app: &TestApp) {
            assert_send(&app.command(&["list"]));
            assert_send(&app.request("GET", "/").send());
            assert_send(&async { app.database().query("SELECT 1", &[]).await });
            assert_send(&async { app.database().count("migrations").await });
            assert_send(&async {
                let mut seed = app.seed();
                seed.publish("leaf.x", "x-en", super::super::seed::By::User("user.x"))
                    .await;
            });
            let acting = app.as_system();
            assert_send(&acting.dispatch_json("note_touch", serde_json::json!({})));
            assert_send(&acting.read_json("audit_list", serde_json::json!({})));
        }
        let _ = uses;
    }

    #[test]
    fn a_later_value_of_a_variable_wins() {
        let mut environment = default_environment();
        assert_eq!(last_value(&environment, "OXLEAF_TEST_MODE"), Some("1"));
        assert_eq!(
            last_value(&environment, "APP_URL"),
            Some("http://localhost:8000")
        );
        assert_eq!(
            last_value(&environment, "OXLEAF_ADMIN_URL"),
            Some("http://localhost:8000")
        );
        assert_eq!(last_value(&environment, "APP_ENV"), Some("testing"));
        assert_eq!(last_value(&environment, "OXLEAF_TEST_NOW"), None);

        environment.push(("OXLEAF_TEST_MODE".to_owned(), "0".to_owned()));
        assert_eq!(last_value(&environment, "OXLEAF_TEST_MODE"), Some("0"));
    }

    #[test]
    fn the_sites_get_default_origins_unless_the_test_names_their_variables() {
        let mut registration = Oxleaf::new();
        registration
            .site_group("first", |group| {
                group
                    .site("first-en", |site| site.locale("en"))
                    .site("first-nl", |site| site.locale("nl").prefix("/nl"));
            })
            .site_group("second", |group| {
                group.site("second-en", |site| site.locale("en"));
            })
            .site_group("third", |group| {
                group
                    .site("third-en", |site| site.locale("en"))
                    .site("Not_A_Handle", |site| site.locale("en"));
            });
        // The test names `first-nl`'s variable, with the empty value that leaves it unset.
        let set = vec![(crate::site::url_variable("first-nl"), String::new())];

        let defaults = site_defaults(&registration, &set, None);

        let expected = [
            ("first-en", "http://localhost:8000"),
            ("second-en", "http://group1.localhost:8000"),
            ("third-en", "http://group2.localhost:8000"),
        ];
        assert_eq!(
            defaults,
            expected.map(|(site, value)| (crate::site::url_variable(site), value.to_owned()))
        );
    }

    #[test]
    fn the_test_key_is_32_bytes() {
        // "oxleaf-fixed-test-key-0123456789" in base64, as the framework's `APP_KEY` wants it.
        assert_eq!(TEST_APP_KEY.strip_prefix("base64:").map(str::len), Some(44));
    }
}
