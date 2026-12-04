//! What the primitives and the point reads share (docs/spec/storage.md 4.4, 5.3, 6.1, 6.5, 7.1):
//! the select list of a `LeafSummary` and its decoding, the read of a leaf's localization rows
//! that every write primitive starts with, the reasons a write cannot happen, the stored status
//! as a SQL expression, stored titles and their sort keys, and the stamp's columns.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::exec::{Bind, Exec, Row, Shared};
use super::limits::MAX_TEXT_INDEX_CHARS;
use super::{
    Backend, Document, Fields, LeafSummary, LocalizationState, ParentRef, Stamp, StampActor,
    StampNames, StorageError, Version,
};
use crate::editorial::Status;
use crate::id::{LeafId, UserId};

// --- Decoding ------------------------------------------------------------------------------------

fn corrupt(what: &str) -> StorageError {
    StorageError::Database {
        message: format!("a stored row holds {what}"),
    }
}

/// A `uuid` column that holds a `LeafId`.
pub(crate) fn leaf_id(row: &Row, column: &str) -> Result<LeafId, StorageError> {
    LeafId::from_uuid(row.uuid(column)?).map_err(|_| corrupt("the nil UUID as a leaf"))
}

/// A nullable `uuid` column that holds a `LeafId`.
pub(crate) fn opt_leaf_id(row: &Row, column: &str) -> Result<Option<LeafId>, StorageError> {
    row.opt_uuid(column)?
        .map(|id| LeafId::from_uuid(id).map_err(|_| corrupt("the nil UUID as a leaf")))
        .transpose()
}

/// A non-negative `int` column as a `u32`.
pub(crate) fn number(row: &Row, column: &str) -> Result<u32, StorageError> {
    u32::try_from(row.int(column)?).map_err(|_| corrupt(&format!("a negative {column}")))
}

/// A nullable non-negative `int` column as a `u32`.
pub(crate) fn opt_number(row: &Row, column: &str) -> Result<Option<u32>, StorageError> {
    row.opt_int(column)?
        .map(|value| u32::try_from(value).map_err(|_| corrupt(&format!("a negative {column}"))))
        .transpose()
}

fn state(row: &Row) -> Result<LocalizationState, StorageError> {
    LocalizationState::from_stored(&row.text("state")?).ok_or_else(|| corrupt("an unknown state"))
}

/// The stored actor of a write and its names, from the columns `<prefix>kind`, `<prefix>id`,
/// `<prefix>user_id`, `<prefix>name` and `<prefix>token_name`.
pub(crate) fn actor(
    row: &Row,
    prefix: &str,
) -> Result<(Option<StampActor>, StampNames), StorageError> {
    let actor = match row.opt_text(&format!("{prefix}kind"))? {
        None => None,
        Some(kind) => Some(
            StampActor::from_stored(&kind, row.opt_uuid(&format!("{prefix}id"))?)
                .ok_or_else(|| corrupt("an actor whose kind and id do not fit"))?,
        ),
    };
    let user = row
        .opt_uuid(&format!("{prefix}user_id"))?
        .map(|id| UserId::from_uuid(id).map_err(|_| corrupt("the nil UUID as a user")))
        .transpose()?;
    let names = StampNames {
        user,
        name: row.opt_text(&format!("{prefix}name"))?,
        token_name: row.opt_text(&format!("{prefix}token_name"))?,
    };
    Ok((actor, names))
}

// --- The summary of a localization (6.1) ---------------------------------------------------------

/// The joins of the three stored copies of a summary (see [`SUMMARY_FROM`]).
macro_rules! summary_copies {
    () => {
        " LEFT JOIN oxleaf_documents dd ON dd.leaf_id = c.leaf_id AND dd.site = c.site AND dd.variant = 'draft' \
         LEFT JOIN oxleaf_documents dl ON dl.leaf_id = c.leaf_id AND dl.site = c.site AND dl.variant = 'live' \
         LEFT JOIN oxleaf_documents ds ON ds.leaf_id = c.leaf_id AND ds.site = c.site AND ds.variant = 'scheduled'"
    };
}

