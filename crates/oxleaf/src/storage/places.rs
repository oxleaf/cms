//! Where stored leaves sit, for permission evaluation and panel inclusion.
//!
//! Crate-private reads of the tree that the auth module runs through the `Exec` of a `Tx`
//! (`Tx::framework`) or of the committed-state [`Reader`](super::Reader). Unlike the set reads of
//! the contract they also answer for leaves in the trash: a leaf in the trash is evaluated at its
//! kept parent and position, so its ancestors come from the stored lineage, trashed ancestors
//! included.

use laravel::db::{FromRow, Value};

use super::exec::Exec;
use super::{LocalizationState, StorageError};
use crate::id::LeafId;
use crate::schema::LeafPlace;

/// One stored leaf as permission evaluation needs it: its tree, its place and its state per site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoredPlace {
    pub(crate) id: LeafId,
    pub(crate) site_group: String,
    pub(crate) content_type: String,
    /// The parent first, then upwards, without the `/_data` system node; leaves in the trash
    /// included.
    pub(crate) ancestors: Vec<LeafId>,
    /// The leaf descends from `/_data` (its `area` is `data`).
    pub(crate) under_data: bool,
    /// The trash item the leaf was trashed with; `None` in the tree.
    pub(crate) trashed_in: Option<LeafId>,
    /// The leaf's own state on every declared site of its group, in group order (placeholders
    /// are `Absent`).
    pub(crate) sites: Vec<(String, LocalizationState)>,
}

impl StoredPlace {
    /// The place as panel inclusion takes it.
    pub(crate) fn place(&self) -> LeafPlace<'_> {
        LeafPlace {
            id: self.id,
            content_type: &self.content_type,
            ancestors: &self.ancestors,
            under_data: self.under_data,
        }
    }

    /// The sites on which the leaf is enabled, in group order.
    pub(crate) fn enabled_sites(&self) -> impl Iterator<Item = &str> {
        self.sites
            .iter()
            .filter(|(_, state)| *state == LocalizationState::Enabled)
            .map(|(site, _)| site.as_str())
    }

    /// The sites on which the leaf has a document (a localization, enabled or disabled), in
    /// group order.
    pub(crate) fn document_sites(&self) -> impl Iterator<Item = &str> {
        self.sites
            .iter()
            .filter(|(_, state)| *state != LocalizationState::Absent)
            .map(|(site, _)| site.as_str())
    }
}

/// The columns of a place: the leaf `l` and one of its localization rows `c`.
const PLACE_COLUMNS: &str =
    "l.id, l.site_group, l.content_type, l.area, l.lineage, l.trashed_in, c.site, c.state";

/// A row of [`PLACE_COLUMNS`]; `site` and `state` are `NULL` for a leaf without rows.
#[derive(FromRow)]
struct PlaceRow {
    id: LeafId,
    site_group: String,
    content_type: String,
    area: String,
    lineage: String,
    trashed_in: Option<LeafId>,
    site: Option<String>,
    state: Option<String>,
}

/// Where a leaf sits, in the tree or in the trash; `None` for an unknown or purged leaf. One
/// statement.
pub(crate) async fn place(
    exec: &mut Exec<'_>,
    leaf: LeafId,
) -> Result<Option<StoredPlace>, StorageError> {
    let sql = format!(
        "SELECT {PLACE_COLUMNS} FROM oxleaf_leaves l \
         LEFT JOIN oxleaf_localizations c ON c.leaf_id = l.id WHERE l.id = $1"
    );
    let rows = exec.fetch_all(&sql, vec![leaf.into()]).await?;
    Ok(collect(exec, rows)?.into_iter().next())
}

/// The leaf and every leaf below it that shares its trash mark, the leaf first, then by depth: for
/// a leaf in the tree its descendants that are not in the trash (those trashed with another item
/// are skipped); for a trash item its leaves that carry the item's mark. Empty for an unknown leaf.
/// One statement.
pub(crate) async fn subtree(
    exec: &mut Exec<'_>,
    leaf: LeafId,
) -> Result<Vec<StoredPlace>, StorageError> {
    sibling_subtrees(exec, &[leaf]).await
}

/// Disjoint subtrees of sibling leaves, grouped by root with each root first.
/// The trash boundary is the same as for a single subtree.
pub(crate) async fn sibling_subtrees(
    exec: &mut Exec<'_>,
    siblings: &[LeafId],
) -> Result<Vec<StoredPlace>, StorageError> {
    let mut places = Vec::new();
    for batch in siblings.chunks(GROUPS_PER_STATEMENT) {
        let mut st = super::find::Statement::new(exec.backend());
        let roots = super::find::in_list(&mut st, "r.id", batch.iter().copied());
        let sql = format!(
            "SELECT {PLACE_COLUMNS} FROM oxleaf_leaves r \
             JOIN oxleaf_leaves l ON l.site_group = r.site_group \
             AND l.lineage >= r.lineage AND l.lineage < (r.lineage || '~') \
             AND (l.trashed_in = r.trashed_in OR (l.trashed_in IS NULL AND r.trashed_in IS NULL)) \
             LEFT JOIN oxleaf_localizations c ON c.leaf_id = l.id \
             WHERE {roots} ORDER BY r.seq, l.depth, l.seq"
        );
        let rows = exec.fetch_all(&sql, st.binds).await?;
        places.extend(collect(exec, rows)?);
    }
    Ok(places)
}

