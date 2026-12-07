//! Maintenance of stored content: the stable scan of every stored copy of a content type, the
//! rewrite of one copy by a content migration, the rename of a content type, and the storage
//! statistics.
//!
//! A rewrite keeps everything derived consistent as `write_draft` or `publish` would, but it is
//! not an edit: no revision is added, no stamp and no revision pointer changes, and only a
//! working draft's version grows. The scan and the rewrite reach leaves in the trash too, so a
//! content migration transforms every stored copy.

use laravel::time::Timestamp;

use super::derived::{self, Derived, INDEX_TABLES, Previous};
use laravel::db::{FromRow, Value};

use super::exec::Exec;
use super::find::{Statement, invalid};
use super::rows::{self, read_rows, status_case};
use super::tree::refresh_placeholders;
use super::{
    Backend, DocKind, DocStats, Document, ScanCursor, ScanItem, ScanPage, ScanSpec, StorageError,
    StorageStats,
};
use crate::id::{LeafId, RevisionId};

/// The largest page of a scan.
const MAX_SCAN_LIMIT: u32 = 500;

/// The fingerprint `rename_content_type` writes for both handles: never the SHA-256 of a plan, so
/// both scopes are stale until a rebuild writes their current fingerprints.
const STALE_FINGERPRINT: &str = "stale";

/// The position of a stored copy in a scan: `Draft`, `Live`, `Scheduled`, `Revision`.
const fn kind_rank(kind: DocKind) -> u8 {
    match kind {
        DocKind::Draft => 0,
        DocKind::Live => 1,
        DocKind::Scheduled => 2,
        DocKind::Revision => 3,
    }
}

fn kind_of_rank(rank: i64) -> Option<DocKind> {
    match rank {
        0 => Some(DocKind::Draft),
        1 => Some(DocKind::Live),
        2 => Some(DocKind::Scheduled),
        3 => Some(DocKind::Revision),
        _ => None,
    }
}

/// One page of the stored copies of a content type's leaves, the trash included, in the order
/// leaf `seq`, site handle, kind, revision number; one statement. The page asks for one copy
/// more than `limit`, so `next` is `None` exactly when nothing follows.
///
/// The content type is matched as stored: a handle the schema no longer declares still scans
/// (a content migration may need it), and one without leaves gives an empty page.
pub(crate) async fn scan(exec: &mut Exec<'_>, spec: &ScanSpec) -> Result<ScanPage, StorageError> {
    if !(1..=MAX_SCAN_LIMIT).contains(&spec.limit) {
        return Err(invalid(format!(
            "a scan returns 1 to {MAX_SCAN_LIMIT} copies per page"
        )));
    }
    let backend = exec.backend();
    let mut variants: Vec<&str> = spec
        .kinds
        .iter()
        .filter_map(|kind| kind.variant())
        .collect();
    variants.sort_unstable();
    variants.dedup();
    let revisions = spec.kinds.contains(&DocKind::Revision);
    if variants.is_empty() && !revisions {
        return Ok(ScanPage {
            items: Vec::new(),
            next: None,
        });
    }

    let mut st = Statement::new(backend);
    let content_type = st.bind(spec.content_type.clone());
    let mut branches = Vec::new();
    if let Some(list) = st.list(variants.iter().copied()) {
        branches.push(format!(
            "SELECT l.seq, d.site, CASE d.variant WHEN 'draft' THEN 0 WHEN 'live' THEN 1 ELSE 2 END \
             AS kind, 0 AS number, d.leaf_id, NULL AS revision_id, d.body \
             FROM oxleaf_documents d JOIN oxleaf_leaves l ON l.id = d.leaf_id \
             WHERE l.content_type = {content_type} AND d.variant {list}"
        ));
    }
    if revisions {
        branches.push(format!(
            "SELECT l.seq, r.site, 3 AS kind, r.number, r.leaf_id, r.id AS revision_id, r.body \
             FROM oxleaf_revisions r JOIN oxleaf_leaves l ON l.id = r.leaf_id \
             WHERE l.content_type = {content_type}"
        ));
    }
    let after = match &spec.after {
        None => String::new(),
        Some(ScanCursor {
            after: (seq, site, kind, number),
        }) => format!(
            " WHERE (x.seq, x.site, x.kind, x.number) > ({}, {}, {}, {})",
            st.bind(*seq),
            st.bind(site.clone()),
            st.bind(i64::from(*kind)),
            st.bind(*number),
        ),
    };
    let sql = format!(
        "SELECT x.seq, x.site, x.kind, x.number, x.leaf_id, x.revision_id, x.body \
         FROM ({}) x{after} ORDER BY x.seq, x.site, x.kind, x.number LIMIT {}",
        branches.join(" UNION ALL "),
        spec.limit + 1,
    );
    let rows: Vec<ScanRow> = exec.fetch_all(&sql, st.binds).await?;

    let limit = usize::try_from(spec.limit).unwrap_or(usize::MAX);
    let more = rows.len() > limit;
    let mut items = Vec::with_capacity(rows.len().min(limit));
    let mut last = None;
    for row in rows.into_iter().take(limit) {
        let kind = kind_of_rank(row.kind).ok_or_else(|| StorageError::Database {
            message: "a scanned copy holds an unknown kind".to_owned(),
        })?;
        last = Some((row.seq, row.site.clone(), kind_rank(kind), row.number));
        items.push(ScanItem {
            leaf: row.leaf_id,
            site: row.site,
            kind,
            revision: row.revision_id,
            document: Document::from_value(row.body)?,
        });
    }
    let next = if more {
        last.map(|after| ScanCursor { after })
    } else {
        None
    };
    Ok(ScanPage { items, next })
}

