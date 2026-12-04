//! Rebuilding the derived rows (docs/spec/storage.md 8.6): after a change of the index plan (an
//! `#[indexed]` attribute, a title source, `INDEX_PLAN_VERSION`) or of the site layout, the rows
//! that storage derives from the stored documents are recomputed, so the scopes become current
//! again.
//!
//! A content type's rebuild walks all its leaves, the trash included, in `seq` order, in batches
//! of 500 leaves with one `Tx` per batch, and recomputes from the stored documents what the write
//! primitives maintain: titles and title keys, content hashes, `reachable`, the stored status,
//! the typed index rows and relation rows of both variants, the display titles of placeholders
//! and every search document. The site layout's rebuild adds the placeholder rows of sites the
//! registry declares and the database lacks, and refreshes every placeholder. A scope's row in
//! `oxleaf_index_state` is written in the `Tx` of its last batch, so an interrupted rebuild
//! leaves the scope stale and can run again. Rebuild changes no document, version, revision,
//! slug, path or position, and running it twice gives the same rows.
//!
//! Rows of a site that the registry no longer declares are kept: their localization columns and
//! derived rows are recomputed like any other (they depend on no site handle), but a placeholder
//! of such a site is left as it is, and a leaf's display title comes only from declared sites.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};

use super::derived::{self, Derived, LeafDoc};
use super::exec::{Bind, Exec, Row, Shared};
use super::index_state::{self, LAYOUT_SCOPE};
use super::plan::SearchColumns;
use super::rows;
use super::{Document, IndexStatus, LocalizationState, Storage, StorageError};
use crate::editorial::Status;
use crate::id::LeafId;

/// What a rebuild does (8.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RebuildOptions {
    /// `None`: every content type of the schema.
    pub content_types: Option<Vec<String>>,
    /// Also rebuild scopes that are current.
    pub force: bool,
    /// Report, change nothing.
    pub check_only: bool,
}

/// What a rebuild found and did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RebuildReport {
    pub stale_before: IndexStatus,
    /// Ascending content type.
    pub rebuilt: Vec<RebuiltType>,
    pub site_layout_rebuilt: bool,
    pub placeholders_added: u64,
}

/// One rebuilt content type: the leaves it walked (the trash included) and the working drafts
/// and live versions it read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebuiltType {
    pub content_type: String,
    pub leaves: u64,
    pub documents: u64,
}

/// Leaves per batch, each batch in one `Tx` (8.6).
const BATCH: usize = 500;

/// Rebuilds the derived rows of the selected content types that are stale (every selected one
/// with `force`), and of the site layout when it is stale (or with `force`).
///
/// # Errors
///
/// `UnknownContentType` for a selected content type the schema does not declare (nothing is
/// done); `Busy` or `Database` from a batch, after which the batches before it stay committed
/// and the scope stays stale.
pub async fn rebuild(
    storage: &dyn Storage,
    options: RebuildOptions,
) -> Result<RebuildReport, StorageError> {
    // Everything goes through transactions: on SQLite a read of the handle beside an open `Tx`
    // could wait for the one writer.
    let mut tx = storage.begin().await?;
    let shared = tx.shared();
    let selected = selected(&shared, options.content_types.as_deref())?;
    let stale_before = index_state::status(&mut tx.exec()).await?;
    let mut report = RebuildReport {
        stale_before: stale_before.clone(),
        ..RebuildReport::default()
    };
    if options.check_only {
        tx.rollback().await?;
        return Ok(report);
    }
    tx.commit().await?;

    if options.force || stale_before.site_layout_stale {
        report.placeholders_added = rebuild_layout(storage).await?;
        report.site_layout_rebuilt = true;
    }
    for content_type in selected {
        if options.force || stale_before.stale_content_types.contains(&content_type) {
            report
                .rebuilt
                .push(rebuild_type(storage, &content_type).await?);
        }
    }
    Ok(report)
}

