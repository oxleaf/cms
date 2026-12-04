//! The one place per write primitive where the derived rows of a document are brought up to date
//! inside the `Tx` of the write (docs/spec/storage.md 5.5 rule 2): the typed index rows (8.4),
//! the relation index (9.2) and the search documents (11.3, 11.7), with the digests
//! `draft_derived` and `live_derived` that let a write skip rows whose content did not change.
//!
//! The primitives of sections 6 and 7 compute a [`Derived`] from the document they store, write
//! its digest in the same statement as their own columns, and call these functions after their
//! primary rows. Every multi-row write is one statement per table (13.1).
//!
//! Search documents: one per row of `oxleaf_localizations` (placeholders too) and one per asset
//! outside the trash. Each has three token columns that storage produced (11.2): on Postgres as
//! `tsvector`s built with `array_to_tsvector(string_to_array(…))` (FA-9), on SQLite as an FTS5 row
//! whose rowid is the document's id. A document's `updated_at` is when the working draft was
//! written; a placeholder's is that of its fallback localization (11.3).

use chrono::{DateTime, Utc};

use super::exec::{Bind, Exec, Shared};
use super::plan::{Extracted, SearchColumns, cut_tokens, target_parts, token_string};
use super::{Backend, Document, StorageError};
use crate::id::{AssetId, LeafId};
use crate::search::AssetSearchDoc;

/// The four typed index tables (3.6).
pub(crate) const INDEX_TABLES: [&str; 4] = [
    "oxleaf_index_text",
    "oxleaf_index_number",
    "oxleaf_index_datetime",
    "oxleaf_index_bool",
];

/// Relation rows per `INSERT`, well below every bind limit.
const RELATION_CHUNK: usize = 1_000;

// --- The derived rows of a stored copy -----------------------------------------------------------

/// The derived rows of one working draft or live version, and their digest (8.4).
#[derive(Clone, Debug)]
pub(crate) struct Derived {
    extracted: Extracted,
    digest: String,
}

impl Derived {
    /// The rows of a working draft whose stored title is `title`: index values, references and
    /// the search document.
    pub(crate) fn of_draft(
        shared: &Shared,
        content_type: &str,
        document: &Document,
        title: &str,
    ) -> Derived {
        Derived::new(Extracted::of(
            &shared.schema,
            &shared.plan,
            content_type,
            document,
            Some(title),
        ))
    }

    /// The rows of a live version: index values and references.
    pub(crate) fn of_live(shared: &Shared, content_type: &str, document: &Document) -> Derived {
        Derived::new(Extracted::of(
            &shared.schema,
            &shared.plan,
            content_type,
            document,
            None,
        ))
    }

    fn new(extracted: Extracted) -> Derived {
        let digest = extracted.digest();
        Derived { extracted, digest }
    }

    /// The digest to store in `draft_derived` or `live_derived`.
    pub(crate) fn digest(&self) -> &str {
        &self.digest
    }

    /// The columns of the search document of a working draft; `None` for a live version.
    pub(crate) fn search(&self) -> Option<&SearchColumns> {
        self.extracted.search.as_ref()
    }
}

/// What the derived rows of a stored copy were before a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Previous<'a> {
    /// There are none: the copy did not exist (a new localization, a first publish).
    Nothing,
    /// The rows of a document with this digest.
    Digest(&'a str),
}