/// The content types of the stored leaves, the trash included, ascending and once each: a handle
/// the schema no longer declares is listed too, because its leaves still hold documents.
pub(crate) async fn stored_content_types(exec: &mut Exec<'_>) -> Result<Vec<String>, StorageError> {
    let mut content_types: Vec<String> = exec
        .fetch_all(
            "SELECT DISTINCT content_type FROM oxleaf_leaves ORDER BY content_type",
            Vec::new(),
        )
        .await?;
    // The database orders text by its collation; sorting here keeps byte order on both.
    content_types.sort();
    Ok(content_types)
}

/// A row of a scan page.
#[derive(FromRow)]
struct ScanRow {
    seq: i64,
    site: String,
    kind: i64,
    number: u32,
    leaf_id: LeafId,
    revision_id: Option<RevisionId>,
    body: serde_json::Value,
}

/// What a rewrite of a copy in `oxleaf_documents` needs of its localization.
#[derive(FromRow)]
struct CopyRow {
    content_type: String,
    site_group: String,
    title: String,
    draft_derived: Option<String>,
    live_derived: Option<String>,
    draft_updated_at: Option<Timestamp>,
}

/// Replaces one stored copy with `document`: its body, hash, size and title, and the derived
/// rows as `write_draft` or `publish` would. A working draft's version grows by one and its
/// status follows the new hash; nothing else changes (no revision, stamp or revision pointer,
/// and the search document keeps the time the working draft was last written).
pub(crate) async fn rewrite(
    exec: &mut Exec<'_>,
    item: &ScanItem,
    document: Document,
) -> Result<(), StorageError> {
    let prepared = document.prepare()?;
    let not_found = || StorageError::NotFound {
        leaf: Some(item.leaf),
        site: Some(item.site.clone()),
    };
    let Some(variant) = item.kind.variant() else {
        let id = item.revision.ok_or_else(not_found)?;
        return rewrite_revision(exec, item, id, &document, prepared).await;
    };
    let shared = exec.shared();
    let backend = exec.backend();
    let row: CopyRow = exec
        .fetch_optional(
            "SELECT l.content_type, l.site_group, c.title, c.draft_derived, c.live_derived, \
             c.draft_updated_at FROM oxleaf_documents d \
             JOIN oxleaf_localizations c ON c.leaf_id = d.leaf_id AND c.site = d.site \
             JOIN oxleaf_leaves l ON l.id = d.leaf_id \
             WHERE d.leaf_id = $1 AND d.site = $2 AND d.variant = $3",
            vec![item.leaf.into(), item.site.as_str().into(), variant.into()],
        )
        .await?
        .ok_or_else(not_found)?;

    exec.execute(
        &format!(
            "UPDATE oxleaf_documents SET body = {}, hash = $5, bytes = $6 \
             WHERE leaf_id = $1 AND site = $2 AND variant = $3",
            backend.json_param(4)
        ),
        vec![
            item.leaf.into(),
            item.site.as_str().into(),
            variant.into(),
            prepared.envelope.as_str().into(),
            prepared.hash.as_str().into(),
            prepared.bytes.into(),
        ],
    )
    .await?;

    let keys = || -> Vec<Value<'_>> { vec![item.leaf.into(), item.site.as_str().into()] };
    match item.kind {
        DocKind::Draft => {
            let (title, title_key) = rows::title_of(shared, &row.content_type, &document.fields);
            let derived = Derived::of_draft(shared, &row.content_type, &document, &title);
            let mut binds = keys();
            binds.extend([
                prepared.hash.as_str().into(),
                title.as_str().into(),
                title_key.into(),
                derived.digest().into(),
            ]);
            exec.execute(
                &format!(
                    "UPDATE oxleaf_localizations SET version = version + 1, draft_hash = $3, \
                     title = $4, title_key = $5, draft_derived = $6, status = {} \
                     WHERE leaf_id = $1 AND site = $2",
                    status_case("reachable", "$3", "live_hash", "scheduled_hash"),
                ),
                binds,
            )
            .await?;
            let title_changed = title != row.title;
            let at = row.draft_updated_at.unwrap_or_else(|| shared.clock.now());
            derived::draft_written(
                exec,
                item.leaf,
                &item.site,
                &derived,
                Previous::stored(row.draft_derived.as_deref()),
                at,
                title_changed,
            )
            .await?;
            if title_changed {
                let rows = read_rows(exec, item.leaf, None, false).await?;
                refresh_placeholders(exec, shared, item.leaf, &row.site_group, &rows).await?;
            }
        }
        DocKind::Live => {
            let (title, title_key) = rows::title_of(shared, &row.content_type, &document.fields);
            let derived = Derived::of_live(shared, &row.content_type, &document);
            let mut binds = keys();
            binds.extend([
                prepared.hash.as_str().into(),
                title.into(),
                title_key.into(),
                derived.digest().into(),
            ]);
            exec.execute(
                &format!(
                    "UPDATE oxleaf_localizations SET live_hash = $3, live_title = $4, \
                     live_title_key = $5, live_derived = $6, status = {} \
                     WHERE leaf_id = $1 AND site = $2",
                    status_case("reachable", "draft_hash", "$3", "scheduled_hash"),
                ),
                binds,
            )
            .await?;
            derived::live_written(
                exec,
                item.leaf,
                &item.site,
                &derived,
                Previous::stored(row.live_derived.as_deref()),
            )
            .await?;
        }
        // A revision returned above.
        DocKind::Scheduled | DocKind::Revision => {
            // A scheduled snapshot feeds no derived row.
            let mut binds = keys();
            binds.push(prepared.hash.as_str().into());
            exec.execute(
                &format!(
                    "UPDATE oxleaf_localizations SET scheduled_hash = $3, status = {} \
                     WHERE leaf_id = $1 AND site = $2",
                    status_case("reachable", "draft_hash", "live_hash", "$3"),
                ),
                binds,
            )
            .await?;
        }
    }
    Ok(())
}