/// The content types to rebuild, ascending and once each; `UnknownContentType` for one the
/// schema does not declare.
fn selected(shared: &Shared, wanted: Option<&[String]>) -> Result<Vec<String>, StorageError> {
    let all: Vec<String> = shared.plan.content_types().map(str::to_owned).collect();
    let Some(wanted) = wanted else {
        return Ok(all);
    };
    let mut selected = BTreeSet::new();
    for content_type in wanted {
        if !all.contains(content_type) {
            return Err(StorageError::UnknownContentType {
                content_type: content_type.clone(),
            });
        }
        selected.insert(content_type.clone());
    }
    Ok(selected.into_iter().collect())
}

/// Marks a scope current with its fingerprint, at the app clock's time.
async fn mark_current(
    exec: &mut Exec<'_>,
    scope: &str,
    fingerprint: String,
) -> Result<(), StorageError> {
    let at = exec.shared().clock.now();
    let backend = exec.backend();
    exec.execute(
        &format!(
            "INSERT INTO oxleaf_index_state (scope, fingerprint, rebuilt_at) VALUES ($1, $2, {}) \
             ON CONFLICT (scope) DO UPDATE SET fingerprint = excluded.fingerprint, \
             rebuilt_at = excluded.rebuilt_at",
            backend.time_param(3)
        ),
        vec![scope.into(), fingerprint.into(), at.into()],
    )
    .await?;
    Ok(())
}

// --- Batches of leaves -----------------------------------------------------------------------------

/// A leaf of a batch.
struct LeafRec {
    id: LeafId,
    seq: i64,
    site_group: String,
    content_type: String,
    parent: Option<LeafId>,
    depth: u32,
    trashed: bool,
    created_at: DateTime<Utc>,
}

/// The next batch of leaves after `after` in `seq` order, of one content type or of all.
async fn batch(
    exec: &mut Exec<'_>,
    content_type: Option<&str>,
    after: Option<i64>,
) -> Result<Vec<LeafRec>, StorageError> {
    let mut binds: Vec<Bind> = Vec::new();
    let mut conditions = Vec::new();
    if let Some(content_type) = content_type {
        binds.push(content_type.into());
        conditions.push(format!("content_type = ${}", binds.len()));
    }
    if let Some(after) = after {
        binds.push(after.into());
        conditions.push(format!("seq > ${}", binds.len()));
    }
    let condition = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };
    let sql = format!(
        "SELECT id, seq, site_group, content_type, parent_id, depth, trashed_in, {} \
         FROM oxleaf_leaves{condition} ORDER BY seq LIMIT {BATCH}",
        exec.backend().time_column("created_at"),
    );
    exec.fetch_all(&sql, binds)
        .await?
        .iter()
        .map(|row| {
            Ok(LeafRec {
                id: rows::leaf_id(row, "id")?,
                seq: row.int("seq")?,
                site_group: row.text("site_group")?,
                content_type: row.text("content_type")?,
                parent: rows::opt_leaf_id(row, "parent_id")?,
                depth: rows::number(row, "depth")?,
                trashed: rows::opt_leaf_id(row, "trashed_in")?.is_some(),
                created_at: row.time("created_at")?,
            })
        })
        .collect()
}

/// `$1, …, $n` for `n` leaf ids, and their binds.
fn id_list(ids: impl IntoIterator<Item = LeafId>) -> (String, Vec<Bind>) {
    let binds: Vec<Bind> = ids.into_iter().map(Bind::from).collect();
    let list: Vec<String> = (1..=binds.len()).map(|n| format!("${n}")).collect();
    (list.join(", "), binds)
}

/// What a rebuild recomputes: the derived rows of one content type, or the site layout.
#[derive(Clone, Copy)]
enum Scope<'a> {
    ContentType(&'a str),
    Layout,
}