/// The tables of a summary read: the localization row `c`, its leaf `l`, and the three stored
/// copies `dd` (working draft), `dl` (live version) and `ds` (scheduled snapshot) for their
/// revision pointers and documents. Every join is by primary key.
pub(crate) const SUMMARY_FROM: &str = concat!(
    "FROM oxleaf_localizations c JOIN oxleaf_leaves l ON l.id = c.leaf_id",
    summary_copies!()
);

/// The joins of the three stored copies of [`SUMMARY_FROM`], for a read whose `FROM` clause
/// starts elsewhere but has the localization `c`.
pub(crate) const SUMMARY_COPIES: &str = summary_copies!();

/// The select list of a summary, over [`SUMMARY_FROM`].
pub(crate) fn summary_columns(backend: Backend) -> String {
    format!(
        "l.id, l.site_group, l.content_type, l.parent_id, l.area, l.position, l.depth, \
         l.trashed_in, c.site, c.state, c.reachable, c.status, c.slug, c.path, c.title, \
         c.title_site, c.live_title, c.version, c.live_hash, c.scheduled_hash, {}, \
         c.draft_actor_kind, c.draft_actor_id, c.draft_actor_user_id, c.draft_actor_name, \
         c.draft_actor_token_name, {}, c.last_revision, dd.revision AS draft_revision, \
         dl.revision AS live_revision, ds.revision AS scheduled_revision",
        backend.time_column("c.draft_updated_at"),
        backend.time_column("c.published_at"),
    )
}

/// A summary from a row of [`summary_columns`].
pub(crate) fn summary(row: &Row) -> Result<LeafSummary, StorageError> {
    let (draft_actor, draft_actor_names) = actor(row, "draft_actor_")?;
    let status =
        Status::from_wire(&row.text("status")?).ok_or_else(|| corrupt("an unknown status"))?;
    Ok(LeafSummary {
        id: leaf_id(row, "id")?,
        site: row.text("site")?,
        site_group: row.text("site_group")?,
        content_type: row.text("content_type")?,
        parent: ParentRef::from_stored(opt_leaf_id(row, "parent_id")?, &row.text("area")?),
        position: number(row, "position")?,
        depth: number(row, "depth")?,
        state: state(row)?,
        reachable: row.bool("reachable")?,
        status,
        slug: row.opt_text("slug")?,
        path: row.opt_text("path")?,
        title: row.text("title")?,
        title_site: row.text("title_site")?,
        live_title: row.opt_text("live_title")?,
        version: u64::try_from(row.int("version")?)
            .ok()
            .and_then(Version::new),
        has_live: row.opt_text("live_hash")?.is_some(),
        has_scheduled: row.opt_text("scheduled_hash")?.is_some(),
        draft_updated_at: row.opt_time("draft_updated_at")?,
        draft_actor,
        draft_actor_names,
        draft_revision: opt_number(row, "draft_revision")?,
        live_revision: opt_number(row, "live_revision")?,
        scheduled_revision: opt_number(row, "scheduled_revision")?,
        published_at: row.opt_time("published_at")?,
        last_revision: number(row, "last_revision")?,
        trashed_in: opt_leaf_id(row, "trashed_in")?,
        child_count: None,
        values: std::collections::BTreeMap::new(),
    })
}

// --- The localization rows a write starts from ---------------------------------------------------

/// One localization row of a leaf (a placeholder too) with what the write primitives need of
/// the leaf.
#[derive(Clone, Debug)]
pub(crate) struct LocRow {
    pub(crate) content_type: String,
    pub(crate) site_group: String,
    pub(crate) trashed_in: Option<LeafId>,
    pub(crate) parent: ParentRef,
    pub(crate) lineage: String,
    pub(crate) site: String,
    pub(crate) state: LocalizationState,
    pub(crate) reachable: bool,
    pub(crate) version: i64,
    pub(crate) title: String,
    pub(crate) title_site: String,
    pub(crate) live_title: Option<String>,
    pub(crate) live_hash: Option<String>,
    pub(crate) scheduled_hash: Option<String>,
    pub(crate) live_derived: Option<String>,
    pub(crate) draft_updated_at: Option<DateTime<Utc>>,
    pub(crate) draft_actor: Option<StampActor>,
    pub(crate) draft_actor_names: StampNames,
    /// The hash of the joined stored copy, on the row of its site; `None` when it does not exist.
    pub(crate) doc_hash: Option<String>,
    /// The envelope of the joined stored copy, when the read asked for it.
    pub(crate) doc_body: Option<String>,
}

