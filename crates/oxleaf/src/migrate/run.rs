//! Running the pending migrations: one storage transaction per migration, which renames content
//! types, rewrites every stored copy whose JSON a step changes and records the migration.

use std::collections::{BTreeSet, HashMap};

use super::registry::Registered;
use super::rows::{self, AppliedRow};
use super::{DocInfo, DocVariant, Migrations};
use crate::id::{LeafId, RevisionId};
use crate::storage::{
    DocKind, Document, RebuildOptions, ScanItem, ScanSpec, StorageError, StorageRead as _, Tx,
};

/// The stored copies a migration visits per page of a scan.
const PAGE: u32 = 500;

/// How [`Migrations::run_pending`] runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunOptions {
    /// Roll every transaction back instead of committing it; the report holds the counts the run
    /// would have had.
    pub dry_run: bool,
}

/// A migration that ran, with the stored copies whose JSON it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedMigration {
    /// The migration's ID.
    pub id: String,
    /// Working drafts, live versions and scheduled snapshots.
    pub documents_changed: u64,
    /// The number of revisions whose JSON it changed.
    pub revisions_changed: u64,
}

/// What a run applied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// In the order they ran: ascending by ID.
    pub applied: Vec<AppliedMigration>,
    /// The recorded IDs that no registered migration has, ascending.
    pub skipped_unknown: Vec<String>,
}

/// Why a run stopped: the migration that failed, where, and the migrations that ran before it in
/// the same run, which stay applied. The failed migration changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationFailure {
    /// The ID of the migration that failed; empty when reading the recorded migrations failed
    /// before any migration ran.
    pub id: String,
    /// The stored copy a closure or a write failed on; `None` for a failure outside one (a
    /// content type rename, the record of the migration, the commit).
    pub leaf: Option<LeafId>,
    /// The handle of the site of the stored copy; `None` when `leaf` is `None`.
    pub site: Option<String>,
    /// Which stored copy of the leaf on the site it was; `None` when `leaf` is `None`.
    pub variant: Option<DocVariant>,
    /// What went wrong, as text, such as the message of the closure's error.
    pub message: String,
    /// The migrations that ran before it in the same run and stay applied, in the order they ran.
    pub applied_before: Vec<AppliedMigration>,
}

/// Which stored copy failed, and how.
struct Failed {
    at: Option<(LeafId, String, DocVariant)>,
    message: String,
}

impl Failed {
    fn outside(message: impl ToString) -> Failed {
        Failed {
            at: None,
            message: message.to_string(),
        }
    }
}

impl Migrations {
    /// Runs the pending migrations in ascending order of their IDs, each in one transaction of its
    /// own: the content type renames, then every stored copy of every leaf (the working draft, the
    /// live version, the scheduled snapshot and every revision, on every site, the trash
    /// included) through the plan's steps, then the record of the migration. A copy is written
    /// back only when its JSON changed, ignoring key order; a written working draft's version
    /// grows by one, and nothing else about a copy changes. A migration is not an action: it adds
    /// no revision, audit entry or write-log entry. After a committed migration that renamed a
    /// content type, the stale derived rows are rebuilt.
    ///
    /// # Errors
    ///
    /// The failure of the first migration whose closure returned `Err` or whose write failed: its
    /// transaction is rolled back, the migrations before it stay applied and later ones do not
    /// run. A second run that reaches a migration already recorded fails on the record's key.
    pub async fn run_pending(
        &self,
        options: RunOptions,
    ) -> Result<MigrationReport, MigrationFailure> {
        let failure = |id: &str, failed: Failed, applied: &[AppliedMigration]| {
            let (leaf, site, variant) = match failed.at {
                Some((leaf, site, variant)) => (Some(leaf), Some(site), Some(variant)),
                None => (None, None, None),
            };
            MigrationFailure {
                id: id.to_owned(),
                leaf,
                site,
                variant,
                message: failed.message,
                applied_before: applied.to_vec(),
            }
        };
        let recorded: BTreeSet<String> = rows::applied_ids(&self.reader.exec())
            .await
            .map_err(|error| failure("", Failed::outside(error), &[]))?
            .into_iter()
            .collect();
        let registered: BTreeSet<&str> = self
            .registered
            .entries()
            .iter()
            .map(|registration| registration.id)
            .collect();
        let mut report = MigrationReport {
            applied: Vec::new(),
            skipped_unknown: recorded
                .iter()
                .filter(|id| !registered.contains(id.as_str()))
                .cloned()
                .collect(),
        };

        for registration in self.registered.entries() {
            if recorded.contains(registration.id) {
                continue;
            }
            let applied = self
                .run_one(registration, options)
                .await
                .map_err(|failed| failure(registration.id, failed, &report.applied))?;
            report.applied.push(applied);
        }
        Ok(report)
    }