/// Walks the leaves of the scope (all leaves for the layout) batch by batch in `seq` order, one
/// `Tx` each; the last batch's `Tx` also marks the scope current. Returns the leaves walked and
/// what the batches returned: the documents read for a content type, the placeholders added
/// for the layout.
async fn walk(storage: &dyn Storage, scope: Scope<'_>) -> Result<(u64, u64), StorageError> {
    let (content_type, name) = match scope {
        Scope::ContentType(content_type) => (Some(content_type), content_type),
        Scope::Layout => (None, LAYOUT_SCOPE),
    };
    let (mut leaves, mut total) = (0_u64, 0_u64);
    let mut after = None;
    loop {
        let mut tx = storage.begin().await?;
        let last = {
            let mut exec = tx.exec();
            let found = batch(&mut exec, content_type, after).await?;
            let last = found.len() < BATCH;
            after = found.last().map(|leaf| leaf.seq).or(after);
            leaves += u64::try_from(found.len()).unwrap_or(u64::MAX);
            total += match scope {
                Scope::ContentType(_) => recompute(&mut exec, found).await?,
                Scope::Layout => layout(&mut exec, found).await?,
            };
            if last {
                let shared = exec.shared();
                let fingerprint = match scope {
                    Scope::ContentType(content_type) => shared.plan.fingerprint(content_type),
                    Scope::Layout => shared.layout.clone(),
                };
                mark_current(&mut exec, name, fingerprint).await?;
            }
            last
        };
        tx.commit().await?;
        if last {
            return Ok((leaves, total));
        }
    }
}

// --- A content type ------------------------------------------------------------------------------

async fn rebuild_type(
    storage: &dyn Storage,
    content_type: &str,
) -> Result<RebuiltType, StorageError> {
    let (leaves, documents) = walk(storage, Scope::ContentType(content_type)).await?;
    Ok(RebuiltType {
        content_type: content_type.to_owned(),
        leaves,
        documents,
    })
}

/// A localization row as stored, with the columns a rebuild recomputes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Derivable {
    reachable: bool,
    status: Status,
    title: String,
    title_key: String,
    title_site: String,
    live_title: Option<String>,
    live_title_key: Option<String>,
    draft_hash: Option<String>,
    live_hash: Option<String>,
    scheduled_hash: Option<String>,
    draft_derived: Option<String>,
    live_derived: Option<String>,
}

/// One stored localization row.
struct LocRec {
    leaf: LeafId,
    site: String,
    state: LocalizationState,
    draft_updated_at: Option<DateTime<Utc>>,
    stored: Derivable,
}

const LOC_COLUMNS: &str = "c.leaf_id, c.site, c.state, c.reachable, c.status, c.title, \
     c.title_key, c.title_site, c.live_title, c.live_title_key, c.draft_hash, c.live_hash, \
     c.scheduled_hash, c.draft_derived, c.live_derived";

fn loc_rec(row: &Row) -> Result<LocRec, StorageError> {
    let corrupt = |what: &str| StorageError::Database {
        message: format!("a stored localization holds {what}"),
    };
    Ok(LocRec {
        leaf: rows::leaf_id(row, "leaf_id")?,
        site: row.text("site")?,
        state: LocalizationState::from_stored(&row.text("state")?)
            .ok_or_else(|| corrupt("an unknown state"))?,
        draft_updated_at: row.opt_time("draft_updated_at")?,
        stored: Derivable {
            reachable: row.bool("reachable")?,
            status: Status::from_wire(&row.text("status")?)
                .ok_or_else(|| corrupt("an unknown status"))?,
            title: row.text("title")?,
            title_key: row.text("title_key")?,
            title_site: row.text("title_site")?,
            live_title: row.opt_text("live_title")?,
            live_title_key: row.opt_text("live_title_key")?,
            draft_hash: row.opt_text("draft_hash")?,
            live_hash: row.opt_text("live_hash")?,
            scheduled_hash: row.opt_text("scheduled_hash")?,
            draft_derived: row.opt_text("draft_derived")?,
            live_derived: row.opt_text("live_derived")?,
        },
    })
}

