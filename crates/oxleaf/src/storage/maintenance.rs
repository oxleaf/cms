//! Maintenance of stored content (docs/spec/storage.md 8.7, 13.3): the stable scan of every
//! stored copy of a content type, the rewrite of one copy by a content migration, the rename of
//! a content type, and the storage statistics.
//!
//! A rewrite keeps everything derived consistent as `write_draft` or `publish` would, but it is
//! not an edit: no revision is added, no stamp and no revision pointer changes, and only a
//! working draft's version grows. The scan and the rewrite reach leaves in the trash too, so a
//! content migration transforms every stored copy.

use chrono::{DateTime, Utc};

use super::derived::{self, Derived, INDEX_TABLES, Previous};
use super::exec::{Bind, Exec};
use super::find::{Statement, invalid};
use super::rows::{self, read_rows, status_case};
use super::tree::refresh_placeholders;
use super::{
    Backend, DocKind, DocStats, Document, ScanCursor, ScanItem, ScanPage, ScanSpec, StorageError,
    StorageStats,
};
use crate::id::RevisionId;

/// The largest page of a scan (8.7).
const MAX_SCAN_LIMIT: u32 = 500;

/// The fingerprint `rename_content_type` writes for both handles: never the SHA-256 of a plan,
/// so both scopes are stale until a rebuild writes their current fingerprints (8.6).
const STALE_FINGERPRINT: &str = "stale";

// --- Scanning (8.7) ------------------------------------------------------------------------------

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
    let content_type = st.bind(spec.content_type.as_str());
    let mut branches = Vec::new();
    if let Some(list) = st.list(variants.iter().copied()) {
        branches.push(format!(
            "SELECT l.seq, d.site, CASE d.variant WHEN 'draft' THEN 0 WHEN 'live' THEN 1 ELSE 2 END \
             AS kind, 0 AS number, d.leaf_id, NULL AS revision_id, {} \
             FROM oxleaf_documents d JOIN oxleaf_leaves l ON l.id = d.leaf_id \
             WHERE l.content_type = {content_type} AND d.variant {list}",
            backend.json_column("d.body"),
        ));
    }
    if revisions {
        branches.push(format!(
            "SELECT l.seq, r.site, 3 AS kind, r.number, r.leaf_id, r.id AS revision_id, {} \
             FROM oxleaf_revisions r JOIN oxleaf_leaves l ON l.id = r.leaf_id \
             WHERE l.content_type = {content_type}",
            backend.json_column("r.body"),
        ));
    }
    let after = match &spec.after {
        None => String::new(),
        Some(ScanCursor {
            after: (seq, site, kind, number),
        }) => format!(
            " WHERE (x.seq, x.site, x.kind, x.number) > ({}, {}, {}, {})",
            st.bind(*seq),
            st.bind(site.as_str()),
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
    let rows = exec.fetch_all(&sql, st.binds).await?;

    let corrupt = |what: &str| StorageError::Database {
        message: format!("a scanned copy holds {what}"),
    };
    let limit = usize::try_from(spec.limit).unwrap_or(usize::MAX);
    let more = rows.len() > limit;
    let mut items = Vec::with_capacity(rows.len().min(limit));
    let mut last = None;
    for row in rows.iter().take(limit) {
        let kind = kind_of_rank(row.int("kind")?).ok_or_else(|| corrupt("an unknown kind"))?;
        let revision = row
            .opt_uuid("revision_id")?
            .map(|id| RevisionId::from_uuid(id).map_err(|_| corrupt("the nil UUID")))
            .transpose()?;
        let site = row.text("site")?;
        let number = rows::number(row, "number")?;
        last = Some((row.int("seq")?, site.clone(), kind_rank(kind), number));
        items.push(ScanItem {
            leaf: rows::leaf_id(row, "leaf_id")?,
            site,
            kind,
            revision,
            document: Document::from_envelope(&row.text("body")?)?,
        });
    }
    let next = if more {
        last.map(|after| ScanCursor { after })
    } else {
        None
    };
    Ok(ScanPage { items, next })
}

// --- Rewriting (8.7) -----------------------------------------------------------------------------

/// What a rewrite of a copy in `oxleaf_documents` needs of its localization.
struct CopyRow {
    content_type: String,
    site_group: String,
    title: String,
    draft_derived: Option<String>,
    live_derived: Option<String>,
    draft_updated_at: Option<DateTime<Utc>>,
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
    let row = exec
        .fetch_optional(
            &format!(
                "SELECT l.content_type, l.site_group, c.title, c.draft_derived, c.live_derived, {} \
                 FROM oxleaf_documents d \
                 JOIN oxleaf_localizations c ON c.leaf_id = d.leaf_id AND c.site = d.site \
                 JOIN oxleaf_leaves l ON l.id = d.leaf_id \
                 WHERE d.leaf_id = $1 AND d.site = $2 AND d.variant = $3",
                backend.time_column("c.draft_updated_at"),
            ),
            vec![item.leaf.into(), item.site.as_str().into(), variant.into()],
        )
        .await?
        .ok_or_else(not_found)?;
    let row = CopyRow {
        content_type: row.text("content_type")?,
        site_group: row.text("site_group")?,
        title: row.text("title")?,
        draft_derived: row.opt_text("draft_derived")?,
        live_derived: row.opt_text("live_derived")?,
        draft_updated_at: row.opt_time("draft_updated_at")?,
    };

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
            Bind::Json(Some(prepared.envelope)),
            prepared.hash.as_str().into(),
            Bind::Int(Some(i64::try_from(prepared.bytes).unwrap_or(i64::MAX))),
        ],
    )
    .await?;

    let keys = || -> Vec<Bind> { vec![item.leaf.into(), item.site.as_str().into()] };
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
            // A scheduled snapshot feeds no derived row (8.4).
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

