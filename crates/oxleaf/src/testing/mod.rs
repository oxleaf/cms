//! The test kit (docs/spec/harness.md sections 3 and 4). It exists only with the cargo feature
//! `testing`.
//!
//! This is test support code: public, so that fixture apps and site developers can use it, but
//! outside any stability promise.
//!
//! ```ignore
//! use oxleaf::testing::TestApp;
//!
//! #[laravel::test]
//! async fn the_app_answers() {
//!     let app = TestApp::builder()
//!         .configure(|ox| {
//!             ox.site_group("main", |group| {
//!                 group.site("main-en", |site| site.locale("en"));
//!             });
//!         })
//!         .route("GET", "/ping", 200, "pong")
//!         .build()
//!         .await;
//!
//!     assert_eq!(app.request("GET", "/ping").send().await.text(), "pong");
//! }
//! ```
//!
//! Every app the kit builds has its own database, copied from a template with every migration
//! run, and its own clock. The database is removed when the last handle of the app is dropped.
//! A site whose `OXLEAF_SITE_<HANDLE>_URL` the test does not set gets a default origin
//! (docs/spec/harness.md 4.2).
//! The kit needs a Tokio runtime with the I/O and time drivers, such as the one of
//! `#[laravel::test]`.
//!
//! Each build slice adds the methods that its module makes possible; a method whose module does
//! not exist yet is absent.

mod app;
pub mod bench;
pub mod compile_fail;
mod database;
mod outcome;
mod paths;
mod query;
mod request;
pub mod ux;

pub use self::app::{BootFailure, CommandOutput, TestApp, TestAppBuilder};
pub use self::outcome::outcome;
pub use self::query::TestDatabase;
pub use self::request::{TestRequest, TestResponse};
/// The now of the fixtures: where the clock of every app the kit builds starts.
pub use crate::clock::FIXTURE_NOW;

/// The environment variable that selects the database of every app the kit builds in a process.
const TEST_DB_VARIABLE: &str = "OXLEAF_TEST_DB";

/// The two databases every `rust`, `cli`, `mcp` and `bench` check runs on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Db {
    Sqlite,
    Postgres,
}

impl Db {
    /// The name the harness uses for the database: `sqlite` or `postgres`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
        }
    }
}

/// The database `OXLEAF_TEST_DB` selects: `sqlite` (also when the variable is not set) or
/// `postgres`.
///
/// # Panics
///
/// Panics with `OXLEAF_TEST_DB must be "sqlite" or "postgres"` for any other value.
#[must_use]
pub fn current_db() -> Db {
    match std::env::var_os(TEST_DB_VARIABLE) {
        None => Db::Sqlite,
        Some(value) => match value.to_str() {
            Some("sqlite") => Db::Sqlite,
            Some("postgres") => Db::Postgres,
            _ => panic!(r#"OXLEAF_TEST_DB must be "sqlite" or "postgres""#),
        },
    }
}

/// Starts the test of an AC tagged `@sqlite` or `@postgres`: in the run on the other database it
/// prints `oxleaf-skip: db` to standard error and returns from the test.
///
/// ```ignore
/// oxleaf::testing::skip_unless_db!(Db::Postgres);
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __oxleaf_skip_unless_db {
    ($db:expr $(,)?) => {
        if $crate::testing::current_db() != $db {
            ::std::eprintln!("oxleaf-skip: db");
            return;
        }
    };
}

/// Starts the test of an AC tagged `@outcome(...)`: when the experiment's result file is missing
/// or records another value, it prints `oxleaf-skip: outcome` to standard error and returns from
/// the test.
///
/// ```ignore
/// oxleaf::testing::skip_unless_outcome!("image-formats", "avif", "on");
/// oxleaf::testing::skip_unless_outcome!("inertia-dual", "spa");
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __oxleaf_skip_unless_outcome {
    ($experiment:expr, $value:expr $(,)?) => {
        if $crate::testing::outcome($experiment, ::std::option::Option::None).as_deref()
            != ::std::option::Option::Some($value)
        {
            ::std::eprintln!("oxleaf-skip: outcome");
            return;
        }
    };
    ($experiment:expr, $key:expr, $value:expr $(,)?) => {
        if $crate::testing::outcome($experiment, ::std::option::Option::Some($key)).as_deref()
            != ::std::option::Option::Some($value)
        {
            ::std::eprintln!("oxleaf-skip: outcome");
            return;
        }
    };
}

#[doc(inline)]
pub use crate::__oxleaf_skip_unless_db as skip_unless_db;
#[doc(inline)]
pub use crate::__oxleaf_skip_unless_outcome as skip_unless_outcome;
