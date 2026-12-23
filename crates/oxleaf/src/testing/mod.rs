//! The test kit. It exists only with the cargo feature `testing`.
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
//! Every app the kit builds has its own database, copied from a template with every migration run,
//! and its own clock. The database is removed when the last handle of the app is dropped. A site
//! whose `OXLEAF_SITE_<HANDLE>_URL` the test does not set gets a default origin. No app makes a
//! `with_auth` call: Oxleaf needs no auth wiring in the app. The kit needs a Tokio runtime with the
//! I/O and time drivers, such as the one of `#[laravel::test]`.
//!
//! A method arrives with the module it needs; a method whose module does not exist yet is absent.

mod app;
pub mod bench;
mod bin;
pub mod compile_fail;
mod contract;
mod database;
mod embed;
pub(crate) mod endpoints;
mod events;
pub mod faults;
mod html;
mod ids;
pub(crate) mod mail;
mod mcp;
pub(crate) mod mode;
mod outcome;
mod paths;
mod props_json;
mod query;
mod request;
pub mod seed;
mod snapshot;
mod ssr;
mod storage;
mod users;
pub mod ux;

pub use self::app::{BootFailure, CommandOutput, TestApp, TestAppBuilder, TestAppClock, TestStore};
pub use self::bin::{BinCommand, StdioProcess};
pub use self::database::database_connection;
pub(crate) use self::embed::embed_addresses;
pub use self::embed::with_embed_dns;
pub use self::events::CapturedEvent;
pub use self::html::{HtmlElement, HtmlPage};
pub use self::ids::fixture_id;
pub use self::mail::CapturedMail;
pub use self::mcp::{
    LEGACY_VERSION, META_CLIENT_CAPABILITIES, META_PROTOCOL_VERSION, MODERN_VERSION, McpClient,
    McpResponse,
};
pub use self::outcome::outcome;
pub use self::props_json::{PAGE_HEADER, PropsJsonRenderer, Validation, Validations};
pub use self::query::TestDatabase;
pub use self::request::{TestRequest, TestResponse};
pub use self::storage::framework_execute;
pub use self::users::{Acting, SeedUser};
/// The password of every user the kit provisions as active.
pub use self::ux::FIXTURE_PASSWORD;
/// The now of the fixtures: where the clock of every app the kit builds starts.
pub use crate::clock::FIXTURE_NOW;

/// The default role `admin` of the test schemas: every leaf action and every capability. A
/// registration needs a role that holds `users.manage` to boot.
#[must_use]
pub fn admin_role() -> crate::auth::Role {
    crate::auth::Role::test_admin()
}

/// What `configure` registers, as the provider of an app receives it, without building an app.
#[must_use]
pub fn registration(configure: impl FnOnce(&mut crate::Oxleaf)) -> crate::Oxleaf {
    let mut registration = crate::Oxleaf::new();
    configure(&mut registration);
    registration
}

/// Builds the schema description of a registration as an app's boot does: the content types with
/// what they reach and the panels of every site group, validated.
///
/// ```ignore
/// let registration = oxleaf::testing::registration(app::oxleaf::configure);
/// let description = oxleaf::testing::describe(&registration).expect("the schema builds");
/// ```
///
/// # Errors
///
/// Returns every error of the content model and its panels, as the boot reports them.
pub fn describe(
    registration: &crate::Oxleaf,
) -> Result<std::sync::Arc<crate::schema::SchemaDescription>, crate::schema::SchemaErrors> {
    crate::schema::build_description(registration)
}

/// A seed's own registration or a variant that serves the same UX seed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FixtureRegistration {
    /// `ux` or `bench-10k`: the seed's own registration.
    Seed(Fixture),
    /// `ux-follow`: [`ux::configure_following`].
    UxFollow,
    /// `ux-owned`: categories may own variants and specifications.
    UxOwned,
    /// `ux-video`: articles have a video, and videos in their text.
    UxVideo,
    /// `ux-table`: the settings have opening hours, edited as a table.
    UxTable,
}

impl FixtureRegistration {
    /// The registration of a value of `OXLEAF_FIXTURE`.
    pub(crate) fn from_name(name: &str) -> Option<FixtureRegistration> {
        match name {
            "ux-follow" => Some(FixtureRegistration::UxFollow),
            "ux-owned" => Some(FixtureRegistration::UxOwned),
            "ux-video" => Some(FixtureRegistration::UxVideo),
            "ux-table" => Some(FixtureRegistration::UxTable),
            name => Fixture::from_name(name).map(FixtureRegistration::Seed),
        }
    }

    /// The seed the registration serves.
    pub(crate) const fn seed(self) -> Fixture {
        match self {
            FixtureRegistration::Seed(fixture) => fixture,
            FixtureRegistration::UxFollow
            | FixtureRegistration::UxOwned
            | FixtureRegistration::UxVideo
            | FixtureRegistration::UxTable => Fixture::Ux,
        }
    }