/// Every localization row of the leaves (placeholders too); one statement.
async fn localization_rows(
    exec: &mut Exec<'_>,
    leaves: &[LeafRec],
) -> Result<Vec<LocRec>, StorageError> {
    let (list, binds) = id_list(leaves.iter().map(|leaf| leaf.id));
    let sql = format!(
        "SELECT {LOC_COLUMNS}, {} FROM oxleaf_localizations c WHERE c.leaf_id IN ({list}) \
         ORDER BY c.leaf_id, c.site",
        exec.backend().time_column("c.draft_updated_at"),
    );
    exec.fetch_all(&sql, binds)
        .await?
        .iter()
        .map(loc_rec)
        .collect()
}

/// One stored copy in `oxleaf_documents`.
struct DocRec {
    document: Document,
    hash: String,
    bytes: i64,
}

/// The stored status of 6.5, as `rows::status_case` computes it in SQL.
fn status_of(
    state: LocalizationState,
    reachable: bool,
    draft: Option<&str>,
    live: Option<&str>,
    scheduled: Option<&str>,
) -> Status {
    if state != LocalizationState::Enabled || !reachable {
        Status::Disabled
    } else if scheduled.is_some() {
        Status::Scheduled
    } else {
        match live {
            None => Status::Draft,
            Some(live) if Some(live) == draft => Status::Published,
            Some(_) => Status::Changed,
        }
    }
}

/// A stored copy ready to be compared: the document, its recomputed hash and size, and whether
/// the stored hash or size differ.
fn checked(doc: &DocRec) -> Result<(String, i64, bool), StorageError> {
    let prepared = doc
        .document
        .prepare()
        .map_err(|error| StorageError::Database {
            message: format!("a stored document cannot be stored again: {error}"),
        })?;
    let bytes = i64::try_from(prepared.bytes).unwrap_or(i64::MAX);
    let changed = prepared.hash != doc.hash || bytes != doc.bytes;
    Ok((prepared.hash, bytes, changed))
}

/// The display title of a leaf's placeholders (4.5): the working draft's title on the first
/// declared site, in group order, on which the leaf has a localization, with that site and the
/// time its working draft was written.
fn fallback<'a>(
    order: &[&str],
    localized: &'a HashMap<String, (String, Option<DateTime<Utc>>)>,
) -> Option<(&'a str, &'a str, Option<DateTime<Utc>>)> {
    order.iter().find_map(|site| {
        localized
            .get_key_value(*site)
            .map(|(site, (title, at))| (title.as_str(), site.as_str(), *at))
    })
}