/// A stored copy to read with the rows: its site and its `variant`, and whether its envelope is
/// needed or only whether it exists.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DocJoin<'a> {
    pub(crate) site: &'a str,
    pub(crate) variant: &'a str,
    pub(crate) body: bool,
}

/// Every localization row of a leaf (placeholders too), in ascending site handle order, in one
/// statement. With `lock` the rows are locked in that order on Postgres, so two transactions
/// that write several sites of one leaf cannot deadlock (5.5 rule 7). Empty for an unknown leaf.
pub(crate) async fn read_rows(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    doc: Option<DocJoin<'_>>,
    lock: bool,
) -> Result<Vec<LocRow>, StorageError> {
    let backend = exec.backend();
    let mut binds = vec![Bind::from(leaf)];
    let (doc_columns, doc_join) = match doc {
        None => (String::new(), String::new()),
        Some(doc) => {
            binds.push(Bind::from(doc.site));
            binds.push(Bind::from(doc.variant));
            let body = if doc.body {
                format!(", {}", backend.json_column("d.body"))
            } else {
                String::new()
            };
            (
                format!(", d.hash AS doc_hash{body}"),
                " LEFT JOIN oxleaf_documents d ON d.leaf_id = c.leaf_id AND d.site = c.site \
                 AND d.site = $2 AND d.variant = $3"
                    .to_owned(),
            )
        }
    };
    let sql = format!(
        "SELECT l.content_type, l.site_group, l.trashed_in, l.parent_id, l.area, l.lineage, \
         c.site, c.state, c.reachable, c.version, c.title, c.title_site, c.live_title, \
         c.live_hash, c.scheduled_hash, c.live_derived, {}, c.draft_actor_kind, \
         c.draft_actor_id, c.draft_actor_user_id, c.draft_actor_name, c.draft_actor_token_name\
         {doc_columns} \
         FROM oxleaf_leaves l JOIN oxleaf_localizations c ON c.leaf_id = l.id{doc_join} \
         WHERE l.id = $1 ORDER BY c.site{}",
        backend.time_column("c.draft_updated_at"),
        if lock {
            backend.for_update_of("c")
        } else {
            String::new()
        },
    );
    let rows = exec.fetch_all(&sql, binds).await?;
    rows.iter()
        .map(|row| {
            let (draft_actor, draft_actor_names) = actor(row, "draft_actor_")?;
            Ok(LocRow {
                content_type: row.text("content_type")?,
                site_group: row.text("site_group")?,
                trashed_in: opt_leaf_id(row, "trashed_in")?,
                parent: ParentRef::from_stored(opt_leaf_id(row, "parent_id")?, &row.text("area")?),
                lineage: row.text("lineage")?,
                site: row.text("site")?,
                state: state(row)?,
                reachable: row.bool("reachable")?,
                version: row.int("version")?,
                title: row.text("title")?,
                title_site: row.text("title_site")?,
                live_title: row.opt_text("live_title")?,
                live_hash: row.opt_text("live_hash")?,
                scheduled_hash: row.opt_text("scheduled_hash")?,
                live_derived: row.opt_text("live_derived")?,
                draft_updated_at: row.opt_time("draft_updated_at")?,
                draft_actor,
                draft_actor_names,
                doc_hash: match doc {
                    Some(_) => row.opt_text("doc_hash")?,
                    None => None,
                },
                doc_body: match doc {
                    Some(doc) if doc.body => row.opt_text("body")?,
                    _ => None,
                },
            })
        })
        .collect()
}

/// The localization row a write on (`leaf`, `site`) needs, or why there is none: `NotFound`
/// (no such leaf, or the site is not of its group), `Trashed`, `NotLocalized` (a placeholder),
/// in that order (7.1 step 3).
pub(crate) fn pick<'r>(
    shared: &Shared,
    leaf: LeafId,
    site: &str,
    rows: &'r [LocRow],
) -> Result<&'r LocRow, StorageError> {
    let not_found = || StorageError::NotFound {
        leaf: Some(leaf),
        site: Some(site.to_owned()),
    };
    let first = rows.first().ok_or_else(not_found)?;
    if !in_group(shared, &first.site_group, site) {
        return Err(not_found());
    }
    if let Some(item) = first.trashed_in {
        return Err(StorageError::Trashed { leaf, item });
    }
    match rows.iter().find(|row| row.site == site) {
        Some(row) if row.state != LocalizationState::Absent => Ok(row),
        _ => Err(StorageError::NotLocalized {
            leaf,
            site: site.to_owned(),
        }),
    }
}

