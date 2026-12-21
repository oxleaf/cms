//! The reads of the storage contract, shared by both backends and by the storage handle and a `Tx`:
//! each takes the [`Exec`] it runs on. Through the handle every statement is a single,
//! self-contained statement; through a `Tx` reads see the transaction's own writes.
//!
//! Set reads never return a leaf in the trash; point reads by id also answer for one.

use laravel::db::{FromRow, Row, Value};
use laravel::time::Timestamp;

use super::exec::{Exec, StoredJson};
use super::rows::{self, SUMMARY_COLUMNS, SUMMARY_FROM, SummaryRow};
use super::{
    Document, IndexStatus, LeafSummary, Revision, RevisionMeta, ScanPage, ScanSpec, StampSource,
    StorageError, StorageStats, StoredLeaf, TargetRow, UsageList, UsageQuery, Variant,
};
use crate::id::{LeafId, RevisionId};
use crate::query::{Found, QuerySpec};
use crate::search::{AssetHit, AssetSearch, LeafHit, LeafSearch, SearchPage};

pub(crate) async fn find(exec: &mut Exec<'_>, spec: &QuerySpec) -> Result<Found, StorageError> {
    super::find::find(exec, spec).await
}

pub(crate) async fn count(exec: &mut Exec<'_>, spec: &QuerySpec) -> Result<u64, StorageError> {
    super::find::count(exec, spec).await
}

pub(crate) async fn resolve_path(
    exec: &mut Exec<'_>,
    site: &str,
    path: &str,
    variant: Variant,
) -> Result<Option<StoredLeaf>, StorageError> {
    stored_leaf(
        exec,
        "c.site = $1 AND c.path = $2",
        vec![site.into(), path.into()],
        variant,
    )
    .await
}

pub(crate) async fn resolve_paths(
    exec: &mut Exec<'_>,
    site: &str,
    paths: &[&str],
    variant: Variant,
) -> Result<Vec<StoredLeaf>, StorageError> {
    let mut paths = paths.to_vec();
    paths.sort_unstable();
    paths.dedup();
    let mut leaves = Vec::with_capacity(paths.len());
    for batch in paths.chunks(super::limits::MAX_IDS) {
        let mut st = super::find::Statement::new(exec.backend());
        let site = st.bind(site.to_owned());
        let paths = super::find::in_list(
            &mut st,
            "c.path",
            batch.iter().map(|path| (*path).to_owned()),
        );
        let sql = stored_sql(&format!("c.site = {site} AND {paths}"), variant);
        for row in exec.fetch_all::<StoredRow>(&sql, st.binds).await? {
            leaves.push(row.into_leaf(variant)?);
        }
    }
    Ok(leaves)
}

pub(crate) async fn load(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    variant: Variant,
) -> Result<Option<StoredLeaf>, StorageError> {
    stored_leaf(
        exec,
        "c.leaf_id = $1 AND c.site = $2",
        vec![leaf.into(), site.into()],
        variant,
    )
    .await
}

/// One leaf on one site with the document of `variant`, in one statement, as the leaf reads return
/// it: outside the trash, and for the working draft a localization (enabled or disabled, reachable
/// or not); for the live version an enabled, reachable localization with a live version.
async fn stored_leaf(
    exec: &mut Exec<'_>,
    condition: &str,
    binds: Vec<Value<'_>>,
    variant: Variant,
) -> Result<Option<StoredLeaf>, StorageError> {
    let sql = stored_sql(condition, variant);
    exec.fetch_optional::<StoredRow>(&sql, binds)
        .await?
        .map(|row| row.into_leaf(variant))
        .transpose()
}

fn stored_sql(condition: &str, variant: Variant) -> String {
    let (copy, visible) = match variant {
        Variant::Draft => ("dd", "dd.leaf_id IS NOT NULL"),
        Variant::Live => (
            "dl",
            "dl.leaf_id IS NOT NULL AND c.state = 'enabled' AND c.reachable",
        ),
    };
    format!(
        "SELECT {SUMMARY_COLUMNS}, {copy}.body AS body, {copy}.hash AS doc_hash, \
         {copy}.written_at AS written_at {SUMMARY_FROM} \
         WHERE {condition} AND NOT c.trashed AND {visible}"
    )
}

/// A row of a summary with one stored copy.
struct StoredRow {
    summary: LeafSummary,
    body: serde_json::Value,
    hash: String,
    written_at: Timestamp,
}

impl StoredRow {
    fn into_leaf(self, variant: Variant) -> Result<StoredLeaf, StorageError> {
        Ok(StoredLeaf {
            summary: self.summary,
            variant,
            document: Document::from_value(self.body)?,
            hash: self.hash,
            written_at: self.written_at,
        })
    }
}