impl<'a> Previous<'a> {
    /// The previous rows by the stored digest column: `NULL` means there are none, because every
    /// write of a copy stores its digest with its rows.
    pub(crate) fn stored(digest: Option<&'a str>) -> Previous<'a> {
        digest.map_or(Previous::Nothing, Previous::Digest)
    }
}

/// The working draft of (`leaf`, `site`) was written at `at`: its `draft` index and relation rows
/// and its search document follow `derived` (8.4, 9.2, 11.7). When the digest is unchanged only
/// the documents' `updated_at` follows (the localization's own and that of the placeholders whose
/// fallback it is). `title_changed`: the caller refreshes the placeholders, which carries their
/// `updated_at` too.
pub(crate) async fn draft_written(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    derived: &Derived,
    previous: Previous<'_>,
    at: DateTime<Utc>,
    title_changed: bool,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    let has_placeholders = shared
        .sites
        .group_of(site)
        .is_some_and(|group| group.sites().len() > 1);
    if previous == Previous::Digest(derived.digest()) {
        let placeholders = has_placeholders && !title_changed;
        return touch_documents(exec, leaf, site, at, true, placeholders).await;
    }
    if previous != Previous::Nothing {
        delete_rows(exec, leaf, site, "draft").await?;
    }
    insert_rows(exec, leaf, site, "draft", &derived.extracted).await?;
    if let Some(search) = &derived.extracted.search {
        let doc = SearchDoc {
            key: leaf_doc_key(leaf, site),
            kind: "leaf",
            leaf: Some(leaf),
            site: Some(site.to_owned()),
            asset: None,
            columns: search.clone(),
            updated_at: at,
        };
        put_documents(exec, &[doc]).await?;
    }
    if previous != Previous::Nothing && has_placeholders && !title_changed {
        touch_documents(exec, leaf, site, at, false, true).await?;
    }
    Ok(())
}

/// The live version of (`leaf`, `site`) was replaced by `publish`: its `live` index and relation
/// rows follow `derived` (8.4, 9.2); nothing is written when the digest is unchanged.
pub(crate) async fn live_written(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    derived: &Derived,
    previous: Previous<'_>,
) -> Result<(), StorageError> {
    if previous == Previous::Digest(derived.digest()) {
        return Ok(());
    }
    if previous != Previous::Nothing {
        delete_rows(exec, leaf, site, "live").await?;
    }
    insert_rows(exec, leaf, site, "live", &derived.extracted).await
}

/// The live version of (`leaf`, `site`) was deleted by `unpublish`: its `live` index and relation
/// rows go (8.4, 9.2). The caller clears `live_derived`.
pub(crate) async fn live_removed(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    previous: Previous<'_>,
) -> Result<(), StorageError> {
    if previous == Previous::Nothing {
        return Ok(());
    }
    delete_rows(exec, leaf, site, "live").await
}

/// A leaf was created with one placeholder row per site of its group at `at` (6.2): each
/// placeholder has a search document with the empty title until the leaf has a localization
/// (11.3).
pub(crate) async fn leaf_created(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    sites: &[String],
    at: DateTime<Utc>,
) -> Result<(), StorageError> {
    put_placeholder_documents(exec, leaf, sites, "", at).await
}

/// Inserts or replaces the search documents of placeholders of `leaf` on `sites`, with the
/// display title `title` and the time `updated_at` (11.3). One statement per table.
pub(crate) async fn put_placeholder_documents(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    sites: &[String],
    title: &str,
    updated_at: DateTime<Utc>,
) -> Result<(), StorageError> {
    let columns = SearchColumns::title_only(title);
    let docs: Vec<SearchDoc> = sites
        .iter()
        .map(|site| SearchDoc {
            key: leaf_doc_key(leaf, site),
            kind: "leaf",
            leaf: Some(leaf),
            site: Some(site.clone()),
            asset: None,
            columns: columns.clone(),
            updated_at,
        })
        .collect();
    put_documents(exec, &docs).await
}

/// The placeholders of `leaf` on `sites` got the display title `title` from `fallback` (4.5):
/// their search documents carry it, with the `updated_at` of the fallback localization (11.3).
/// Without a fallback (no localization yet) the title is empty and `updated_at` stays.
pub(crate) async fn placeholders_refreshed(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    title: &str,
    fallback: Option<&str>,
    sites: &[String],
) -> Result<(), StorageError> {
    if sites.is_empty() {
        return Ok(());
    }
    let columns = SearchColumns::title_only(title);
    let backend = exec.backend();

    let mut binds: Vec<Bind> = vec![columns.title_key.as_str().into()];
    let set = match fallback {
        Some(fallback) => {
            binds.push(leaf.into());
            binds.push(fallback.into());
            "title_key = $1, updated_at = COALESCE((SELECT c.draft_updated_at \
             FROM oxleaf_localizations c WHERE c.leaf_id = $2 AND c.site = $3), updated_at)"
        }
        None => "title_key = $1",
    };
    let keys = key_list(
        &mut binds,
        sites.iter().map(|site| leaf_doc_key(leaf, site)),
    );
    exec.execute(
        &format!("UPDATE oxleaf_search_docs SET {set} WHERE doc_key IN ({keys})"),
        binds,
    )
    .await?;

    let mut binds: Vec<Bind> = vec![columns.title.as_str().into()];
    let keys = key_list(
        &mut binds,
        sites.iter().map(|site| leaf_doc_key(leaf, site)),
    );
    let set = match backend {
        Backend::Postgres => format!("title_tsv = {t}, all_tsv = {t}", t = tsvector(1)),
        Backend::Sqlite => "c_title = $1".to_owned(),
    };
    exec.execute(
        &format!(
            "UPDATE oxleaf_search SET {set} WHERE {} IN \
             (SELECT id FROM oxleaf_search_docs WHERE doc_key IN ({keys}))",
            search_key(backend)
        ),
        binds,
    )
    .await?;
    Ok(())
}

/// Deletes the search rows, the relation rows whose source they are and the typed index rows of
/// every leaf whose lineage starts with `lineage`, in that order: the first three steps of
/// `purge` (6.7). Relation rows that point at those leaves stay.
pub(crate) async fn purge_rows(exec: &mut Exec<'_>, lineage: &str) -> Result<(), StorageError> {
    let backend = exec.backend();
    let leaves = "SELECT id FROM oxleaf_leaves WHERE lineage >= $1 AND lineage < $2";
    let range = || -> Vec<Bind> { vec![lineage.into(), format!("{lineage}~").into()] };
    exec.execute(
        &format!(
            "DELETE FROM oxleaf_search WHERE {} IN \
             (SELECT d.id FROM oxleaf_search_docs d WHERE d.leaf_id IN ({leaves}))",
            search_key(backend)
        ),
        range(),
    )
    .await?;
    exec.execute(
        &format!("DELETE FROM oxleaf_search_docs WHERE leaf_id IN ({leaves})"),
        range(),
    )
    .await?;
    exec.execute(
        &format!("DELETE FROM oxleaf_relations WHERE source_leaf_id IN ({leaves})"),
        range(),
    )
    .await?;
    for table in INDEX_TABLES {
        exec.execute(
            &format!("DELETE FROM {table} WHERE leaf_id IN ({leaves})"),
            range(),
        )
        .await?;
    }
    Ok(())
}

// --- Rebuild (8.6) ------------------------------------------------------------------------------

/// Deletes the typed index rows and the relation rows of every copy of `leaves` (both variants,
/// every site): the first step of a rebuild batch, which then inserts the recomputed rows with
/// [`insert_copy_rows`]. One statement per table.
pub(crate) async fn delete_leaves_rows(
    exec: &mut Exec<'_>,
    leaves: &[LeafId],
) -> Result<(), StorageError> {
    if leaves.is_empty() {
        return Ok(());
    }
    let list: Vec<String> = (1..=leaves.len()).map(|n| format!("${n}")).collect();
    let list = list.join(", ");
    let binds: Vec<Bind> = leaves.iter().map(|leaf| Bind::from(*leaf)).collect();
    for table in INDEX_TABLES {
        exec.execute(
            &format!("DELETE FROM {table} WHERE leaf_id IN ({list})"),
            binds.clone(),
        )
        .await?;
    }
    exec.execute(
        &format!("DELETE FROM oxleaf_relations WHERE source_leaf_id IN ({list})"),
        binds,
    )
    .await?;
    Ok(())
}

/// Inserts the typed index rows and the relation rows of one copy (`draft` or `live`) whose
/// rows were deleted before: one statement per table that gets rows.
pub(crate) async fn insert_copy_rows(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    variant: &str,
    derived: &Derived,
) -> Result<(), StorageError> {
    insert_rows(exec, leaf, site, variant, &derived.extracted).await
}

/// The search document of one row of `oxleaf_localizations`, as a rebuild recomputes it.
pub(crate) struct LeafDoc {
    pub(crate) leaf: LeafId,
    pub(crate) site: String,
    pub(crate) columns: SearchColumns,
    pub(crate) updated_at: DateTime<Utc>,
}

/// Search documents per statement of a rebuild, well below every bind limit.
const DOCUMENT_CHUNK: usize = 1_000;

/// Inserts or replaces the search documents of localization rows (a document keeps its id when
/// it exists): one statement per table for every 1,000 documents.
pub(crate) async fn put_leaf_documents(
    exec: &mut Exec<'_>,
    docs: Vec<LeafDoc>,
) -> Result<(), StorageError> {
    let docs: Vec<SearchDoc> = docs
        .into_iter()
        .map(|doc| SearchDoc {
            key: leaf_doc_key(doc.leaf, &doc.site),
            kind: "leaf",
            leaf: Some(doc.leaf),
            site: Some(doc.site),
            asset: None,
            columns: doc.columns,
            updated_at: doc.updated_at,
        })
        .collect();
    for chunk in docs.chunks(DOCUMENT_CHUNK) {
        put_documents(exec, chunk).await?;
    }
    Ok(())
}

// --- Asset search documents (11.7) ---------------------------------------------------------------

/// Inserts or replaces the search document of an asset: the filename in the title column, the
/// title and alt texts in the text column, the folder path in the extra column (11.3).
pub(crate) async fn put_asset_doc(
    exec: &mut Exec<'_>,
    doc: AssetSearchDoc,
) -> Result<(), StorageError> {
    let texts: Vec<String> = doc
        .texts
        .iter()
        .filter(|text| !text.is_empty())
        .flat_map(|text| crate::search::tokens(text))
        .collect();
    let columns = SearchColumns {
        title: token_string(&doc.filename),
        text: cut_tokens(&texts, super::limits::MAX_SEARCH_TEXT_BYTES),
        extra: token_string(&doc.folder),
        title_key: super::rows::sort_key(&doc.filename),
    };
    let doc = SearchDoc {
        key: asset_doc_key(doc.asset),
        kind: "asset",
        leaf: None,
        site: None,
        asset: Some(doc.asset),
        columns,
        updated_at: doc.updated_at,
    };
    put_documents(exec, &[doc]).await
}

/// Removes the search document of an asset; nothing happens when it has none.
pub(crate) async fn remove_asset_doc(
    exec: &mut Exec<'_>,
    asset: AssetId,
) -> Result<(), StorageError> {
    let backend = exec.backend();
    let key = asset_doc_key(asset);
    exec.execute(
        &format!(
            "DELETE FROM oxleaf_search WHERE {} IN \
             (SELECT id FROM oxleaf_search_docs WHERE doc_key = $1)",
            search_key(backend)
        ),
        vec![key.as_str().into()],
    )
    .await?;
    exec.execute(
        "DELETE FROM oxleaf_search_docs WHERE doc_key = $1",
        vec![key.into()],
    )
    .await?;
    Ok(())
}

// --- Rows ----------------------------------------------------------------------------------------

/// Deletes the typed index rows and the relation rows of one copy (`draft` or `live`).
async fn delete_rows(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    variant: &str,
) -> Result<(), StorageError> {
    let binds = || -> Vec<Bind> { vec![leaf.into(), site.into(), variant.into()] };
    for table in INDEX_TABLES {
        exec.execute(
            &format!("DELETE FROM {table} WHERE leaf_id = $1 AND site = $2 AND variant = $3"),
            binds(),
        )
        .await?;
    }
    exec.execute(
        "DELETE FROM oxleaf_relations WHERE source_leaf_id = $1 AND site = $2 AND variant = $3",
        binds(),
    )
    .await?;
    Ok(())
}

/// Inserts the typed index rows and the relation rows of one copy: one statement per table that
/// gets rows.
async fn insert_rows(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    variant: &str,
    extracted: &Extracted,
) -> Result<(), StorageError> {
    let backend = exec.backend();
    let common = || -> Vec<Bind> {
        vec![
            leaf.into(),
            site.into(),
            variant.into(),
            extracted.content_type.as_str().into(),
        ]
    };
    let columns = "leaf_id, site, variant, content_type, field, ord";

    if !extracted.text.is_empty() {
        let mut binds = common();
        let mut tuples = Vec::with_capacity(extracted.text.len());
        for row in &extracted.text {
            let n = binds.len();
            tuples.push(format!(
                "($1, $2, $3, $4, ${}, ${}, ${}, ${})",
                n + 1,
                n + 2,
                n + 3,
                n + 4
            ));
            binds.push(row.field.as_str().into());
            binds.push(row.ord.into());
            binds.push(row.value.as_str().into());
            binds.push(row.sort_key.as_str().into());
        }
        exec.execute(
            &format!(
                "INSERT INTO oxleaf_index_text ({columns}, value, sort_key) VALUES {}",
                tuples.join(", ")
            ),
            binds,
        )
        .await?;
    }
    if !extracted.number.is_empty() {
        let mut binds = common();
        let mut tuples = Vec::with_capacity(extracted.number.len());
        for row in &extracted.number {
            let n = binds.len();
            tuples.push(format!(
                "($1, $2, $3, $4, ${}, ${}, ${})",
                n + 1,
                n + 2,
                n + 3
            ));
            binds.push(row.field.as_str().into());
            binds.push(row.ord.into());
            binds.push(row.value.into());
        }
        exec.execute(
            &format!(
                "INSERT INTO oxleaf_index_number ({columns}, value) VALUES {}",
                tuples.join(", ")
            ),
            binds,
        )
        .await?;
    }
    if !extracted.datetime.is_empty() {
        let mut binds = common();
        let mut tuples = Vec::with_capacity(extracted.datetime.len());
        for row in &extracted.datetime {
            let n = binds.len();
            tuples.push(format!(
                "($1, $2, $3, $4, ${}, ${}, {})",
                n + 1,
                n + 2,
                backend.time_param(n + 3)
            ));
            binds.push(row.field.as_str().into());
            binds.push(row.ord.into());
            binds.push(row.value.into());
        }
        exec.execute(
            &format!(
                "INSERT INTO oxleaf_index_datetime ({columns}, value) VALUES {}",
                tuples.join(", ")
            ),
            binds,
        )
        .await?;
    }
    if !extracted.boolean.is_empty() {
        let mut binds = common();
        let mut tuples = Vec::with_capacity(extracted.boolean.len());
        for row in &extracted.boolean {
            let n = binds.len();
            tuples.push(format!(
                "($1, $2, $3, $4, ${}, ${}, ${})",
                n + 1,
                n + 2,
                n + 3
            ));
            binds.push(row.field.as_str().into());
            binds.push(row.ord.into());
            binds.push(row.value.into());
        }
        exec.execute(
            &format!(
                "INSERT INTO oxleaf_index_bool ({columns}, value) VALUES {}",
                tuples.join(", ")
            ),
            binds,
        )
        .await?;
    }

    // The relation index (9.1): one row per listed reference, `ord` its position in the list.
    let references: Vec<(usize, &super::plan::ReferenceRow)> =
        extracted.references.iter().enumerate().collect();
    for chunk in references.chunks(RELATION_CHUNK) {
        let mut binds: Vec<Bind> = vec![leaf.into(), site.into(), variant.into()];
        let mut tuples = Vec::with_capacity(chunk.len());
        for (ord, row) in chunk {
            let n = binds.len();
            tuples.push(format!(
                "($1, $2, $3, ${}, ${}, ${}, ${}, ${})",
                n + 1,
                n + 2,
                n + 3,
                n + 4,
                n + 5
            ));
            let (kind, id) = target_parts(row.target);
            binds.push(Bind::Int(Some(i64::try_from(*ord).unwrap_or(i64::MAX))));
            binds.push(row.field_key.as_deref().into());
            binds.push(row.field_path.as_str().into());
            binds.push(kind.into());
            binds.push(id.into());
        }
        exec.execute(
            &format!(
                "INSERT INTO oxleaf_relations (source_leaf_id, site, variant, ord, field_key, \
                 field_path, target_kind, target_id) VALUES {}",
                tuples.join(", ")
            ),
            binds,
        )
        .await?;
    }
    Ok(())
}

// --- Search documents ----------------------------------------------------------------------------

/// One search document as storage writes it.
struct SearchDoc {
    key: String,
    kind: &'static str,
    leaf: Option<LeafId>,
    site: Option<String>,
    asset: Option<AssetId>,
    columns: SearchColumns,
    updated_at: DateTime<Utc>,
}

/// `leaf:{leaf id}:{site}` (3.8).
pub(crate) fn leaf_doc_key(leaf: LeafId, site: &str) -> String {
    format!("leaf:{leaf}:{site}")
}

/// `asset:{asset id}` (3.8).
pub(crate) fn asset_doc_key(asset: AssetId) -> String {
    format!("asset:{asset}")
}

/// The column of `oxleaf_search` that holds the document's id: `doc_id` on Postgres, the FTS5
/// `rowid` on SQLite (3.8).
const fn search_key(backend: Backend) -> &'static str {
    match backend {
        Backend::Postgres => "doc_id",
        Backend::Sqlite => "rowid",
    }
}