/// Replaces the document of a revision: its body, hash, size and title (4.4). The number, the
/// event, the actor, the source and the time stay.
async fn rewrite_revision(
    exec: &mut Exec<'_>,
    item: &ScanItem,
    id: RevisionId,
    document: &Document,
    prepared: super::document::Prepared,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    let backend = exec.backend();
    let Some(row) = exec
        .fetch_optional(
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
    let (title, _) = rows::title_of(shared, &row.text("content_type")?, &document.fields);
    exec.execute(
        &format!(
            "UPDATE oxleaf_revisions SET body = {}, hash = $3, bytes = $4, title = $5 \
             WHERE id = $1",
            backend.json_param(2)
        ),
        vec![
            id.into(),
            Bind::Json(Some(prepared.envelope)),
            prepared.hash.into(),
            Bind::Int(Some(i64::try_from(prepared.bytes).unwrap_or(i64::MAX))),
            title.into(),
        ],
    )
    .await?;
    Ok(())
}

// --- Renaming a content type (8.7) ---------------------------------------------------------------

/// Gives every leaf of content type `from`, in the tree and in the trash, the handle `to`, in
/// `oxleaf_leaves`, `oxleaf_localizations` and the typed index rows (the search documents carry
/// no content type, 3.8), and marks the fingerprints of both handles stale. Returns the number
/// of leaves changed. Documents, versions, revisions and stamps are not touched.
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
    let binds = || -> Vec<Bind> { vec![from.into(), to.into()] };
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

    // Both scopes are stale: a row with a fingerprint no plan has. Deleting the rows would not
    // do, because a scope without a row and without leaves counts as current (8.6).
    let backend = exec.backend();
    let mut scopes = vec![from, to];
    scopes.dedup();
    let mut binds: Vec<Bind> = vec![STALE_FINGERPRINT.into(), shared.clock.now().into()];
    let values: Vec<String> = scopes
        .iter()
        .map(|scope| {
            binds.push((*scope).into());
            format!("(${}, $1, {})", binds.len(), backend.time_param(2))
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

// --- Statistics (13.3) ---------------------------------------------------------------------------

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
    let row = exec
        .fetch_optional(&format!("SELECT {}", columns.join(", ")), Vec::new())
        .await?
        .ok_or_else(|| StorageError::Database {
            message: "the statistics statement returned no row".to_owned(),
        })?;
    let number = |column: &str| -> Result<u64, StorageError> {
        u64::try_from(row.int(column)?).map_err(|_| StorageError::Database {
            message: format!("the statistic {column} is negative"),
        })
    };
    let docs = |prefix: &str| -> Result<DocStats, StorageError> {
        Ok(DocStats {
            count: number(&format!("{prefix}_count"))?,
            bytes: number(&format!("{prefix}_bytes"))?,
        })
    };
    Ok(StorageStats {
        backend,
        leaves: number("leaves")?,
        leaves_in_trash: number("leaves_in_trash")?,
        localizations: number("localizations")?,
        placeholders: number("placeholders")?,
        drafts: docs("draft")?,
        live: docs("live")?,
        scheduled: docs("scheduled")?,
        revisions: docs("revisions")?,
        relation_rows: number("relation_rows")?,
        index_rows: number("index_rows")?,
        search_docs: number("search_docs")?,
        database_bytes: row
            .opt_int("database_bytes")?
            .and_then(|bytes| u64::try_from(bytes).ok()),
    })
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