impl FromRow for StoredRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(StoredRow {
            summary: rows::summary(row)?,
            body: row.try_get("body")?,
            hash: row.try_get("doc_hash")?,
            written_at: row.try_get("written_at")?,
        })
    }
}

pub(crate) async fn head(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Option<LeafSummary>, StorageError> {
    let sql =
        format!("SELECT {SUMMARY_COLUMNS} {SUMMARY_FROM} WHERE c.leaf_id = $1 AND c.site = $2");
    Ok(exec
        .fetch_optional::<SummaryRow>(&sql, vec![leaf.into(), site.into()])
        .await?
        .map(|row| row.0))
}

/// Every site of the leaf's group, in the group's site order; rows of a site that is no longer
/// declared are kept in the database and left out here.
pub(crate) async fn localizations(
    exec: &mut Exec<'_>,
    leaf: LeafId,
) -> Result<Vec<LeafSummary>, StorageError> {
    let shared = exec.shared();
    let sql = format!("SELECT {SUMMARY_COLUMNS} {SUMMARY_FROM} WHERE c.leaf_id = $1");
    let mut summaries: Vec<LeafSummary> = exec
        .fetch_all::<SummaryRow>(&sql, vec![leaf.into()])
        .await?
        .into_iter()
        .map(|row| row.0)
        .collect();
    let Some(group) = summaries
        .first()
        .and_then(|first| shared.sites.group(&first.site_group))
    else {
        return Ok(Vec::new());
    };
    let order: Vec<&str> = group.sites().iter().map(|site| site.handle()).collect();
    summaries.retain(|summary| order.contains(&summary.site.as_str()));
    summaries.sort_by_key(|summary| order.iter().position(|site| *site == summary.site));
    Ok(summaries)
}

/// The ancestors of a leaf on a site, from the top down, without the leaf itself and without the
/// `/_data` system node; leaves in the trash are left out.
pub(crate) async fn ancestors(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Vec<LeafSummary>, StorageError> {
    let Some(lineage) = exec
        .fetch_optional::<String>(
            "SELECT lineage FROM oxleaf_leaves WHERE id = $1",
            vec![leaf.into()],
        )
        .await?
    else {
        return Ok(Vec::new());
    };
    let ids: Vec<LeafId> = lineage
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<LeafId>())
        .collect::<Result<_, _>>()
        .map_err(|_| StorageError::Database {
            message: format!("a stored lineage is not a list of leaf ids: {lineage:?}"),
        })?;
    let above = ids.split_last().map_or(&[][..], |(_, above)| above);
    if above.is_empty() {
        return Ok(Vec::new());
    }
    let list: Vec<String> = (0..above.len()).map(|i| format!("${}", i + 2)).collect();
    let mut binds: Vec<Value<'_>> = vec![site.into()];
    binds.extend(above.iter().map(Into::into));
    let sql = format!(
        "SELECT {SUMMARY_COLUMNS} {SUMMARY_FROM} WHERE c.site = $1 AND NOT c.trashed \
         AND c.leaf_id IN ({}) ORDER BY l.depth",
        list.join(", ")
    );
    Ok(exec
        .fetch_all::<SummaryRow>(&sql, binds)
        .await?
        .into_iter()
        .map(|row| row.0)
        .collect())
}

/// The leaves below a leaf at any depth; the trash is counted only with `include_trashed`.
pub(crate) async fn descendant_count(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    include_trashed: bool,
) -> Result<u64, StorageError> {
    let trash = if include_trashed {
        ""
    } else {
        " AND d.trashed_in IS NULL"
    };
    let sql = format!(
        "SELECT count(d.id) AS n FROM oxleaf_leaves t JOIN oxleaf_leaves d \
         ON d.lineage > t.lineage AND d.lineage < t.lineage || '~' WHERE t.id = $1{trash}"
    );
    let count = exec
        .fetch_optional::<i64>(&sql, vec![leaf.into()])
        .await?
        .unwrap_or(0);
    Ok(u64::try_from(count).unwrap_or(0))
}

/// The columns of a revision's metadata.
const REVISION_COLUMNS: &str = "r.id, r.number, r.event, r.actor_kind, r.actor_id, \
     r.actor_user_id, r.actor_name, r.actor_token_name, r.source, r.autosave_run, r.title, r.hash, \
     r.bytes, r.created_at, r.details";

/// A revision's metadata from a row of [`REVISION_COLUMNS`].
fn revision_meta(row: &Row) -> laravel::Result<RevisionMeta> {
    let corrupt = |what: &str| laravel::Error::msg(format!("a stored revision holds {what}"));
    let (actor, actor_names) = rows::actor(row, "actor_")?;
    Ok(RevisionMeta {
        id: row.try_get::<RevisionId>("id")?,
        number: row.try_get("number")?,
        event: row.try_get("event")?,
        actor: actor.ok_or_else(|| corrupt("no actor"))?,
        actor_names,
        source: StampSource::from_stored(&row.try_get::<String>("source")?)
            .ok_or_else(|| corrupt("an unknown source"))?,
        autosave_run: row.try_get("autosave_run")?,
        created_at: row.try_get("created_at")?,
        title: row.try_get("title")?,
        hash: row.try_get("hash")?,
        bytes: row.try_get("bytes")?,
        details: row
            .try_get::<Option<StoredJson>>("details")?
            .map(|details| details.0),
    })
}

/// A row of [`REVISION_COLUMNS`].
struct MetaRow(RevisionMeta);

impl FromRow for MetaRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        revision_meta(row).map(MetaRow)
    }
}

