//! Building an app in a test (docs/spec/harness.md 4.2) and the handle to it (4.3).

use std::path::PathBuf;
use std::sync::Arc;

use laravel::Application;
use laravel::container::Inject;
use laravel::foundation::StartupError;
use laravel::http::{Method, Request, Response};
use laravel::testing::MakesConsoleRequests;

use super::database::TestDb;
use super::query::TestDatabase;
use super::request::TestRequest;
use super::{Db, current_db, paths};
use crate::clock::TestClock;
use crate::{Oxleaf, OxleafServiceProvider};

/// The fixed test key of every app the kit builds: the 32 bytes `oxleaf-fixed-test-key-0123456789`.
/// The Playwright workers' apps use the same value (`TEST_APP_KEY` in `tests/harness/lib/worker.ts`).
const TEST_APP_KEY: &str = "base64:b3hsZWFmLWZpeGVkLXRlc3Qta2V5LTAxMjM0NTY3ODk=";

/// `APP_URL` and `OXLEAF_ADMIN_URL` of every app the kit builds, unless the test sets another.
const TEST_APP_URL: &str = "http://localhost:8000";

/// The headers in which a route registered with [`TestAppBuilder::route`] answers the app clock
/// and the URL of the request as the app saw it.
const NOW_HEADER: &str = "oxleaf-test-now";
const URL_HEADER: &str = "oxleaf-test-url";

type Configure = Arc<dyn Fn(&mut Oxleaf) + Send + Sync>;

/// An app built for one test: a shared handle. The app ends when the last clone is dropped;
/// its database is removed then.
#[derive(Clone)]
pub struct TestApp {
    inner: Arc<Inner>,
}

struct Inner {
    // Dropped in this order: the app with its connection pool first, then its database.
    app: Application,
    /// `None` when the test switched test mode off.
    clock: Option<Inject<TestClock>>,
    _directory: Directory,
    database: TestDb,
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
    db: Option<Db>,
    env: Vec<(String, String)>,
    routes: Vec<Route>,
}

#[derive(Clone)]
struct Route {
    method: Method,
    path: String,
    status: u16,
    body: &'static str,
}

/// Why an app did not boot.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BootFailure {
    /// The full boot error text.
    pub message: String,
}

/// What a console command left behind.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl TestApp {
    /// Starts building an app. Without [`configure`](TestAppBuilder::configure) the app has an
    /// empty registration.
    pub fn builder() -> TestAppBuilder {
        TestAppBuilder {
            configure: None,
            db: None,
            env: Vec::new(),
            routes: Vec::new(),
        }
    }

    /// The database this app runs on.
    #[must_use]
    pub fn db(&self) -> Db {
        self.inner.database.db()
    }

    /// The app's clock. It stands at `FIXTURE_NOW` until the test moves it.
    ///
    /// # Panics
    ///
    /// Panics when the test built the app with test mode off (`OXLEAF_TEST_MODE` other than `1`):
    /// such an app runs on the system clock.
    #[must_use]
    pub fn clock(&self) -> &TestClock {
        self.inner.clock.as_deref().unwrap_or_else(|| {
            panic!("the app has no test clock: it was built with OXLEAF_TEST_MODE other than 1")
        })
    }

    /// Read access to the app's database.
    #[must_use]
    pub fn database(&self) -> TestDatabase {
        TestDatabase::new(self.clone())
    }

    /// A request to the app. It goes through the app's whole HTTP layer, global middleware
    /// included, without a socket. `path` is the path and query, such as `/about?page=2`.
    pub fn request(&self, method: &str, path: &str) -> TestRequest<'_> {
        TestRequest::new(self, method, path)
    }

    /// Runs a console command of this app, in the test's process: `app.command(&["migrate:status"])`.
    pub async fn command(&self, argv: &[&str]) -> CommandOutput {
        let result = self.inner.app.command_args(argv.iter().copied()).await;
        CommandOutput {
            exit_code: i32::from(result.exit_code()),
            stdout: result.output().to_owned(),
            stderr: result.error_output().to_owned(),
        }
    }

    /// The framework's application behind this handle.
    pub(crate) fn application(&self) -> &Application {
        &self.inner.app
    }
}

