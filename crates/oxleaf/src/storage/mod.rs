//! Storage (docs/spec/storage.md): the one storage contract (`Storage`, `StorageRead`, `Tx`) and
//! its Postgres and SQLite implementations, the stored document format, and the embedded database
//! migrations of the content tables (`crates/oxleaf/database/migrations/`).
//!
//! Storage is mechanism, not policy: it stores trees, localizations, documents and revisions and
//! keeps the derived rows consistent; the specs that own the rules decide when a primitive may be
//! called. Every other module reaches content only through `dyn Storage` and `Tx`.
//!
//! The two implementations live in `postgres/` and `sqlite/` (the only subdirectories); what they
//! share lives in the files beside them. Storage issues SQL through the app's default connection
//! of Laravel Rust, with the framework's typed binds and row decoding, so it shares the pool and
//! the transaction of an action (FA-1, FA-2, D-FIT-05).

mod backend;
mod contract;
mod derived;
mod document;
mod drafts;
mod error;
mod exec;
mod find;
mod fulltext;
mod handle;
mod index_state;
mod limits;
mod maintenance;
pub(crate) mod migration;
mod moves;
mod places;
mod plan;
#[cfg(feature = "postgres")]
mod postgres;
mod reader;
mod reads;
mod rebuild;
mod revisions;
mod rows;
mod shapes;
#[cfg(feature = "sqlite")]
mod sqlite;
mod stamp;
mod time;
mod trash;
mod tree;
mod tx;
mod usages;
mod version;

pub use self::backend::Backend;
pub use self::contract::{Storage, StorageRead};
pub use self::document::{DocKind, Document, ENVELOPE_FORMAT, Fields, Variant};
pub use self::error::StorageError;
/// How the other modules run their statements inside a `Tx` (`Tx::framework`) or on committed
/// state (`Reader`), how they read a `json` column, and what a `Tx` shares with its storage
/// handle.
pub(crate) use self::exec::{Exec, Shared, StoredJson, database_error};
/// Where stored leaves sit, for permission evaluation (docs/spec/editorial-access.md 12.4, 12.6).
pub(crate) use self::places::{StoredPlace, leaves_at, place, subtree, trash_marks};
pub use self::plan::{INDEX_PLAN_VERSION, IndexPlan, IndexedField};
pub(crate) use self::reader::Reader;
pub use self::rebuild::{RebuildOptions, RebuildReport, RebuiltType, rebuild};
pub use self::shapes::{
    DocStats, DraftWrite, IndexKind, IndexStatus, IndexValue, LeafSummary, LocalizationState,
    NewLeaf, NewLocalization, NewRevision, ParentRef, PathChange, PublishFrom, Revision,
    RevisionMeta, ScanCursor, ScanItem, ScanPage, ScanSpec, StorageStats, StoredLeaf, TargetRow,
    Usage, UsageList, UsagePath, UsageQuery, UsageTarget,
};
/// The process-wide write lock of a SQLite database, which test mode's reset takes too
/// (docs/spec/harness.md 5.2).
#[cfg(all(feature = "sqlite", feature = "testing"))]
pub(crate) use self::sqlite::write_lock as database_write_lock;
pub use self::stamp::{Stamp, StampActor, StampNames, StampSource};
pub use self::tx::Tx;
pub use self::version::Version;
/// The target of a reference (docs/spec/content-model.md 5.6 owns the type).
pub use crate::schema::RefTarget;
/// The search document of an asset (11.7).
pub use crate::search::AssetSearchDoc;

/// Builds the storage of an app from its default database connection, the schema description,
/// the sites and the clock (5.1). `OxleafServiceProvider` registers the result as the app's one
/// `Arc<dyn Storage>`.
///
/// It opens no connection: the database's version is checked on first use, and a Postgres older
/// than 14 or a SQLite older than 3.35 (or without FTS5) then answers
/// `StorageError::UnsupportedDatabase`.
///
/// # Errors
///
/// `StorageError::UnsupportedDatabase` for a driver other than Postgres and SQLite, for one whose
/// cargo feature (`postgres`, `sqlite`) is off, and for a connection whose `time_precision` is
/// below 3 (2.2 rule 2).
pub fn open(
    connection: laravel::db::AnyConnection,
    schema: std::sync::Arc<crate::schema::SchemaDescription>,
    sites: std::sync::Arc<crate::site::SiteRegistry>,
    clock: std::sync::Arc<dyn crate::clock::Clock>,
) -> Result<std::sync::Arc<dyn Storage>, StorageError> {
    open_with_roles(connection, schema, sites, clock, std::sync::Arc::default())
}

/// [`open`] with the roles the app registered, which the transactions carry for the auth
/// module's writes (`oxleaf::auth::provision`). `OxleafServiceProvider` builds the app's storage
/// with it.
///
/// # Errors
///
/// As [`open`].
pub(crate) fn open_with_roles(
    connection: laravel::db::AnyConnection,
    schema: std::sync::Arc<crate::schema::SchemaDescription>,
    sites: std::sync::Arc<crate::site::SiteRegistry>,
    clock: std::sync::Arc<dyn crate::clock::Clock>,
    roles: std::sync::Arc<crate::auth::Roles>,
) -> Result<std::sync::Arc<dyn Storage>, StorageError> {
    let backend = backend_of(&connection)?;
    let handle = handle::Handle::open(backend, connection, schema, sites, clock, roles)?;
    Ok(std::sync::Arc::new(handle))
}

/// The fewest fractional digits of seconds the connection may keep of a bound time: the
/// framework truncates a bound time to the connection's `time_precision`, and storage keeps
/// milliseconds (2.2 rule 2).
const MIN_TIME_PRECISION: u8 = 3;

/// The backend of a connection's driver, from its configuration; it opens no connection.
///
/// # Errors
///
/// `StorageError::UnsupportedDatabase` for a driver other than Postgres and SQLite, and for a
/// connection whose `time_precision` is below 3.
fn backend_of(connection: &laravel::db::AnyConnection) -> Result<Backend, StorageError> {
    let driver = connection.driver();
    let backend = Backend::try_from(driver)?;
    let precision = connection.configuration().time_precision;
    if precision < MIN_TIME_PRECISION {
        return Err(StorageError::UnsupportedDatabase {
            driver: format!("{driver} with time_precision {precision}"),
        });
    }
    Ok(backend)
}
