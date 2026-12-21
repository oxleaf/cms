//! Admin search: `StorageRead::search_leaves` and `search_assets` on both databases.
//!
//! The query is tokenized with storage's own `tokens` (at most 200 scalar values, the first 16
//! tokens used); every token is a prefix term that must match in a column of the search profile. On
//! Postgres the terms are a `tsquery` cast from text, on SQLite an FTS5 `MATCH` expression with a
//! column filter. Results are ranked by a discrete match tier, which the statement computes the
//! same way on both databases, never by an engine score. A query without tokens matches nothing and
//! executes no statement.

use laravel::db::{FromRow, Row};

use super::StorageError;
use super::exec::Exec;
use super::find::{
    Profile, Statement, Terms, check_tree_sets, in_list, invalid, limit_clause, match_condition,
    scope_condition, search_join, tier_expression, tier_of,
};
use super::limits::PER_PAGE;
use super::reader::Reader;
use super::rows::{SUMMARY_COLUMNS, SUMMARY_COPIES, summary};
use crate::editorial::Status;
use crate::id::AssetId;
use crate::search::{AssetHit, AssetProfile, AssetSearch, LeafHit, LeafSearch, SearchPage};

/// The most hits `search_assets` returns.
const MAX_ASSET_HITS: u32 = 10_000;

/// `StorageRead::search_leaves`: working-draft summaries of leaves outside the trash whose search
/// document on one of `sites` matches, restricted by the scope and the content types in the same
/// statement; placeholders only with `include_absent`. `total` counts every match before `limit`
/// and `offset`. Two statements: the total, then the page (none when the page is empty).
pub(crate) async fn search_leaves(
    exec: &mut Exec<'_>,
    spec: &LeafSearch,
) -> Result<SearchPage<LeafHit>, StorageError> {
    search(exec, spec, None).await
}

/// [`search_leaves`] on committed state through `reader`, also restricted to the stored statuses
/// `statuses` inside the same statements, so `total` stays exact: what the read `leaf_search`
/// runs for its `status` input. A placeholder's status is `disabled`.
pub(crate) async fn search_leaves_by_status(
    reader: &Reader,
    spec: &LeafSearch,
    statuses: &[Status],
) -> Result<SearchPage<LeafHit>, StorageError> {
    search(&mut reader.exec(), spec, Some(statuses)).await
}

/// The leaf search of [`search_leaves`], restricted to `statuses` when given.
async fn search(
    exec: &mut Exec<'_>,
    spec: &LeafSearch,
    statuses: Option<&[Status]>,
) -> Result<SearchPage<LeafHit>, StorageError> {
    let shared = exec.shared();
    let backend = exec.backend();
    let terms = Terms::parse(&spec.q)?;
    if !PER_PAGE.contains(&spec.limit) {
        return Err(invalid(format!(
            "the limit of a search is {} to {}",
            PER_PAGE.start(),
            PER_PAGE.end()
        )));
    }
    for site in &spec.sites {
        if shared.sites.site(site).is_none() {
            return Err(StorageError::UnknownSite { site: site.clone() });
        }
    }
    for content_type in spec.content_types.iter().flatten() {
        if shared.schema.content_type(content_type).is_none() {
            return Err(StorageError::UnknownContentType {
                content_type: content_type.clone(),
            });
        }
    }
    check_tree_sets(None, &spec.scope)?;
    let empty = SearchPage {
        items: Vec::new(),
        total: 0,
    };
    if terms.tokens.is_empty() || spec.sites.is_empty() {
        return Ok(empty);
    }

    // The total: the same joins and conditions, without the stored copies and the order.
    let mut st = Statement::new(backend);
    let conditions = leaf_conditions(&mut st, spec, &terms, statuses);
    let sql = format!(
        "SELECT count(*) AS n FROM oxleaf_search_docs sd {} \
         JOIN oxleaf_localizations c ON c.leaf_id = sd.leaf_id AND c.site = sd.site \
         JOIN oxleaf_leaves l ON l.id = c.leaf_id WHERE {conditions}",
        search_join(backend)
    );
    let total = exec
        .fetch_optional::<i64>(&sql, st.binds)
        .await?
        .unwrap_or(0);
    let total = u64::try_from(total).unwrap_or(0);
    if total <= u64::from(spec.offset) {
        return Ok(SearchPage {
            items: Vec::new(),
            total,
        });
    }

    // The page, in rank order: the tier, the newest document first, the position of the hit's site
    // in `sites`, then `seq`.
    let mut st = Statement::new(backend);
    let tier = tier_expression(&mut st, &terms);
    let conditions = leaf_conditions(&mut st, spec, &terms, statuses);
    let site_order = spec
        .sites
        .iter()
        .enumerate()
        .map(|(position, site)| format!(" WHEN {} THEN {position}", st.bind(site.clone())))
        .collect::<String>();
    let sql = format!(
        "SELECT {SUMMARY_COLUMNS}, {tier} AS tier FROM oxleaf_search_docs sd {} \
         JOIN oxleaf_localizations c ON c.leaf_id = sd.leaf_id AND c.site = sd.site \
         JOIN oxleaf_leaves l ON l.id = c.leaf_id{SUMMARY_COPIES} WHERE {conditions} \
         ORDER BY tier, sd.updated_at DESC, CASE c.site{site_order} END, l.seq{}",
        search_join(backend),
        limit_clause(backend, Some(spec.limit), spec.offset),
    );
    let items = exec
        .fetch_all::<LeafHitRow>(&sql, st.binds)
        .await?
        .into_iter()
        .map(|row| row.0)
        .collect();
    Ok(SearchPage { items, total })
}