/// Replaces the document of a revision: its body, hash, size and title. The number, the event, the
/// actor, the source and the time stay.
async fn rewrite_revision(
    exec: &mut Exec<'_>,
    item: &ScanItem,
    id: RevisionId,
    document: &Document,
    prepared: super::document::Prepared,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    let backend = exec.backend();
    let Some(content_type) = exec
        .fetch_optional::<String>(
            "SELECT l.content_type FROM oxleaf_revisions r JOIN oxleaf_leaves l ON l.id = r.leaf_id \
             WHERE r.id = $1 AND r.leaf_id = $2 AND r.site = $3",
            vec![id.into(), item.leaf.into(), item.site.as_str().into()],
        )
        .await?
    else {
        return Err(StorageError::NotFound {
            leaf: Some(item.leaf),
            site: Some(item.site.clone()),
        });
    };
    let (title, _) = rows::title_of(shared, &content_type, &document.fields);
    exec.execute(
        &format!(
            "UPDATE oxleaf_revisions SET body = {}, hash = $3, bytes = $4, title = $5 \
             WHERE id = $1",
            backend.json_param(2)
        ),
        vec![
            id.into(),
            prepared.envelope.into(),
            prepared.hash.into(),
            prepared.bytes.into(),
            title.into(),
        ],
    )
    .await?;
    Ok(())
}

