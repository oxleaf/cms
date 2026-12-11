//! The reads of the relation index: where a leaf subtree or an asset is used, and which targets the
//! documents of some leaves point at. Both read `oxleaf_relations` only; no document is parsed.

use std::collections::HashMap;

use laravel::db::{FromRow, Value};

use super::exec::Exec;
use super::rows::{SUMMARY_COLUMNS, SUMMARY_FROM, SummaryRow};
use super::{LeafSummary, StorageError, TargetRow, Usage, UsageList, UsagePath, UsageQuery};
use super::{UsageTarget, Variant};
use crate::id::{AssetId, LeafId};
use crate::schema::RefTarget;

/// The target of a stored relation row, from its `target_kind` and `target_id`.
fn target(kind: &str, id: uuid::Uuid) -> Result<RefTarget, StorageError> {
    let corrupt = || StorageError::Database {
        message: "a relation row holds the nil UUID as its target".to_owned(),
    };
    match kind {
        "leaf" => LeafId::from_uuid(id)
            .map(RefTarget::Leaf)
            .map_err(|_| corrupt()),
        "asset" => AssetId::from_uuid(id)
            .map(RefTarget::Asset)
            .map_err(|_| corrupt()),
        other => Err(StorageError::Database {
            message: format!("a relation row has the target kind {other:?}"),
        }),
    }
}

const fn variant_name(variant: Variant) -> &'static str {
    match variant {
        Variant::Draft => "draft",
        Variant::Live => "live",
    }
}

/// The distinct targets of the documents of `sources` on `site` for one variant, ordered by the
/// position of the source in `sources`, then by lowest `ord`; a source in the trash gives nothing.
/// One statement; none for an empty `sources`.
pub(crate) async fn targets(
    exec: &mut Exec<'_>,
    sources: &[LeafId],
    site: &str,
    variant: Variant,
) -> Result<Vec<TargetRow>, StorageError> {
    if sources.is_empty() {
        return Ok(Vec::new());
    }
    let mut binds: Vec<Value<'_>> = vec![site.into(), variant_name(variant).into()];
    let mut list = Vec::with_capacity(sources.len());
    for source in sources {
        binds.push((*source).into());
        list.push(format!("${}", binds.len()));
    }
    let sql = format!(
        "SELECT r.source_leaf_id, r.target_kind, r.target_id, min(r.ord) AS first_ord \
         FROM oxleaf_relations r \
         JOIN oxleaf_localizations c ON c.leaf_id = r.source_leaf_id AND c.site = r.site \
         WHERE r.site = $1 AND r.variant = $2 AND NOT c.trashed \
         AND r.source_leaf_id IN ({}) \
         GROUP BY r.source_leaf_id, r.target_kind, r.target_id",
        list.join(", ")
    );
    let mut found = exec
        .fetch_all::<(LeafId, String, uuid::Uuid, i64)>(&sql, binds)
        .await?
        .into_iter()
        .map(|(source, kind, id, first_ord)| {
            let position = sources
                .iter()
                .position(|candidate| *candidate == source)
                .unwrap_or(usize::MAX);
            Ok((position, first_ord, source, target(&kind, id)?))
        })
        .collect::<Result<Vec<_>, StorageError>>()?;
    found.sort_by_key(|(position, ord, _, _)| (*position, *ord));
    Ok(found
        .into_iter()
        .map(|(_, _, source, target)| TargetRow { source, target })
        .collect())
}

/// One (source leaf, site) pair that refers to the target, while it is being collected.
struct Pair {
    source: LeafId,
    site: String,
    /// The position of the source's site group in the registry.
    group: usize,
    /// Sources under `/_data` come first.
    data: bool,
    /// The source's title key on the first site of its group; `None` sorts last.
    title_key: Option<String>,
    seq: i64,
    /// The position of the site in its group.
    site_position: usize,
    /// Each distinct (field path, target) with its lowest (ord, variant: 0 draft, 1 live).
    paths: Vec<(UsagePath, (i64, u8))>,
}

/// A relation row of [`usages`] with what the order needs of its source.
#[derive(FromRow)]
struct UsageRow {
    source_leaf_id: LeafId,
    site: String,
    variant: String,
    ord: i64,
    field_path: String,
    schema_path: String,
    target_kind: String,
    target_id: uuid::Uuid,
    site_group: String,
    area: String,
    seq: i64,
    first_title_key: Option<String>,
}