/// A row of the page of a leaf search: a summary and its tier.
struct LeafHitRow(LeafHit);

impl FromRow for LeafHitRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(LeafHitRow(LeafHit {
            leaf: summary(row)?,
            tier: tier_of(row)?,
        }))
    }
}

/// A row of an asset search: the asset and its tier.
struct AssetHitRow(AssetHit);

impl FromRow for AssetHitRow {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(AssetHitRow(AssetHit {
            asset: row.try_get::<AssetId>("asset_id")?,
            tier: tier_of(row)?,
        }))
    }
}

/// The conditions of a leaf search over the search document `sd`, the localization `c` and the
/// leaf `l`; with `statuses`, the stored status is one of them.
fn leaf_conditions(
    st: &mut Statement,
    spec: &LeafSearch,
    terms: &Terms,
    statuses: Option<&[Status]>,
) -> String {
    let mut all = vec![
        "sd.kind = 'leaf'".to_owned(),
        in_list(st, "sd.site", spec.sites.iter().cloned()),
        match_condition(st, terms, Profile::Leaves),
        "NOT c.trashed".to_owned(),
    ];
    if !spec.include_absent {
        all.push("c.state <> 'absent'".to_owned());
    }
    if let Some(types) = &spec.content_types {
        all.push(in_list(st, "c.content_type", types.iter().cloned()));
    }
    if let Some(statuses) = statuses {
        all.push(in_list(
            st,
            "c.status",
            statuses.iter().map(|status| status.as_str()),
        ));
    }
    let sites: Vec<&str> = spec.sites.iter().map(String::as_str).collect();
    if let Some(scope) = scope_condition(st, &spec.scope, &sites, "l") {
        all.push(scope);
    }
    all.join(" AND ")
}

/// `StorageRead::search_assets`: the matching assets in rank order: the tier, the newest document
/// first, the title key, then the insertion order of the search document. One statement.
pub(crate) async fn search_assets(
    exec: &mut Exec<'_>,
    spec: &AssetSearch,
) -> Result<Vec<AssetHit>, StorageError> {
    let backend = exec.backend();
    let terms = Terms::parse(&spec.q)?;
    if terms.tokens.is_empty() {
        return Ok(Vec::new());
    }
    let limit = spec
        .limit
        .map_or(MAX_ASSET_HITS, |limit| limit.min(MAX_ASSET_HITS));
    let profile = match spec.profile {
        AssetProfile::Palette => Profile::Palette,
        AssetProfile::Library => Profile::Library,
    };
    let mut st = Statement::new(backend);
    let tier = tier_expression(&mut st, &terms);
    let matches = match_condition(&mut st, &terms, profile);
    let sql = format!(
        "SELECT sd.asset_id, {tier} AS tier FROM oxleaf_search_docs sd {} \
         WHERE sd.kind = 'asset' AND {matches} \
         ORDER BY tier, sd.updated_at DESC, sd.title_key, sd.id{}",
        search_join(backend),
        limit_clause(backend, Some(limit), 0),
    );
    Ok(exec
        .fetch_all::<AssetHitRow>(&sql, st.binds)
        .await?
        .into_iter()
        .map(|row| row.0)
        .collect())
}