/// `Stale` with the stored version of a working draft and the stamp of the write that produced
/// it (7.1 step 3).
pub(crate) fn stale(row: &LocRow) -> StorageError {
    let current = u64::try_from(row.version).ok().and_then(Version::new);
    match (current, row.draft_actor, row.draft_updated_at) {
        (Some(current), Some(actor), Some(at)) => StorageError::Stale {
            current,
            actor,
            names: row.draft_actor_names.clone(),
            at,
        },
        _ => corrupt("a working draft without a version or a stamp"),
    }
}

/// Whether `site` is a site of the group `group` in the registry.
pub(crate) fn in_group(shared: &Shared, group: &str, site: &str) -> bool {
    shared
        .sites
        .group(group)
        .is_some_and(|group| group.sites().iter().any(|known| known.handle() == site))
}

// --- The stored status (6.5) ---------------------------------------------------------------------

/// The stored status of 6.5 as a SQL expression over a localization row, the first match top
/// down. Each argument is the expression of an input after the write: `reachable`, the working
/// draft's hash, the live version's hash and the scheduled snapshot's hash (`NULL` when there is
/// none).
pub(crate) fn status_case(reachable: &str, draft: &str, live: &str, scheduled: &str) -> String {
    format!(
        "CASE WHEN state <> 'enabled' OR NOT {reachable} THEN 'disabled' \
         WHEN {scheduled} IS NOT NULL THEN 'scheduled' \
         WHEN {live} IS NULL THEN 'draft' \
         WHEN {live} = {draft} THEN 'published' \
         ELSE 'changed' END"
    )
}

// --- Titles (4.4, 8.3) ---------------------------------------------------------------------------

/// The sort key of a text (8.3): its search tokens joined by single spaces, cut to 255 scalar
/// values.
pub(crate) fn sort_key(text: &str) -> String {
    crate::search::key(text)
        .chars()
        .take(MAX_TEXT_INDEX_CHARS)
        .collect()
}

/// The stored title of a document and its sort key (4.4): `SchemaDescription::title_of`, stored
/// as returned, possibly empty.
pub(crate) fn title_of(shared: &Shared, content_type: &str, fields: &Fields) -> (String, String) {
    let title = shared.schema.title_of(content_type, fields);
    let key = sort_key(&title);
    (title, key)
}

/// The title of a stored envelope, read in Rust.
pub(crate) fn title_of_envelope(
    shared: &Shared,
    content_type: &str,
    envelope: &str,
) -> Result<(Document, String, String), StorageError> {
    let document = Document::from_envelope(envelope)?;
    let (title, key) = title_of(shared, content_type, &document.fields);
    Ok((document, title, key))
}

// --- The stamp of a write (5.3) ------------------------------------------------------------------

/// The columns a stamp is stored in: the actor's kind and id, the user behind it (the user, or a
/// token's owner; none for the system actor), the names as the stamp gave them, and the time.
pub(crate) struct StampColumns {
    pub(crate) kind: &'static str,
    pub(crate) id: Option<Uuid>,
    pub(crate) user: Option<Uuid>,
    pub(crate) name: Option<String>,
    pub(crate) token_name: Option<String>,
    pub(crate) at: DateTime<Utc>,
}

impl StampColumns {
    pub(crate) fn of(stamp: &Stamp) -> StampColumns {
        let user = match stamp.actor {
            StampActor::User(user) => Some(user.as_uuid()),
            StampActor::Token(_) => stamp.names.user.map(|user| user.as_uuid()),
            StampActor::System => None,
        };
        StampColumns {
            kind: stamp.actor.kind(),
            id: stamp.actor.id(),
            user,
            name: stamp.names.name.clone(),
            token_name: stamp.names.token_name.clone(),
            at: super::time::truncate(stamp.at),
        }
    }
}