/// Recomputes everything derived for a batch of leaves of one content type; returns the number
/// of working drafts and live versions read.
async fn recompute(exec: &mut Exec<'_>, mut leaves: Vec<LeafRec>) -> Result<u64, StorageError> {
    if leaves.is_empty() {
        return Ok(0);
    }
    let shared = exec.shared();
    let backend = exec.backend();
    let locs = localization_rows(exec, &leaves).await?;

    let (list, binds) = id_list(leaves.iter().map(|leaf| leaf.id));
    let sql = format!(
        "SELECT d.leaf_id, d.site, d.variant, d.hash, d.bytes, {} FROM oxleaf_documents d \
         WHERE d.leaf_id IN ({list})",
        backend.json_column("d.body"),
    );
    let mut docs: HashMap<(LeafId, String, String), DocRec> = HashMap::new();
    for row in exec.fetch_all(&sql, binds).await? {
        docs.insert(
            (
                rows::leaf_id(&row, "leaf_id")?,
                row.text("site")?,
                row.text("variant")?,
            ),
            DocRec {
                document: Document::from_envelope(&row.text("body")?)?,
                hash: row.text("hash")?,
                bytes: row.int("bytes")?,
            },
        );
    }

    // `reachable` of the parents outside the batch; inside it, the recomputed values.
    let in_batch: HashSet<LeafId> = leaves.iter().map(|leaf| leaf.id).collect();
    let mut outside: Vec<LeafId> = Vec::new();
    for parent in leaves.iter().filter_map(|leaf| leaf.parent) {
        if !in_batch.contains(&parent) && !outside.contains(&parent) {
            outside.push(parent);
        }
    }
    let mut reachable: HashMap<(LeafId, String), bool> = HashMap::new();
    if !outside.is_empty() {
        let (list, binds) = id_list(outside);
        let sql = format!(
            "SELECT leaf_id, site, reachable FROM oxleaf_localizations WHERE leaf_id IN ({list})"
        );
        for row in exec.fetch_all(&sql, binds).await? {
            reachable.insert(
                (rows::leaf_id(&row, "leaf_id")?, row.text("site")?),
                row.bool("reachable")?,
            );
        }
    }

    // Parents before children, so a child sees its parent's recomputed `reachable`.
    leaves.sort_by_key(|leaf| (leaf.depth, leaf.seq));
    let mut by_leaf: HashMap<LeafId, Vec<&LocRec>> = HashMap::new();
    for loc in &locs {
        by_leaf.entry(loc.leaf).or_default().push(loc);
    }

    let mut documents = 0_u64;
    let mut updates: Vec<(LeafId, String, Derivable)> = Vec::new();
    let mut hashes: Vec<(LeafId, String, &'static str, String, i64)> = Vec::new();
    let mut copies: Vec<(LeafId, String, &'static str, Derived)> = Vec::new();
    let mut search: Vec<LeafDoc> = Vec::new();
    for leaf in &leaves {
        let rows_of = by_leaf.get(&leaf.id).map_or(&[][..], Vec::as_slice);
        let mut localized: HashMap<String, (String, Option<DateTime<Utc>>)> = HashMap::new();
        for loc in rows_of
            .iter()
            .filter(|loc| loc.state != LocalizationState::Absent)
        {
            let site = loc.site.clone();
            let draft = docs
                .get(&(leaf.id, site.clone(), "draft".to_owned()))
                .ok_or_else(|| StorageError::Database {
                    message: format!(
                        "the localization of {} on {site} has no working draft",
                        leaf.id
                    ),
                })?;
            documents += 1;
            let (draft_hash, draft_bytes, draft_changed) = checked(draft)?;
            if draft_changed {
                hashes.push((
                    leaf.id,
                    site.clone(),
                    "draft",
                    draft_hash.clone(),
                    draft_bytes,
                ));
            }
            let (title, title_key) =
                rows::title_of(shared, &leaf.content_type, &draft.document.fields);
            let draft_derived =
                Derived::of_draft(shared, &leaf.content_type, &draft.document, &title);

            let mut live = None;
            if let Some(doc) = docs.get(&(leaf.id, site.clone(), "live".to_owned())) {
                documents += 1;
                let (hash, bytes, changed) = checked(doc)?;
                if changed {
                    hashes.push((leaf.id, site.clone(), "live", hash.clone(), bytes));
                }
                let (live_title, live_key) =
                    rows::title_of(shared, &leaf.content_type, &doc.document.fields);
                let derived = Derived::of_live(shared, &leaf.content_type, &doc.document);
                live = Some((hash, live_title, live_key, derived));
            }
            let mut scheduled = None;
            if let Some(doc) = docs.get(&(leaf.id, site.clone(), "scheduled".to_owned())) {
                let (hash, bytes, changed) = checked(doc)?;
                if changed {
                    hashes.push((leaf.id, site.clone(), "scheduled", hash.clone(), bytes));
                }
                scheduled = Some(hash);
            }

            let parent_reachable = match leaf.parent {
                None => true,
                Some(parent) => reachable
                    .get(&(parent, site.clone()))
                    .copied()
                    .unwrap_or(false),
            };
            let is_reachable = loc.state == LocalizationState::Enabled && parent_reachable;
            reachable.insert((leaf.id, site.clone()), is_reachable);
            let live_hash = live.as_ref().map(|(hash, ..)| hash.clone());
            let fresh = Derivable {
                reachable: is_reachable,
                status: status_of(
                    loc.state,
                    is_reachable,
                    Some(&draft_hash),
                    live_hash.as_deref(),
                    scheduled.as_deref(),
                ),
                title: title.clone(),
                title_key,
                title_site: site.clone(),
                live_title: live.as_ref().map(|(_, title, ..)| title.clone()),
                live_title_key: live.as_ref().map(|(_, _, key, _)| key.clone()),
                draft_hash: Some(draft_hash),
                live_hash,
                scheduled_hash: scheduled,
                draft_derived: Some(draft_derived.digest().to_owned()),
                live_derived: live
                    .as_ref()
                    .map(|(.., derived)| derived.digest().to_owned()),
            };
            if fresh != loc.stored {
                updates.push((leaf.id, site.clone(), fresh));
            }
            let updated_at = loc.draft_updated_at.unwrap_or(leaf.created_at);
            if let Some(columns) = draft_derived.search() {
                search.push(LeafDoc {
                    leaf: leaf.id,
                    site: site.clone(),
                    columns: columns.clone(),
                    updated_at,
                });
            }
            copies.push((leaf.id, site.clone(), "draft", draft_derived));
            if let Some((.., derived)) = live {
                copies.push((leaf.id, site.clone(), "live", derived));
            }
            localized.insert(site, (title, loc.draft_updated_at));
        }

        // Placeholders of the declared sites carry the display title (4.5).
        let Some(group) = shared.sites.group(&leaf.site_group) else {
            continue;
        };
        let order: Vec<&str> = group.sites().iter().map(|site| site.handle()).collect();
        let shown = fallback(&order, &localized);
        for loc in rows_of.iter().filter(|loc| {
            loc.state == LocalizationState::Absent && order.contains(&loc.site.as_str())
        }) {
            let (title, title_site, at) = match shown {
                Some((title, site, at)) => (title, site, at.unwrap_or(leaf.created_at)),
                None => ("", loc.site.as_str(), leaf.created_at),
            };
            let columns = SearchColumns::title_only(title);
            let fresh = Derivable {
                reachable: false,
                status: Status::Disabled,
                title: title.to_owned(),
                title_key: columns.title_key.clone(),
                title_site: title_site.to_owned(),
                live_title: None,
                live_title_key: None,
                draft_hash: None,
                live_hash: None,
                scheduled_hash: None,
                draft_derived: None,
                live_derived: None,
            };
            if fresh != loc.stored {
                updates.push((leaf.id, loc.site.clone(), fresh));
            }
            search.push(LeafDoc {
                leaf: leaf.id,
                site: loc.site.clone(),
                columns,
                updated_at: at,
            });
        }
    }

    for (leaf, site, fresh) in updates {
        exec.execute(
            "UPDATE oxleaf_localizations SET reachable = $3, status = $4, title = $5, \
             title_key = $6, title_site = $7, live_title = $8, live_title_key = $9, \
             draft_hash = $10, live_hash = $11, scheduled_hash = $12, draft_derived = $13, \
             live_derived = $14 WHERE leaf_id = $1 AND site = $2",
            vec![
                leaf.into(),
                site.into(),
                fresh.reachable.into(),
                fresh.status.as_str().into(),
                fresh.title.into(),
                fresh.title_key.into(),
                fresh.title_site.into(),
                fresh.live_title.into(),
                fresh.live_title_key.into(),
                fresh.draft_hash.into(),
                fresh.live_hash.into(),
                fresh.scheduled_hash.into(),
                fresh.draft_derived.into(),
                fresh.live_derived.into(),
            ],
        )
        .await?;
    }
    for (leaf, site, variant, hash, bytes) in hashes {
        exec.execute(
            "UPDATE oxleaf_documents SET hash = $4, bytes = $5 \
             WHERE leaf_id = $1 AND site = $2 AND variant = $3",
            vec![
                leaf.into(),
                site.into(),
                variant.into(),
                hash.into(),
                Bind::Int(Some(bytes)),
            ],
        )
        .await?;
    }
    let ids: Vec<LeafId> = leaves.iter().map(|leaf| leaf.id).collect();
    derived::delete_leaves_rows(exec, &ids).await?;
    for (leaf, site, variant, derived) in &copies {
        derived::insert_copy_rows(exec, *leaf, site, variant, derived).await?;
    }
    derived::put_leaf_documents(exec, search).await?;
    Ok(documents)
}

// --- The site layout -----------------------------------------------------------------------------

async fn rebuild_layout(storage: &dyn Storage) -> Result<u64, StorageError> {
    let (_, added) = walk(storage, Scope::Layout).await?;
    Ok(added)
}

/// A placeholder row a layout rebuild adds.
struct NewPlaceholder {
    leaf: LeafId,
    site: String,
    site_group: String,
    content_type: String,
    trashed: bool,
    title: String,
    title_key: String,
    title_site: String,
}

/// Placeholder rows per `INSERT`, well below every bind limit.
const PLACEHOLDER_CHUNK: usize = 1_000;

/// Adds the placeholder rows of declared sites a leaf of the batch lacks and refreshes every
/// placeholder of a declared site (its display title and search document); returns the number
/// of rows added.
async fn layout(exec: &mut Exec<'_>, leaves: Vec<LeafRec>) -> Result<u64, StorageError> {
    if leaves.is_empty() {
        return Ok(0);
    }
    let shared = exec.shared();
    let locs = localization_rows(exec, &leaves).await?;
    let mut by_leaf: HashMap<LeafId, Vec<&LocRec>> = HashMap::new();
    for loc in &locs {
        by_leaf.entry(loc.leaf).or_default().push(loc);
    }

    let mut added: Vec<NewPlaceholder> = Vec::new();
    let mut updates: Vec<(LeafId, String, String, String, String)> = Vec::new();
    let mut search: Vec<LeafDoc> = Vec::new();
    for leaf in &leaves {
        let Some(group) = shared.sites.group(&leaf.site_group) else {
            continue;
        };
        let order: Vec<&str> = group.sites().iter().map(|site| site.handle()).collect();
        let rows_of = by_leaf.get(&leaf.id).map_or(&[][..], Vec::as_slice);
        let localized: HashMap<String, (String, Option<DateTime<Utc>>)> = rows_of
            .iter()
            .filter(|loc| loc.state != LocalizationState::Absent)
            .map(|loc| {
                (
                    loc.site.clone(),
                    (loc.stored.title.clone(), loc.draft_updated_at),
                )
            })
            .collect();
        let shown = fallback(&order, &localized);
        for site in &order {
            let existing = rows_of.iter().find(|loc| loc.site == *site);
            if existing.is_some_and(|loc| loc.state != LocalizationState::Absent) {
                continue;
            }
            let (title, title_site, at) = match shown {
                Some((title, from, at)) => (title, from, at.unwrap_or(leaf.created_at)),
                None => ("", *site, leaf.created_at),
            };
            let columns = SearchColumns::title_only(title);
            match existing {
                None => added.push(NewPlaceholder {
                    leaf: leaf.id,
                    site: (*site).to_owned(),
                    site_group: leaf.site_group.clone(),
                    content_type: leaf.content_type.clone(),
                    trashed: leaf.trashed,
                    title: title.to_owned(),
                    title_key: columns.title_key.clone(),
                    title_site: title_site.to_owned(),
                }),
                Some(loc) => {
                    if loc.stored.title != title
                        || loc.stored.title_key != columns.title_key
                        || loc.stored.title_site != title_site
                    {
                        updates.push((
                            leaf.id,
                            (*site).to_owned(),
                            title.to_owned(),
                            columns.title_key.clone(),
                            title_site.to_owned(),
                        ));
                    }
                }
            }
            search.push(LeafDoc {
                leaf: leaf.id,
                site: (*site).to_owned(),
                columns,
                updated_at: at,
            });
        }
    }

    let falsy = exec.backend().bool_literal(false);
    for chunk in added.chunks(PLACEHOLDER_CHUNK) {
        let mut binds: Vec<Bind> = Vec::with_capacity(chunk.len() * 8);
        let mut tuples = Vec::with_capacity(chunk.len());
        for row in chunk {
            let n = binds.len();
            tuples.push(format!(
                "(${}, ${}, ${}, ${}, 'absent', {falsy}, ${}, 'disabled', 0, ${}, ${}, ${}, 0)",
                n + 1,
                n + 2,
                n + 3,
                n + 4,
                n + 5,
                n + 6,
                n + 7,
                n + 8
            ));
            binds.push(row.leaf.into());
            binds.push(row.site.as_str().into());
            binds.push(row.site_group.as_str().into());
            binds.push(row.content_type.as_str().into());
            binds.push(row.trashed.into());
            binds.push(row.title.as_str().into());
            binds.push(row.title_key.as_str().into());
            binds.push(row.title_site.as_str().into());
        }
        exec.execute(
            &format!(
                "INSERT INTO oxleaf_localizations (leaf_id, site, site_group, content_type, \
                 state, reachable, trashed, status, version, title, title_key, title_site, \
                 last_revision) VALUES {}",
                tuples.join(", ")
            ),
            binds,
        )
        .await?;
    }
    for (leaf, site, title, title_key, title_site) in updates {
        exec.execute(
            "UPDATE oxleaf_localizations SET title = $3, title_key = $4, title_site = $5 \
             WHERE leaf_id = $1 AND site = $2",
            vec![
                leaf.into(),
                site.into(),
                title.into(),
                title_key.into(),
                title_site.into(),
            ],
        )
        .await?;
    }
    derived::put_leaf_documents(exec, search).await?;
    Ok(u64::try_from(added.len()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_follows_the_rule_of_6_5() {
        use LocalizationState::{Absent, Disabled, Enabled};
        let (a, b) = (Some("a"), Some("b"));
        assert_eq!(status_of(Absent, false, None, None, None), Status::Disabled);
        assert_eq!(status_of(Disabled, false, a, a, None), Status::Disabled);
        assert_eq!(status_of(Enabled, false, a, a, None), Status::Disabled);
        assert_eq!(status_of(Enabled, true, a, a, b), Status::Scheduled);
        assert_eq!(status_of(Enabled, true, a, None, None), Status::Draft);
        assert_eq!(status_of(Enabled, true, a, a, None), Status::Published);
        assert_eq!(status_of(Enabled, true, a, b, None), Status::Changed);
    }

    #[test]
    fn the_display_title_comes_from_the_first_localized_site_in_group_order() {
        let at: DateTime<Utc> = "2026-12-01T12:00:00Z".parse().expect("a time");
        let mut localized = HashMap::new();
        localized.insert("lab-nl".to_owned(), ("Alfa".to_owned(), Some(at)));
        localized.insert("lab-de".to_owned(), ("Alpha DE".to_owned(), None));
        let order = ["lab-en", "lab-nl", "lab-de"];
        assert_eq!(
            fallback(&order, &localized),
            Some(("Alfa", "lab-nl", Some(at)))
        );
        assert_eq!(fallback(&order, &HashMap::new()), None);
    }
}