/// The trash marks of stored leaves, for the target states of the audit log: each of `leaves` that
/// is stored, in the tree or in the trash, with the trash item it was trashed with (`None` in the
/// tree). A purged or unknown leaf is left out. One statement; none for an empty list.
pub(crate) async fn trash_marks(
    exec: &mut Exec<'_>,
    leaves: &[LeafId],
) -> Result<Vec<(LeafId, Option<LeafId>)>, StorageError> {
    if leaves.is_empty() {
        return Ok(Vec::new());
    }
    let list: Vec<String> = (1..=leaves.len()).map(|i| format!("${i}")).collect();
    let sql = format!(
        "SELECT l.id, l.trashed_in FROM oxleaf_leaves l WHERE l.id IN ({})",
        list.join(", ")
    );
    let binds: Vec<Value<'_>> = leaves.iter().map(Into::into).collect();
    exec.fetch_all(&sql, binds).await
}

/// The most leaves one tree lookup names in a statement.
const GROUPS_PER_STATEMENT: usize = 1_000;

/// The site group of each of `leaves` that is in a tree: an unknown, purged or trashed leaf is
/// left out. One statement per 1,000 leaves; none for an empty list.
pub(crate) async fn tree_groups(
    exec: &mut Exec<'_>,
    leaves: &[LeafId],
) -> Result<Vec<(LeafId, String)>, StorageError> {
    let mut groups = Vec::new();
    for chunk in leaves.chunks(GROUPS_PER_STATEMENT) {
        let list: Vec<String> = (1..=chunk.len()).map(|i| format!("${i}")).collect();
        let sql = format!(
            "SELECT l.id, l.site_group FROM oxleaf_leaves l \
             WHERE l.trashed_in IS NULL AND l.id IN ({})",
            list.join(", ")
        );
        let binds: Vec<Value<'_>> = chunk.iter().map(Into::into).collect();
        groups.extend(exec.fetch_all::<(LeafId, String)>(&sql, binds).await?);
    }
    Ok(groups)
}

/// The leaves, not in the trash, whose effective path on `site` is one of `paths`: what
/// `resolve_path(site, path, Variant::Draft)` answers for each path, in one statement and
/// without the documents. A path that resolves to nothing is left out.
pub(crate) async fn leaves_at(
    exec: &mut Exec<'_>,
    site: &str,
    paths: &[String],
) -> Result<Vec<(String, LeafId)>, StorageError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let list: Vec<String> = (0..paths.len()).map(|i| format!("${}", i + 2)).collect();
    let mut binds: Vec<Value<'_>> = vec![site.into()];
    binds.extend(paths.iter().map(|path| path.as_str().into()));
    let sql = format!(
        "SELECT c.path, c.leaf_id FROM oxleaf_localizations c \
         WHERE c.site = $1 AND NOT c.trashed AND c.state <> 'absent' AND c.path IN ({})",
        list.join(", ")
    );
    exec.fetch_all(&sql, binds).await
}

/// The places of the rows, one per leaf in the order of their first row, each with its sites in
/// the group's site order. Rows of a site the registry no longer declares are left out.
fn collect(exec: &Exec<'_>, rows: Vec<PlaceRow>) -> Result<Vec<StoredPlace>, StorageError> {
    let sites = &exec.shared().sites;
    let mut places: Vec<StoredPlace> = Vec::new();
    for row in rows {
        if places.last().is_none_or(|place| place.id != row.id) {
            places.push(StoredPlace {
                id: row.id,
                site_group: row.site_group,
                content_type: row.content_type,
                ancestors: ancestors(&row.lineage)?,
                under_data: row.area == "data",
                trashed_in: row.trashed_in,
                sites: Vec::new(),
            });
        }
        let (Some(site), Some(state)) = (row.site, row.state) else {
            continue;
        };
        let state =
            LocalizationState::from_stored(&state).ok_or_else(|| StorageError::Database {
                message: format!("a stored localization holds the unknown state {state:?}"),
            })?;
        if let Some(place) = places.last_mut() {
            place.sites.push((site, state));
        }
    }
    for place in &mut places {
        let order: Vec<&str> = sites
            .group(&place.site_group)
            .map(|group| group.sites().iter().map(|site| site.handle()).collect())
            .unwrap_or_default();
        place
            .sites
            .retain(|(site, _)| order.contains(&site.as_str()));
        place
            .sites
            .sort_by_key(|(site, _)| order.iter().position(|declared| declared == site));
    }
    Ok(places)
}

/// The ancestors in a stored lineage (`{root}/{parent}/{leaf}/`): the parent first, then
/// upwards, without the leaf itself.
fn ancestors(lineage: &str) -> Result<Vec<LeafId>, StorageError> {
    let ids: Vec<LeafId> = lineage
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| StorageError::Database {
            message: format!("a stored lineage is not a list of leaf ids: {lineage:?}"),
        })?;
    let mut above = ids
        .split_last()
        .map_or_else(Vec::new, |(_, above)| above.to_vec());
    above.reverse();
    Ok(above)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ancestors_of_a_lineage_start_with_the_parent() {
        let [root, parent, leaf] = [LeafId::new(), LeafId::new(), LeafId::new()];

        assert_eq!(
            ancestors(&format!("{root}/{parent}/{leaf}/")).expect("a lineage"),
            [parent, root]
        );
        assert_eq!(ancestors(&format!("{root}/")).expect("a lineage"), []);
        assert!(ancestors("not-an-id/").is_err());
    }
}