/// Gives every leaf of content type `from`, in the tree and in the trash, the handle `to`, in
/// `oxleaf_leaves`, `oxleaf_localizations` and the typed index rows (the search documents carry no
/// content type), and marks the fingerprints of both handles stale. Returns the number of leaves
/// changed. Documents, versions, revisions and stamps are not touched.
pub(crate) async fn rename_content_type(
    exec: &mut Exec<'_>,
    from: &str,
    to: &str,
) -> Result<u64, StorageError> {
    let shared = exec.shared();
    if shared.schema.content_type(to).is_none() {
        return Err(StorageError::UnknownContentType {
            content_type: to.to_owned(),
        });
    }
    let binds = || -> Vec<Value<'_>> { vec![from.into(), to.into()] };
    let changed = exec
        .execute(
            "UPDATE oxleaf_leaves SET content_type = $2 WHERE content_type = $1",
            binds(),
        )
        .await?;
    exec.execute(
        "UPDATE oxleaf_localizations SET content_type = $2 WHERE content_type = $1",
        binds(),
    )
    .await?;
    for table in INDEX_TABLES {
        exec.execute(
            &format!("UPDATE {table} SET content_type = $2 WHERE content_type = $1"),
            binds(),
        )
        .await?;
    }

    // Both scopes are stale: a row with a fingerprint no plan has. Deleting the rows would not do,
    // because a scope without a row and without leaves counts as current.
    let mut scopes = vec![from, to];
    scopes.dedup();
    let mut binds: Vec<Value<'_>> = vec![STALE_FINGERPRINT.into(), shared.clock.now().into()];
    let values: Vec<String> = scopes
        .iter()
        .map(|scope| {
            binds.push((*scope).into());
            format!("(${}, $1, $2)", binds.len())
        })
        .collect();
    exec.execute(
        &format!(
            "INSERT INTO oxleaf_index_state (scope, fingerprint, rebuilt_at) VALUES {} \
             ON CONFLICT (scope) DO UPDATE SET fingerprint = excluded.fingerprint",
            values.join(", ")
        ),
        binds,
    )
    .await?;
    shared.current_scopes.forget();
    Ok(changed)
}

