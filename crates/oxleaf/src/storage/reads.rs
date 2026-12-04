//! The reads of the storage contract (docs/spec/storage.md 5.1), shared by both backends and by
//! the storage handle and a `Tx`: each takes the [`Exec`] it runs on. Through the handle every
//! statement is a single, self-contained statement (5.6); through a `Tx` reads see the
//! transaction's own writes (5.5 rule 3).
//!
//! Set reads never return a leaf in the trash; point reads by id also answer for one (5.2).

use super::exec::{Bind, Exec, Row};
use super::rows::{self, SUMMARY_FROM, summary, summary_columns};
use super::{
    Document, IndexStatus, LeafSummary, Revision, RevisionMeta, ScanPage, ScanSpec, StampSource,
    StorageError, StorageStats, StoredLeaf, TargetRow, UsageList, UsageQuery, Variant,
};
use crate::id::{LeafId, RevisionId};
use crate::query::{Found, QuerySpec};
use crate::search::{AssetHit, AssetSearch, LeafHit, LeafSearch, SearchPage};

// --- Leaves: section 10 ----------------------------------------------------------------------------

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

/// One leaf on one site with the document of `variant`, in one statement (13.2), as the reads of
/// 10.5 return it: outside the trash, and for the working draft a localization (enabled or
/// disabled, reachable or not); for the live version an enabled, reachable localization with a
/// live version.
async fn stored_leaf(
    exec: &mut Exec<'_>,
    condition: &str,
    binds: Vec<Bind>,
    variant: Variant,
) -> Result<Option<StoredLeaf>, StorageError> {
    let backend = exec.backend();
    let (copy, visible) = match variant {
        Variant::Draft => ("dd", "dd.leaf_id IS NOT NULL"),
        Variant::Live => (
            "dl",
            "dl.leaf_id IS NOT NULL AND c.state = 'enabled' AND c.reachable",
        ),
    };
    let sql = format!(
        "SELECT {}, {}, {copy}.hash AS doc_hash, {} {SUMMARY_FROM} \
         WHERE {condition} AND NOT c.trashed AND {visible}",
        summary_columns(backend),
        backend.json_column(&format!("{copy}.body")),
        backend.time_column(&format!("{copy}.written_at")),
    );
    let Some(row) = exec.fetch_optional(&sql, binds).await? else {
        return Ok(None);
    };
    Ok(Some(StoredLeaf {
        summary: summary(&row)?,
        variant,
        document: Document::from_envelope(&row.text("body")?)?,
        hash: row.text("doc_hash")?,
        written_at: row.time("written_at")?,
    }))
}