impl TestAppBuilder {
    /// The registration of the app, as a site writes it in `oxleaf.rs`.
    pub fn configure(mut self, f: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> Self {
        self.configure = Some(Arc::new(f));
        self
    }

    /// Use this database whatever `OXLEAF_TEST_DB` says (for tests of the kit itself).
    pub fn db(mut self, db: Db) -> Self {
        self.db = Some(db);
        self
    }

    /// An environment value for this app only: `OXLEAF_*`, `APP_ENV`, `APP_KEY`, `LOG_CHANNEL`, ...
    /// It wins over the kit's defaults. The database variables belong to the kit.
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
    pub fn route(mut self, method: &str, path: &str, status: u16, body: &'static str) -> Self {
        let method = Method::from_bytes(method.as_bytes())
            .unwrap_or_else(|_| panic!("{method:?} is not an HTTP method"));
        self.routes.push(Route {
            method,
            path: path.to_owned(),
            status,
            body,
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
        let database = TestDb::create(self.db.unwrap_or_else(current_db)).await;
        let directory = Directory::create(&format!("t_{}", database.id()));

        let mut environment = default_environment();
        environment.extend(self.env);
        environment.extend(database_environment(database.db(), &database.url()));
        let test_mode = last_value(&environment, "OXLEAF_TEST_MODE") == Some("1");

        let configure = self.configure;
        let provider = OxleafServiceProvider::new(move |oxleaf: &mut Oxleaf| {
            if let Some(configure) = &configure {
                configure(oxleaf);
            }
        });
        let app = create(&directory, environment, provider, self.routes).map_err(|error| {
            BootFailure {
                message: error.to_string(),
            }
        })?;
        app.boot().await.map_err(|error| BootFailure {
            message: format!("{error:#}"),
        })?;
        let clock = if test_mode {
            Some(app.resolve::<TestClock>().await)
        } else {
            None
        };

        Ok(TestApp {
            inner: Arc::new(Inner {
                app,
                clock,
                _directory: directory,
                database,
            }),
        })
    }
}

/// The defaults of every app the kit builds (docs/spec/harness.md 4.2), unless the test
/// overrides them. A default arrives with the module it belongs to.
fn default_environment() -> Vec<(String, String)> {
    [
        ("OXLEAF_TEST_MODE", "1"),
        ("APP_ENV", "testing"),
        ("APP_KEY", TEST_APP_KEY),
        ("APP_URL", TEST_APP_URL),
        ("OXLEAF_ADMIN_URL", TEST_APP_URL),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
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

/// Assembles the framework application. Not async: the framework's builder holds callbacks that
/// cannot move between threads, and it must not live across an await of the kit's futures.
fn create(
    directory: &Directory,
    environment: Vec<(String, String)>,
    provider: OxleafServiceProvider,
    routes: Vec<Route>,
) -> Result<Application, StartupError> {
    Application::configure()
        .for_testing(&directory.0)
        .with_envs(environment)
        .with_providers(move |providers| {
            providers.add(provider);
        })
        .with_routing(move |routing, _| {
            routing.routes(move |router| {
                for route in routes {
                    let Route {
                        method,
                        path,
                        status,
                        body,
                    } = route;
                    router.on(&[method], &path, move |request: Request| async move {
                        let now = crate::clock::now()
                            .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);
                        Response::new(body)
                            .with_status(status)
                            .with_header(NOW_HEADER, now)
                            .with_header(URL_HEADER, request.full_url())
                    });
                }
            });
        })
        .try_create()
}

/// Runs every migration on the database at `url`: how a template is built (section 3.4 rule 1).
/// The app has an empty registration; the migrations are the ones the provider registers.
///
/// # Panics
///
/// Panics when the app does not boot or `migrate` fails.
pub(crate) async fn migrate(db: Db, url: &str) {
    let directory = Directory::create(&format!("template_{}", paths::random_hex()));
    let mut environment = default_environment();
    environment.extend(database_environment(db, url));
    let app = create(
        &directory,
        environment,
        OxleafServiceProvider::new(|_| {}),
        Vec::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>(_: &T) {}

    #[test]
    fn the_futures_of_the_kit_can_move_between_threads() {
        // Never polled: the futures only have to be `Send` (harness.md 4.3 rule 9).
        assert_send(&TestApp::builder().build());
        assert_send(&TestApp::builder().try_build());
        assert_send(&migrate(Db::Sqlite, "sqlite::memory:"));
        fn uses(app: &TestApp) {
            assert_send(&app.command(&["list"]));
            assert_send(&app.request("GET", "/").send());
            assert_send(&async { app.database().query("SELECT 1", &[]).await });
            assert_send(&async { app.database().count("migrations").await });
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
    fn the_test_key_is_32_bytes() {
        // "oxleaf-fixed-test-key-0123456789" in base64, as the framework's `APP_KEY` wants it.
        assert_eq!(TEST_APP_KEY.strip_prefix("base64:").map(str::len), Some(44));
    }
}