/// A `tsvector` from the token string bound as `$n` (3.8): never built by the text search
/// parser.
fn tsvector(n: usize) -> String {
    format!("array_to_tsvector(string_to_array(${n}, ' '))")
}

/// Binds every key and returns their placeholders, comma separated.
fn key_list(binds: &mut Vec<Bind>, keys: impl Iterator<Item = String>) -> String {
    let mut list = Vec::new();
    for key in keys {
        binds.push(key.into());
        list.push(format!("${}", binds.len()));
    }
    list.join(", ")
}

/// Inserts or replaces search documents: one statement for `oxleaf_search_docs` and one for
/// `oxleaf_search`, however many documents.
async fn put_documents(exec: &mut Exec<'_>, docs: &[SearchDoc]) -> Result<(), StorageError> {
    if docs.is_empty() {
        return Ok(());
    }
    let backend = exec.backend();
    let mut binds: Vec<Bind> = Vec::with_capacity(docs.len() * 7);
    let mut tuples = Vec::with_capacity(docs.len());
    for doc in docs {
        let n = binds.len();
        tuples.push(format!(
            "(${}, ${}, ${}, ${}, ${}, ${}, {})",
            n + 1,
            n + 2,
            n + 3,
            n + 4,
            n + 5,
            n + 6,
            backend.time_param(n + 7)
        ));
        binds.push(doc.key.as_str().into());
        binds.push(doc.kind.into());
        binds.push(doc.leaf.into());
        binds.push(doc.site.as_deref().into());
        binds.push(Bind::Uuid(doc.asset.map(|asset| asset.as_uuid())));
        binds.push(doc.columns.title_key.as_str().into());
        binds.push(doc.updated_at.into());
    }
    let rows = exec
        .fetch_all(
            &format!(
                "INSERT INTO oxleaf_search_docs (doc_key, kind, leaf_id, site, asset_id, \
                 title_key, updated_at) VALUES {} \
                 ON CONFLICT (doc_key) DO UPDATE SET title_key = excluded.title_key, \
                 updated_at = excluded.updated_at RETURNING id, doc_key",
                tuples.join(", ")
            ),
            binds,
        )
        .await?;

    let mut binds: Vec<Bind> = Vec::with_capacity(docs.len() * 5);
    let mut tuples = Vec::with_capacity(docs.len());
    for row in &rows {
        let key = row.text("doc_key")?;
        let doc = docs
            .iter()
            .find(|doc| doc.key == key)
            .ok_or_else(|| StorageError::Database {
                message: format!("a search document came back with an unknown key {key:?}"),
            })?;
        let n = binds.len();
        binds.push(Bind::Int(Some(row.int("id")?)));
        binds.push(doc.columns.title.as_str().into());
        binds.push(doc.columns.text.as_str().into());
        binds.push(doc.columns.extra.as_str().into());
        match backend {
            Backend::Postgres => {
                binds.push(doc.columns.all().into());
                tuples.push(format!(
                    "(${}, {}, {}, {}, {})",
                    n + 1,
                    tsvector(n + 2),
                    tsvector(n + 3),
                    tsvector(n + 4),
                    tsvector(n + 5)
                ));
            }
            Backend::Sqlite => {
                tuples.push(format!("(${}, ${}, ${}, ${})", n + 1, n + 2, n + 3, n + 4));
            }
        }
    }
    let sql = match backend {
        Backend::Postgres => format!(
            "INSERT INTO oxleaf_search (doc_id, title_tsv, text_tsv, extra_tsv, all_tsv) \
             VALUES {} ON CONFLICT (doc_id) DO UPDATE SET title_tsv = excluded.title_tsv, \
             text_tsv = excluded.text_tsv, extra_tsv = excluded.extra_tsv, \
             all_tsv = excluded.all_tsv",
            tuples.join(", ")
        ),
        Backend::Sqlite => format!(
            "INSERT OR REPLACE INTO oxleaf_search (rowid, c_title, c_text, c_extra) VALUES {}",
            tuples.join(", ")
        ),
    };
    exec.execute(&sql, binds).await?;
    Ok(())
}

