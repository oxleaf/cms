//! Content migrations: Rust code that rewrites stored documents after a breaking schema change,
//! versioned by an ID and run once per database at deploy, after the database migrations.
//!
//! A migration is a type that implements [`ContentMigration`]. Its [`MigrationPlan`] declares
//! renames and closures over the raw JSON of stored documents; [`ops`] has helpers for the
//! closures. A site registers it in `configure`:
//!
//! ```ignore
//! use oxleaf::migrate::{ContentMigration, MigrationPlan, ops};
//! use oxleaf::prelude::*;
//!
//! #[derive(Default)]
//! pub struct MoveSummary;
//!
//! impl ContentMigration for MoveSummary {
//!     const ID: &'static str = "2026_01_01_000000_move_summary";
//!
//!     fn up(&self, plan: &mut MigrationPlan) {
//!         plan.content_type("post", |fields, _| {
//!             ops::rename_field(fields, "summary", "intro");
//!             Ok(())
//!         });
//!     }
//! }
//!
//! pub fn configure(ox: &mut Oxleaf) {
//!     ox.migration::<MoveSummary>();
//! }
//! ```
//!
//! [`Migrations`], a service of the app's container, lists the registered migrations and those that
//! have not been applied to the database yet, runs the pending ones (the deploy step
//! `oxleaf:content:migrate`) and checks the stored documents against the current description.
//!
//! A [`Snapshot`] records the schema a site committed (`database/oxleaf-schema.json`); [`diff`]
//! compares it with the running code and names, per breaking change, the migration whose `COVERS`
//! handles it. `oxleaf:schema:diff` and `oxleaf:schema:snapshot` are built on them and need no
//! database.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod diff;
pub mod ops;
mod plan;
mod registry;
mod rows;
mod run;
mod snapshot;
mod verify;

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

pub use self::diff::{Change, ChangeClass, SchemaDiff, diff};
pub use self::plan::{ContentMigration, DocInfo, DocVariant, MigrationError, MigrationPlan};
pub use self::registry::MigrationInfo;
pub(crate) use self::registry::{Registered, RegisteredMigrations, check_ids};
pub use self::run::{AppliedMigration, MigrationFailure, MigrationReport, RunOptions};
pub use self::snapshot::{SiteGroupInfo, Snapshot};
pub use self::verify::DocProblem;
use crate::action::Error;
use crate::schema::SchemaDescription;
use crate::storage::{Reader, Storage};

/// The content migrations of an app: those registered, and those not applied yet. Resolve it from
/// the app's container: `container.resolve::<Migrations>()`.
///
/// A migration is applied when the table `oxleaf_content_migrations` holds a row with its ID; a
/// row whose migration is no longer registered is ignored, so old migrations can be deleted from
/// the code.
pub struct Migrations {
    registered: Arc<RegisteredMigrations>,
    reader: Reader,
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
}

impl fmt::Debug for Migrations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Migrations")
            .field("registered", &self.registered.infos())
            .finish_non_exhaustive()
    }
}

/// The app's one `Migrations`, over its registered migrations, a reader of its default connection,
/// its storage and its description.
#[laravel::container::singleton]
async fn migrations(container: laravel::container::Container) -> laravel::Result<Migrations> {
    Ok(Migrations {
        registered: container.resolve::<RegisteredMigrations>().await?,
        reader: crate::install::storage_reader(&container).await?,
        storage: container.resolve::<dyn Storage>().await?,
        schema: container.resolve::<SchemaDescription>().await?,
    })
}

impl Migrations {
    /// Every registered migration, ascending by ID (byte order).
    #[must_use]
    pub fn registered(&self) -> Vec<MigrationInfo> {
        self.registered.infos()
    }

    /// The IDs of the registered migrations that have not been applied, ascending by ID (byte
    /// order), also when an applied migration has a higher ID. This is the order in which they
    /// run.
    ///
    /// # Errors
    ///
    /// The storage errors of the read: `Unavailable` for a busy database, else `Internal`.
    pub async fn pending(&self) -> Result<Vec<String>, Error> {
        let applied: BTreeSet<String> = rows::applied_ids(&self.reader.exec())
            .await?
            .into_iter()
            .collect();
        Ok(self
            .registered
            .entries()
            .iter()
            .filter(|registration| !applied.contains(registration.id))
            .map(|registration| registration.id.to_owned())
            .collect())
    }
}