/// What storage holds, in one statement of aggregates. `database_bytes` is the database's size
/// on disk: `pg_database_size` on Postgres, page count times page size on SQLite.
pub(crate) async fn stats(exec: &mut Exec<'_>) -> Result<StorageStats, StorageError> {
    let backend = exec.backend();
    let count = |table: &str, condition: &str| format!("(SELECT count(*) FROM {table}{condition})");
    let bytes = |table: &str, condition: &str| {
        format!("(SELECT COALESCE(sum(bytes), 0) FROM {table}{condition})")
    };
    let mut columns = vec![
        format!("{} AS leaves", count("oxleaf_leaves", "")),
        format!(
            "{} AS leaves_in_trash",
            count("oxleaf_leaves", " WHERE trashed_in IS NOT NULL")
        ),
        format!(
            "{} AS localizations",
            count("oxleaf_localizations", " WHERE state <> 'absent'")
        ),
        format!(
            "{} AS placeholders",
            count("oxleaf_localizations", " WHERE state = 'absent'")
        ),
    ];
    for variant in ["draft", "live", "scheduled"] {
        let condition = format!(" WHERE variant = '{variant}'");
        columns.push(format!(
            "{} AS {variant}_count",
            count("oxleaf_documents", &condition)
        ));
        columns.push(format!(
            "{} AS {variant}_bytes",
            bytes("oxleaf_documents", &condition)
        ));
    }
    columns.push(format!(
        "{} AS revisions_count",
        count("oxleaf_revisions", "")
    ));
    columns.push(format!(
        "{} AS revisions_bytes",
        bytes("oxleaf_revisions", "")
    ));
    columns.push(format!(
        "{} AS relation_rows",
        count("oxleaf_relations", "")
    ));
    let index_rows: Vec<String> = INDEX_TABLES.iter().map(|table| count(table, "")).collect();
    columns.push(format!("({}) AS index_rows", index_rows.join(" + ")));
    columns.push(format!(
        "{} AS search_docs",
        count("oxleaf_search_docs", "")
    ));
    columns.push(match backend {
        Backend::Postgres => "pg_database_size(current_database()) AS database_bytes".to_owned(),
        Backend::Sqlite => "(SELECT p.page_count * s.page_size FROM pragma_page_count() p, \
                            pragma_page_size() s) AS database_bytes"
            .to_owned(),
    });
    let row: StatsRow = exec
        .fetch_optional(&format!("SELECT {}", columns.join(", ")), Vec::new())
        .await?
        .ok_or_else(|| StorageError::Database {
            message: "the statistics statement returned no row".to_owned(),
        })?;
    let number = |value: i64, column: &str| -> Result<u64, StorageError> {
        u64::try_from(value).map_err(|_| StorageError::Database {
            message: format!("the statistic {column} is negative"),
        })
    };
    let docs = |count: i64, bytes: i64, prefix: &str| -> Result<DocStats, StorageError> {
        Ok(DocStats {
            count: number(count, &format!("{prefix}_count"))?,
            bytes: number(bytes, &format!("{prefix}_bytes"))?,
        })
    };
    Ok(StorageStats {
        backend,
        leaves: number(row.leaves, "leaves")?,
        leaves_in_trash: number(row.leaves_in_trash, "leaves_in_trash")?,
        localizations: number(row.localizations, "localizations")?,
        placeholders: number(row.placeholders, "placeholders")?,
        drafts: docs(row.draft_count, row.draft_bytes, "draft")?,
        live: docs(row.live_count, row.live_bytes, "live")?,
        scheduled: docs(row.scheduled_count, row.scheduled_bytes, "scheduled")?,
        revisions: docs(row.revisions_count, row.revisions_bytes, "revisions")?,
        relation_rows: number(row.relation_rows, "relation_rows")?,
        index_rows: number(row.index_rows, "index_rows")?,
        search_docs: number(row.search_docs, "search_docs")?,
        database_bytes: row
            .database_bytes
            .and_then(|bytes| u64::try_from(bytes).ok()),
    })
}

/// The row of the statistics statement.
#[derive(FromRow)]
struct StatsRow {
    leaves: i64,
    leaves_in_trash: i64,
    localizations: i64,
    placeholders: i64,
    draft_count: i64,
    draft_bytes: i64,
    live_count: i64,
    live_bytes: i64,
    scheduled_count: i64,
    scheduled_bytes: i64,
    revisions_count: i64,
    revisions_bytes: i64,
    relation_rows: i64,
    index_rows: i64,
    search_docs: i64,
    database_bytes: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_scan_in_the_order_draft_live_scheduled_revision() {
        let kinds = [
            DocKind::Draft,
            DocKind::Live,
            DocKind::Scheduled,
            DocKind::Revision,
        ];
        for (rank, kind) in kinds.into_iter().enumerate() {
            let rank = i64::try_from(rank).expect("a rank");
            assert_eq!(i64::from(kind_rank(kind)), rank);
            assert_eq!(kind_of_rank(rank), Some(kind));
        }
        assert_eq!(kind_of_rank(4), None);
    }

    #[test]
    fn the_stale_fingerprint_is_no_sha256() {
        assert_ne!(STALE_FINGERPRINT.len(), 64);
    }
}