/// Where a target is used: the (source leaf, site) pairs whose working draft or live version refers
/// to it, in usage order (see below), without sources in the trash and, for a subtree, without
/// sources inside it; `total` counts every pair whatever the limit. Two statements: the relation
/// rows, then the summaries of the pairs the limit keeps.
pub(crate) async fn usages(
    exec: &mut Exec<'_>,
    query: &UsageQuery,
) -> Result<UsageList, StorageError> {
    let shared = exec.shared();
    let groups = shared.sites.groups();

    // The first site of each group, for the title key the order uses.
    let mut binds: Vec<Value<'_>> = Vec::new();
    let mut first_site = String::from("CASE s.site_group");
    for group in groups {
        let Some(first) = group.sites().first() else {
            continue;
        };
        binds.push(group.handle().into());
        binds.push(first.handle().into());
        first_site.push_str(&format!(" WHEN ${} THEN ${}", binds.len() - 1, binds.len()));
    }
    first_site.push_str(" ELSE NULL END");
    if binds.is_empty() {
        first_site = "NULL".to_owned();
    }

    let condition = match query.target {
        UsageTarget::Asset(asset) => {
            binds.push(asset.into());
            format!("r.target_kind = 'asset' AND r.target_id = ${}", binds.len())
        }
        UsageTarget::LeafSubtree(leaf) => {
            binds.push(leaf.into());
            let n = binds.len();
            // The targets: the leaf and every leaf whose lineage starts with its own; the
            // sources inside that subtree do not count.
            format!(
                "r.target_kind = 'leaf' AND (r.target_id = ${n} OR r.target_id IN \
                 (SELECT d.id FROM oxleaf_leaves d JOIN oxleaf_leaves t ON t.id = ${n} \
                 WHERE d.lineage >= t.lineage AND d.lineage < t.lineage || '~')) \
                 AND NOT EXISTS (SELECT 1 FROM oxleaf_leaves t WHERE t.id = ${n} \
                 AND s.lineage >= t.lineage AND s.lineage < t.lineage || '~')"
            )
        }
    };
    let sql = format!(
        "SELECT r.source_leaf_id, r.site, r.variant, r.ord, r.field_path, r.schema_path, \
         r.target_kind, r.target_id, s.site_group, s.area, s.seq, f.title_key AS first_title_key \
         FROM oxleaf_relations r \
         JOIN oxleaf_localizations c ON c.leaf_id = r.source_leaf_id AND c.site = r.site \
         JOIN oxleaf_leaves s ON s.id = r.source_leaf_id \
         LEFT JOIN oxleaf_localizations f ON f.leaf_id = r.source_leaf_id AND f.site = {first_site} \
         WHERE NOT c.trashed AND {condition}"
    );
    let found: Vec<UsageRow> = exec.fetch_all(&sql, binds).await?;

    let mut pairs: Vec<Pair> = Vec::new();
    let mut index: HashMap<(LeafId, String), usize> = HashMap::new();
    for row in found {
        let source = row.source_leaf_id;
        let site = row.site;
        let at = match index.get(&(source, site.clone())) {
            Some(at) => *at,
            None => {
                let group_handle = &row.site_group;
                let group = groups
                    .iter()
                    .position(|group| group.handle() == group_handle.as_str())
                    .unwrap_or(usize::MAX);
                let site_position = groups
                    .get(group)
                    .and_then(|group| {
                        group
                            .sites()
                            .iter()
                            .position(|known| known.handle() == site)
                    })
                    .unwrap_or(usize::MAX);
                pairs.push(Pair {
                    source,
                    site: site.clone(),
                    group,
                    data: row.area == "data",
                    title_key: row.first_title_key,
                    seq: row.seq,
                    site_position,
                    paths: Vec::new(),
                });
                index.insert((source, site), pairs.len() - 1);
                pairs.len() - 1
            }
        };
        let field_path = row.field_path;
        let target = target(&row.target_kind, row.target_id)?;
        let live = row.variant == "live";
        let first = (row.ord, u8::from(live));
        let paths = &mut pairs[at].paths;
        match paths
            .iter_mut()
            .find(|(path, _)| path.field_path == field_path && path.target == target)
        {
            Some((path, lowest)) => {
                *lowest = (*lowest).min(first);
                path.in_draft |= !live;
                path.in_live |= live;
            }
            None => paths.push((
                UsagePath {
                    field_path,
                    schema_path: row.schema_path,
                    target,
                    in_draft: !live,
                    in_live: live,
                },
                first,
            )),
        }
    }

    // Usage order: site group in registry order, sources under `/_data` first, the title key on the
    // first site of the group (missing last), `seq`; the pairs of one source in site order.
    pairs.sort_by(|a, b| {
        (a.group, !a.data)
            .cmp(&(b.group, !b.data))
            .then_with(|| match (&a.title_key, &b.title_key) {
                (Some(a), Some(b)) => a.cmp(b),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| (a.seq, a.site_position).cmp(&(b.seq, b.site_position)))
    });
    let total = u64::try_from(pairs.len()).unwrap_or(u64::MAX);
    if let Some(limit) = query.limit {
        pairs.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    }
    if pairs.is_empty() {
        return Ok(UsageList {
            total,
            items: Vec::new(),
        });
    }

    let mut binds: Vec<Value<'_>> = Vec::with_capacity(pairs.len() * 2);
    let mut keys = Vec::with_capacity(pairs.len());
    for pair in &pairs {
        binds.push(pair.source.into());
        binds.push(pair.site.as_str().into());
        keys.push(format!(
            "(c.leaf_id = ${} AND c.site = ${})",
            binds.len() - 1,
            binds.len()
        ));
    }
    let sql = format!(
        "SELECT {SUMMARY_COLUMNS} {SUMMARY_FROM} WHERE {}",
        keys.join(" OR ")
    );
    let mut summaries: HashMap<(LeafId, String), LeafSummary> = exec
        .fetch_all::<SummaryRow>(&sql, binds)
        .await?
        .into_iter()
        .map(|SummaryRow(summary)| ((summary.id, summary.site.clone()), summary))
        .collect();

    let mut items = Vec::with_capacity(pairs.len());
    for mut pair in pairs {
        let source = summaries
            .remove(&(pair.source, pair.site.clone()))
            .ok_or_else(|| StorageError::Database {
                message: "a usage's source has no localization row".to_owned(),
            })?;
        pair.paths.sort_by_key(|(_, lowest)| *lowest);
        let paths = pair.paths.into_iter().map(|(path, _)| path).collect();
        items.push(Usage { source, paths });
    }
    Ok(UsageList { total, items })
}