    /// Runs one migration in a transaction of its own, and commits it or, for a dry run, rolls it
    /// back.
    async fn run_one(
        &self,
        registration: &Registered,
        options: RunOptions,
    ) -> Result<AppliedMigration, Failed> {
        let plan = registration.plan();
        let mut tx = self.storage.begin().await.map_err(Failed::outside)?;
        // On `Err` the transaction is dropped, which rolls every write of it back.
        let applied = transform(&mut tx, registration, &plan).await?;
        if options.dry_run {
            tx.rollback().await.map_err(Failed::outside)?;
            return Ok(applied);
        }
        tx.commit().await.map_err(Failed::outside)?;
        if !plan.content_type_renames().is_empty() {
            // A rename marks the derived rows of both handles stale; they are rebuilt from the
            // stored documents under the current schema.
            crate::storage::rebuild(&*self.storage, RebuildOptions::default())
                .await
                .map_err(|error| {
                    Failed::outside(format!(
                        "the migration was applied, but the index rebuild after its content type \
                         renames failed: {error}"
                    ))
                })?;
        }
        Ok(applied)
    }
}

/// The writes of one migration inside `tx`: renames, rewritten copies and the record.
async fn transform(
    tx: &mut Tx,
    registration: &Registered,
    plan: &super::MigrationPlan,
) -> Result<AppliedMigration, Failed> {
    for (from, to) in plan.content_type_renames() {
        tx.rename_content_type(from, to)
            .await
            .map_err(Failed::outside)?;
    }

    let mut applied = AppliedMigration {
        id: registration.id.to_owned(),
        documents_changed: 0,
        revisions_changed: 0,
    };
    // The handles as stored after the renames: a leaf's content type is the one its closures are
    // matched against, also for a handle the schema no longer declares.
    let content_types = tx.stored_content_types().await.map_err(Failed::outside)?;
    for content_type in content_types {
        let mut numbers = RevisionNumbers::default();
        let mut after = None;
        loop {
            let page = tx
                .scan(&ScanSpec {
                    content_type: content_type.clone(),
                    kinds: vec![
                        DocKind::Draft,
                        DocKind::Live,
                        DocKind::Scheduled,
                        DocKind::Revision,
                    ],
                    after: after.take(),
                    limit: PAGE,
                })
                .await
                .map_err(Failed::outside)?;
            for item in &page.items {
                let variant = numbers.variant(tx, item).await?;
                let at = || Some((item.leaf, item.site.clone(), variant));
                let mut fields = item.document.fields.clone();
                let info = DocInfo {
                    leaf: item.leaf,
                    site: &item.site,
                    content_type: &content_type,
                    variant,
                };
                plan.apply(&mut fields, &info).map_err(|error| Failed {
                    at: at(),
                    message: error.0,
                })?;
                // A map compares by its members, whatever their order.
                if fields == item.document.fields {
                    continue;
                }
                let document = Document {
                    slug: item.document.slug.clone(),
                    fields,
                };
                tx.rewrite(item, document).await.map_err(|error| Failed {
                    at: at(),
                    message: error.to_string(),
                })?;
                if item.kind == DocKind::Revision {
                    applied.revisions_changed += 1;
                } else {
                    applied.documents_changed += 1;
                }
            }
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
    }

    let row = AppliedRow {
        id: registration.id,
        applied_at: tx.shared().clock.now(),
        documents_changed: applied.documents_changed,
        revisions_changed: applied.revisions_changed,
    };
    rows::insert(tx, &row)
        .await
        .map_err(|error: StorageError| Failed::outside(error))?;
    Ok(applied)
}

/// The numbers of the revisions of the leaf a scan is at, read once per leaf and site.
#[derive(Default)]
struct RevisionNumbers {
    of: Option<(LeafId, String)>,
    numbers: HashMap<RevisionId, u32>,
}

impl RevisionNumbers {
    /// What a closure is told about the stored copy `item`.
    async fn variant(&mut self, tx: &Tx, item: &ScanItem) -> Result<DocVariant, Failed> {
        Ok(match item.kind {
            DocKind::Draft => DocVariant::WorkingDraft,
            DocKind::Live => DocVariant::LiveVersion,
            DocKind::Scheduled => DocVariant::ScheduledSnapshot,
            DocKind::Revision => {
                let missing = || Failed {
                    at: None,
                    message: format!(
                        "a scanned revision of the leaf {} on {} has no number",
                        item.leaf, item.site
                    ),
                };
                let id = item.revision.ok_or_else(missing)?;
                let here = (item.leaf, item.site.clone());
                if self.of.as_ref() != Some(&here) {
                    self.numbers = tx
                        .revisions(item.leaf, &item.site)
                        .await
                        .map_err(Failed::outside)?
                        .into_iter()
                        .map(|meta| (meta.id, meta.number))
                        .collect();
                    self.of = Some(here);
                }
                DocVariant::Revision(*self.numbers.get(&id).ok_or_else(missing)?)
            }
        })
    }
}
