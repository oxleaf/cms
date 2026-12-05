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
//!             ox.role(oxleaf::testing::admin_role());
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
//! (docs/spec/harness.md 4.2). Every app wires the guard in its `with_auth` as `oxleaf:install`
//! writes it, unless the test builds it `without_guard()`.
//! The kit needs a Tokio runtime with the I/O and time drivers, such as the one of
//! `#[laravel::test]`.
//!
//! Each build slice adds the methods that its module makes possible; a method whose module does
//! not exist yet is absent.

mod app;
pub mod bench;
mod bin;
pub mod compile_fail;
mod database;
pub(crate) mod endpoints;
mod events;
pub mod faults;
mod ids;
pub(crate) mod mail;
mod mcp;
pub(crate) mod mode;
mod outcome;
mod paths;
mod query;
mod request;
pub mod seed;
mod snapshot;
mod storage;
mod users;
pub mod ux;

pub use self::app::{BootFailure, CommandOutput, TestApp, TestAppBuilder, TestStore};
pub use self::bin::{BinCommand, StdioProcess};
pub use self::events::CapturedEvent;
pub use self::ids::fixture_id;
pub use self::mail::CapturedMail;
pub use self::mcp::{
    LEGACY_VERSION, META_CLIENT_CAPABILITIES, META_PROTOCOL_VERSION, MODERN_VERSION, McpClient,
    McpResponse,
};
pub use self::outcome::outcome;
pub use self::query::TestDatabase;
pub use self::request::{TestRequest, TestResponse};
pub use self::storage::framework_execute;
pub use self::users::{Acting, SeedUser};
/// The password of every user the kit provisions as active (docs/spec/harness.md 7.4).
pub use self::ux::FIXTURE_PASSWORD;
/// The now of the fixtures: where the clock of every app the kit builds starts.
pub use crate::clock::FIXTURE_NOW;

/// The default role `admin` of the test schemas (docs/spec/content-model.md 13): every leaf
/// action and every capability. A registration needs a role that holds `users.manage` to boot
/// (docs/spec/editorial-access.md 12.1). An addition to the kit of docs/spec/harness.md 4.2.
#[must_use]
pub fn admin_role() -> crate::auth::Role {
    crate::auth::Role::test_admin()
}

/// The seeds that live in the crate (docs/spec/harness.md 7): `TestApp::fixture(Fixture::Ux)`.
///
/// `Bench10k` arrives with the query slice, which builds its seed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fixture {
    /// The UX fixture of docs/spec/admin-ux.md section 4 (harness.md 7.4).
    Ux,
}

impl Fixture {
    /// The seed's name: the prefix of its templates and the value of `OXLEAF_FIXTURE`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Fixture::Ux => "ux",
        }
    }

    /// The seed of a name: what `OXLEAF_FIXTURE` and `oxleaf:fixture:load` take.
    pub(crate) fn from_name(name: &str) -> Option<Fixture> {
        match name {
            "ux" => Some(Fixture::Ux),
            _ => None,
        }
    }

    /// The seed's now: where its writes end and where a test-mode reset puts the clock
    /// (docs/spec/harness.md 5.2 rule 5, 7.1 rule 5).
    pub(crate) fn now(self) -> chrono::DateTime<chrono::Utc> {
        match self {
            Fixture::Ux => {
                crate::clock::test_clock_start(None).expect("FIXTURE_NOW is an RFC 3339 UTC time")
            }
        }
    }

    /// The seed's registration.
    pub(crate) fn configure(self, ox: &mut crate::Oxleaf) {
        match self {
            Fixture::Ux => ux::configure(ox),
        }
    }

    /// The default origin the kit gives a site of the seed's registration, where it is not the
    /// one of a test schema (harness.md 4.2).
    pub(crate) fn origin(self, site: &str) -> Option<&'static str> {
        match (self, site) {
            (Fixture::Ux, "brand-b-en") => Some("http://brand-b.localhost:8000"),
            (Fixture::Ux, _) => None,
        }
    }

    /// Loads the seed's content through `writer`.
    pub(crate) async fn load(self, writer: &mut seed::SeedWriter<'_>) {
        match self {
            Fixture::Ux => ux::seed::load(writer).await,
        }
    }

    /// The symbolic names of the seed, with their UUIDs, and its users: the seed run through a
    /// writer that writes nothing, and every name of the seed's id map (`ux::fixture_ids`), the
    /// parts that load later included.
    pub(crate) async fn names(self) -> seed::Known {
        let names = seed::Names::default();
        self.load(&mut seed::SeedWriter::names_only(&names)).await;
        let mut known = names
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match self {
            Fixture::Ux => known.names.extend(ux::fixture_ids()),
        }
        known
    }
}

/// The environment variable that selects the database of every app the kit builds in a process.
const TEST_DB_VARIABLE: &str = "OXLEAF_TEST_DB";

/// The variables the test kit reads in its own process, never an app (docs/spec/starter-hosting.md
/// 8.1): not in the catalogue, and not reported as unknown by an app the kit builds.
pub(crate) const KIT_VARIABLES: [&str; 2] = [TEST_DB_VARIABLE, database::PG_URL_VARIABLE];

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