    /// Registers what the value names.
    pub(crate) fn configure(self, ox: &mut crate::Oxleaf) {
        match self {
            FixtureRegistration::Seed(fixture) => fixture.configure(ox),
            FixtureRegistration::UxFollow => ux::configure_following(ox),
            FixtureRegistration::UxOwned => ux::configure_owned(ox),
            FixtureRegistration::UxVideo => ux::configure_video(ox),
            FixtureRegistration::UxTable => ux::configure_table(ox),
        }
    }
}

/// The seeds that live in the crate: `TestApp::fixture(Fixture::Ux)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fixture {
    /// The UX fixture: the content, sites, users and history the admin's tests run on.
    Ux,
    /// The `bench-10k` seed: the UX fixture's registration and content plus 10,000 generated
    /// leaves in the site group `demo`, on which the benchmark gates are measured.
    Bench10k,
}

impl Fixture {
    /// The seed's name: the value of `OXLEAF_FIXTURE` and of `oxleaf:fixture:load`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Fixture::Ux => "ux",
            Fixture::Bench10k => "bench-10k",
        }
    }

    /// The prefix of the seed's templates (`<prefix>_<key>`): its name with `_` for `-`, so a
    /// Postgres template's name is a plain identifier.
    pub(crate) const fn template_name(self) -> &'static str {
        match self {
            Fixture::Ux => "ux",
            Fixture::Bench10k => "bench_10k",
        }
    }

    /// The seed of a name: what `OXLEAF_FIXTURE` and `oxleaf:fixture:load` take.
    pub(crate) fn from_name(name: &str) -> Option<Fixture> {
        match name {
            "ux" => Some(Fixture::Ux),
            "bench-10k" => Some(Fixture::Bench10k),
            _ => None,
        }
    }

    /// The seed's now: where its writes end and where a test-mode reset puts the clock.
    pub(crate) fn now(self) -> laravel::time::Timestamp {
        match self {
            Fixture::Ux | Fixture::Bench10k => crate::clock::fixture_now(),
        }
    }

    /// The seed's registration: both seeds have the UX fixture's.
    pub(crate) fn configure(self, ox: &mut crate::Oxleaf) {
        match self {
            Fixture::Ux | Fixture::Bench10k => ux::configure(ox),
        }
    }

    /// The default origin the kit gives a site of the seed's registration, where it is not the one
    /// of a test schema.
    pub(crate) fn origin(self, site: &str) -> Option<&'static str> {
        match (self, site) {
            (Fixture::Ux | Fixture::Bench10k, "brand-b-en") => {
                Some("http://brand-b.localhost:8000")
            }
            (Fixture::Ux | Fixture::Bench10k, _) => None,
        }
    }

    /// Loads the seed's content through `writer`: the UX seed, and for `bench-10k` the generated
    /// leaves after it.
    pub(crate) async fn load(self, writer: &mut seed::SeedWriter<'_>) {
        ux::seed::load(writer).await;
        if self == Fixture::Bench10k {
            ux::bench::load(writer).await;
        }
    }

    /// The symbolic names of the seed, with their UUIDs, and its users: the seed run through a
    /// writer that writes nothing, and every name of the UX seed's id map (`ux::fixture_ids`), the
    /// parts that load later included.
    pub(crate) async fn names(self) -> seed::Known {
        let names = seed::Names::default();
        self.load(&mut seed::SeedWriter::names_only(&names)).await;
        let mut known = names
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        known.names.extend(ux::fixture_ids());
        known
    }

    /// The id map of the seed as `GET /__oxleaf/test/fixture-ids` answers it: a JSON object with
    /// sorted keys, two-space indentation and a final newline. For the UX seed the content of
    /// `tests/e2e/fixture-ids.json`.
    pub(crate) async fn ids_json(self) -> String {
        match self {
            Fixture::Ux => ux::fixture_ids_json(),
            Fixture::Bench10k => {
                let map: std::collections::BTreeMap<String, String> = self
                    .names()
                    .await
                    .names
                    .into_iter()
                    .map(|(name, id)| (name, id.hyphenated().to_string()))
                    .collect();
                let mut text =
                    serde_json::to_string_pretty(&map).expect("a map of strings serializes");
                text.push('\n');
                text
            }
        }
    }
}

/// The environment variable that selects the database of every app the kit builds in a process.
const TEST_DB_VARIABLE: &str = "OXLEAF_TEST_DB";

/// The variables the test kit reads in its own process, never an app: not in the catalogue, and not
/// reported as unknown by an app the kit builds.
pub(crate) const KIT_VARIABLES: [&str; 2] = [TEST_DB_VARIABLE, database::PG_URL_VARIABLE];

/// The two databases every `rust`, `cli`, `mcp` and `bench` check runs on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Db {
    /// SQLite: a file copied from a template per app; the default.
    Sqlite,
    /// PostgreSQL: a database per app on the server `OXLEAF_TEST_PG_URL` names.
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