/// A row of [`REVISION_COLUMNS`] with the revision's document.
struct RevisionRow {
    meta: RevisionMeta,
    body: serde_json::Value,
}

impl FromRow for RevisionRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(RevisionRow {
            meta: revision_meta(row)?,
            body: row.try_get("body")?,
        })
    }
}

/// The metadata of every revision of a leaf on a site, highest number first.
pub(crate) async fn revisions(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Vec<RevisionMeta>, StorageError> {
    let sql = format!(
        "SELECT {REVISION_COLUMNS} FROM oxleaf_revisions r WHERE r.leaf_id = $1 AND r.site = $2 \
         ORDER BY r.number DESC"
    );
    Ok(exec
        .fetch_all::<MetaRow>(&sql, vec![leaf.into(), site.into()])
        .await?
        .into_iter()
        .map(|row| row.0)
        .collect())
}

/// The metadata of the newest revision of a leaf on a site, without its document, or `None` for a
/// localization without revisions.
pub(crate) async fn newest_revision(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Option<RevisionMeta>, StorageError> {
    let sql = format!(
        "SELECT {REVISION_COLUMNS} FROM oxleaf_localizations c JOIN oxleaf_revisions r \
         ON r.leaf_id = c.leaf_id AND r.site = c.site AND r.number = c.last_revision \
         WHERE c.leaf_id = $1 AND c.site = $2"
    );
    Ok(exec
        .fetch_optional::<MetaRow>(&sql, vec![leaf.into(), site.into()])
        .await?
        .map(|row| row.0))
}

/// One revision with its document, or `None`.
pub(crate) async fn revision(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    number: u32,
) -> Result<Option<Revision>, StorageError> {
    let sql = format!(
        "SELECT {REVISION_COLUMNS}, r.body FROM oxleaf_revisions r \
         WHERE r.leaf_id = $1 AND r.site = $2 AND r.number = $3"
    );
    let Some(row) = exec
        .fetch_optional::<RevisionRow>(&sql, vec![leaf.into(), site.into(), number.into()])
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(Revision {
        meta: row.meta,
        document: Document::from_value(row.body)?,
    }))
}

pub(crate) async fn usages(
    exec: &mut Exec<'_>,
    query: &UsageQuery,
) -> Result<UsageList, StorageError> {
    super::usages::usages(exec, query).await
}

pub(crate) async fn targets(
    exec: &mut Exec<'_>,
    sources: &[LeafId],
    site: &str,
    variant: Variant,
) -> Result<Vec<TargetRow>, StorageError> {
    super::usages::targets(exec, sources, site, variant).await
}

pub(crate) async fn search_leaves(
    exec: &mut Exec<'_>,
    spec: &LeafSearch,
) -> Result<SearchPage<LeafHit>, StorageError> {
    super::fulltext::search_leaves(exec, spec).await
}

pub(crate) async fn search_assets(
    exec: &mut Exec<'_>,
    spec: &AssetSearch,
) -> Result<Vec<AssetHit>, StorageError> {
    super::fulltext::search_assets(exec, spec).await
}

/// The stored copies of a content type, page by page; see `maintenance`.
pub(crate) async fn scan(exec: &mut Exec<'_>, spec: &ScanSpec) -> Result<ScanPage, StorageError> {
    super::maintenance::scan(exec, spec).await
}

/// Which scopes of the derived rows are stale; see `index_state`.
pub(crate) async fn index_status(exec: &mut Exec<'_>) -> Result<IndexStatus, StorageError> {
    super::index_state::status(exec).await
}

/// What storage holds, in aggregate statements; see `maintenance`.
pub(crate) async fn stats(exec: &mut Exec<'_>) -> Result<StorageStats, StorageError> {
    super::maintenance::stats(exec).await
}