/// Sets `updated_at` of the search documents that follow the working draft of (`leaf`, `site`)
/// written at `at`: the localization's own (`own`) and those of the placeholders whose fallback
/// site it is (`placeholders`). One statement.
async fn touch_documents(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    at: DateTime<Utc>,
    own: bool,
    placeholders: bool,
) -> Result<(), StorageError> {
    let backend = exec.backend();
    let mut binds: Vec<Bind> = vec![at.into()];
    let mut conditions = Vec::new();
    if own {
        binds.push(leaf_doc_key(leaf, site).into());
        conditions.push(format!("doc_key = ${}", binds.len()));
    }
    if placeholders {
        let n = binds.len();
        binds.push(format!("leaf:{leaf}:").into());
        binds.push(format!("leaf:{leaf}:~").into());
        binds.push(leaf.into());
        binds.push(site.into());
        conditions.push(format!(
            "(doc_key >= ${} AND doc_key < ${} AND site IN (SELECT site FROM \
             oxleaf_localizations WHERE leaf_id = ${} AND state = 'absent' AND title_site = ${}))",
            n + 1,
            n + 2,
            n + 3,
            n + 4
        ));
    }
    if conditions.is_empty() {
        return Ok(());
    }
    exec.execute(
        &format!(
            "UPDATE oxleaf_search_docs SET updated_at = {} WHERE {}",
            backend.time_param(1),
            conditions.join(" OR ")
        ),
        binds,
    )
    .await?;
    Ok(())
}