pub(crate) async fn head(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Option<LeafSummary>, StorageError> {
    let sql = format!(
        "SELECT {} {SUMMARY_FROM} WHERE c.leaf_id = $1 AND c.site = $2",
        summary_columns(exec.backend())
    );
    exec.fetch_optional(&sql, vec![leaf.into(), site.into()])
        .await?
        .map(|row| summary(&row))
        .transpose()
}

/// Every site of the leaf's group, in the group's site order; rows of a site that is no longer
/// declared are kept in the database and left out here (section 3).
pub(crate) async fn localizations(
    exec: &mut Exec<'_>,
    leaf: LeafId,
) -> Result<Vec<LeafSummary>, StorageError> {
    let shared = exec.shared();
    let sql = format!(
        "SELECT {} {SUMMARY_FROM} WHERE c.leaf_id = $1",
        summary_columns(exec.backend())
    );
    let rows = exec.fetch_all(&sql, vec![leaf.into()]).await?;
    let mut summaries = rows.iter().map(summary).collect::<Result<Vec<_>, _>>()?;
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

/// The ancestors of a leaf on a site, from the top down, without the leaf itself and without
/// the `/_data` system node; leaves in the trash are left out (5.2).
pub(crate) async fn ancestors(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Vec<LeafSummary>, StorageError> {
    let Some(row) = exec
        .fetch_optional(
            "SELECT lineage FROM oxleaf_leaves WHERE id = $1",
            vec![leaf.into()],
        )
        .await?
    else {
        return Ok(Vec::new());
    };
    let lineage = row.text("lineage")?;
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
    let mut binds: Vec<Bind> = vec![site.into()];
    binds.extend(above.iter().map(|id| Bind::from(*id)));
    let sql = format!(
        "SELECT {} {SUMMARY_FROM} WHERE c.site = $1 AND NOT c.trashed AND c.leaf_id IN ({}) \
         ORDER BY l.depth",
        summary_columns(exec.backend()),
        list.join(", ")
    );
    exec.fetch_all(&sql, binds)
        .await?
        .iter()
        .map(summary)
        .collect()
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
        .fetch_optional(&sql, vec![leaf.into()])
        .await?
        .map_or(Ok(0), |row| row.int("n"))?;
    Ok(u64::try_from(count).unwrap_or(0))
}

// --- Revisions: 7.4 --------------------------------------------------------------------------------

/// The columns of a revision's metadata.
const REVISION_COLUMNS: &str = "r.id, r.number, r.event, r.actor_kind, r.actor_id, \
     r.actor_user_id, r.actor_name, r.actor_token_name, r.source, r.autosave_run, r.title, r.hash, \
     r.bytes";

fn revision_columns(exec: &Exec<'_>) -> String {
    let backend = exec.backend();
    format!(
        "{REVISION_COLUMNS}, {}, {}",
        backend.time_column("r.created_at"),
        backend.json_column("r.details")
    )
}

fn revision_meta(row: &Row) -> Result<RevisionMeta, StorageError> {
    let corrupt = |what: &str| StorageError::Database {
        message: format!("a stored revision holds {what}"),
    };
    let (actor, actor_names) = rows::actor(row, "actor_")?;
    Ok(RevisionMeta {
        id: RevisionId::from_uuid(row.uuid("id")?).map_err(|_| corrupt("the nil UUID"))?,
        number: rows::number(row, "number")?,
        event: row.text("event")?,
        actor: actor.ok_or_else(|| corrupt("no actor"))?,
        actor_names,
        source: StampSource::from_stored(&row.text("source")?)
            .ok_or_else(|| corrupt("an unknown source"))?,
        autosave_run: row.opt_uuid("autosave_run")?,
        created_at: row.time("created_at")?,
        title: row.text("title")?,
        hash: row.text("hash")?,
        bytes: rows::number(row, "bytes")?,
        details: row.opt_json("details")?,
    })
}

/// The metadata of every revision of a leaf on a site, highest number first.
pub(crate) async fn revisions(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Vec<RevisionMeta>, StorageError> {
    let sql = format!(
        "SELECT {} FROM oxleaf_revisions r WHERE r.leaf_id = $1 AND r.site = $2 \
         ORDER BY r.number DESC",
        revision_columns(exec)
    );
    exec.fetch_all(&sql, vec![leaf.into(), site.into()])
        .await?
        .iter()
        .map(revision_meta)
        .collect()
}

/// One revision with its document, or `None`.
pub(crate) async fn revision(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    number: u32,
) -> Result<Option<Revision>, StorageError> {
    let sql = format!(
        "SELECT {}, {} FROM oxleaf_revisions r \
         WHERE r.leaf_id = $1 AND r.site = $2 AND r.number = $3",
        revision_columns(exec),
        exec.backend().json_column("r.body")
    );
    let Some(row) = exec
        .fetch_optional(&sql, vec![leaf.into(), site.into(), number.into()])
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(Revision {
        meta: revision_meta(&row)?,
        document: Document::from_envelope(&row.text("body")?)?,
    }))
}

// --- The relation index: section 9 -----------------------------------------------------------------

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

// --- Search: section 11 ----------------------------------------------------------------------------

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

// --- Maintenance: 8.6, 8.7, 13.3 -------------------------------------------------------------------

/// The stored copies of a content type, page by page (8.7); see `maintenance`.
pub(crate) async fn scan(exec: &mut Exec<'_>, spec: &ScanSpec) -> Result<ScanPage, StorageError> {
    super::maintenance::scan(exec, spec).await
}

/// Which scopes of the derived rows are stale (8.6); see `index_state`.
pub(crate) async fn index_status(exec: &mut Exec<'_>) -> Result<IndexStatus, StorageError> {
    super::index_state::status(exec).await
}

/// What storage holds, in aggregate statements (13.3); see `maintenance`.
pub(crate) async fn stats(exec: &mut Exec<'_>) -> Result<StorageStats, StorageError> {
    super::maintenance::stats(exec).await
}
