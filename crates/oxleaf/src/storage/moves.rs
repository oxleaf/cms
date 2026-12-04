//! Slugs and paths (docs/spec/storage.md 6.3), the enabled switch (6.4), moving and reordering
//! (6.6).
//!
//! Every primitive here is a structural write: it takes the tree's row lock before it reads what
//! it checks, runs the integrity checks in the order of the spec before it writes anything (a
//! failing check leaves the `Tx` usable, 5.5 rule 9), and increments `tree_version` last. None of
//! them touches a document, a version, a hash, a revision, a typed index row, a relation row or a
//! search document (8.4, 9.2, 11.7).

use std::collections::HashMap;

use chrono::{DateTime, Utc};

use super::document::reject_nul;
use super::exec::{Bind, Exec, Shared};
use super::limits::MAX_DEPTH;
use super::rows::{self, StampColumns, read_rows};
use super::tree::{
    LeafRow, bump_tree, check_path, check_slug, count_siblings, leaf_row, lock_tree_of_leaf,
    parent_leaf, path_of, refresh_reachable, shift_siblings, touch_leaf,
};
use super::{LocalizationState, ParentRef, PathChange, Stamp, StorageError};
use crate::id::LeafId;

// --- The rows of a subtree -----------------------------------------------------------------------

/// One localization row of a leaf of a subtree, with the leaf's place.
#[derive(Clone, Debug)]
struct Node {
    leaf: LeafId,
    parent: Option<LeafId>,
    depth: u32,
    site: String,
    localized: bool,
    slug: Option<String>,
    path: Option<String>,
    trashed: bool,
    had_live: bool,
}

/// The localization rows (placeholders too) of the subtree whose top leaf has `lineage`, the
/// trash included, on one site or on all; ordered by depth, position and `seq`, so a parent comes
/// before its children.
async fn subtree(
    exec: &mut Exec<'_>,
    lineage: &str,
    site: Option<&str>,
) -> Result<Vec<Node>, StorageError> {
    let mut binds: Vec<Bind> = vec![lineage.into(), format!("{lineage}~").into()];
    let on_site = match site {
        Some(site) => {
            binds.push(site.into());
            " AND c.site = $3"
        }
        None => "",
    };
    let rows = exec
        .fetch_all(
            &format!(
                "SELECT l.id, l.parent_id, l.depth, c.site, c.state, c.slug, c.path, c.trashed, \
                 c.live_hash FROM oxleaf_leaves l JOIN oxleaf_localizations c ON c.leaf_id = l.id \
                 WHERE l.lineage >= $1 AND l.lineage < $2{on_site} \
                 ORDER BY l.depth, l.position, l.seq, c.site"
            ),
            binds,
        )
        .await?;
    rows.iter()
        .map(|row| {
            Ok(Node {
                leaf: rows::leaf_id(row, "id")?,
                parent: rows::opt_leaf_id(row, "parent_id")?,
                depth: rows::number(row, "depth")?,
                site: row.text("site")?,
                localized: row.text("state")? != LocalizationState::Absent.as_str(),
                slug: row.opt_text("slug")?,
                path: row.opt_text("path")?,
                trashed: row.bool("trashed")?,
                had_live: row.opt_text("live_hash")?.is_some(),
            })
        })
        .collect()
}

/// The paths of a subtree after its top leaf `top` got the paths `top_paths` (by site), by the
/// path rule of 6.3 applied top down: (leaf, site) → path, for every row that has a path.
fn new_paths(
    nodes: &[Node],
    top: LeafId,
    top_paths: &HashMap<String, String>,
) -> HashMap<(LeafId, String), String> {
    let mut paths: HashMap<(LeafId, String), String> = HashMap::with_capacity(nodes.len());
    for node in nodes {
        let (Some(slug), Some(_)) = (&node.slug, &node.path) else {
            continue;
        };
        let path = if node.leaf == top {
            top_paths.get(&node.site).cloned()
        } else {
            node.parent
                .and_then(|parent| paths.get(&(parent, node.site.clone())))
                .map(|parent_path| path_of(ParentRef::Leaf(node.leaf), parent_path, slug))
        };
        if let Some(path) = path {
            paths.insert((node.leaf, node.site.clone()), path);
        }
    }
    paths
}

/// The rows of `site` whose path changes, as (node, new path), in subtree order.
fn changed<'n>(
    nodes: &'n [Node],
    paths: &HashMap<(LeafId, String), String>,
    site: &str,
) -> Vec<(&'n Node, String)> {
    nodes
        .iter()
        .filter(|node| node.site == site)
        .filter_map(|node| {
            let new = paths.get(&(node.leaf, node.site.clone()))?;
            (node.path.as_deref() != Some(new.as_str())).then(|| (node, new.clone()))
        })
        .collect()
}

/// The first leaf (by path) outside the trash and outside the subtree with `lineage` that holds
/// one of `paths` on `site`, as (path, leaf).
async fn first_taken(
    exec: &mut Exec<'_>,
    site: &str,
    lineage: &str,
    paths: &[&str],
) -> Result<Option<(String, LeafId)>, StorageError> {
    let mut first: Option<(String, LeafId)> = None;
    for chunk in paths.chunks(500) {
        let mut binds: Vec<Bind> = vec![site.into(), lineage.into(), format!("{lineage}~").into()];
        let list: Vec<String> = (0..chunk.len()).map(|i| format!("${}", i + 4)).collect();
        binds.extend(chunk.iter().map(|path| Bind::from(*path)));
        let rows = exec
            .fetch_all(
                &format!(
                    "SELECT leaf_id, path FROM oxleaf_localizations \
                     WHERE site = $1 AND NOT trashed AND path IN ({}) AND leaf_id NOT IN \
                     (SELECT id FROM oxleaf_leaves WHERE lineage >= $2 AND lineage < $3)",
                    list.join(", ")
                ),
                binds,
            )
            .await?;
        for row in &rows {
            let path = row.text("path")?;
            if first.as_ref().is_none_or(|(taken, _)| path < *taken) {
                first = Some((path, rows::leaf_id(row, "leaf_id")?));
            }
        }
    }
    Ok(first)
}

/// Writes new paths of rows on one site.
async fn write_paths(
    exec: &mut Exec<'_>,
    site: &str,
    changes: &[(&Node, String)],
) -> Result<(), StorageError> {
    for chunk in changes.chunks(400) {
        let mut binds: Vec<Bind> = vec![site.into()];
        let mut cases = Vec::with_capacity(chunk.len());
        let mut ids = Vec::with_capacity(chunk.len());
        for (node, path) in chunk {
            binds.push(node.leaf.into());
            let id = binds.len();
            binds.push(path.as_str().into());
            cases.push(format!("WHEN ${id} THEN ${}", id + 1));
            ids.push(format!("${id}"));
        }
        exec.execute(
            &format!(
                "UPDATE oxleaf_localizations SET path = CASE leaf_id {} END \
                 WHERE site = $1 AND leaf_id IN ({})",
                cases.join(" "),
                ids.join(", ")
            ),
            binds,
        )
        .await?;
    }
    Ok(())
}

/// The `PathChange` values of rows outside the trash whose path changed.
fn path_changes(changes: &[(&Node, String)]) -> Vec<PathChange> {
    changes
        .iter()
        .filter(|(node, _)| !node.trashed)
        .filter_map(|(node, new)| {
            Some(PathChange {
                leaf: node.leaf,
                site: node.site.clone(),
                old_path: node.path.clone()?,
                new_path: new.clone(),
                had_live: node.had_live,
            })
        })
        .collect()
}

/// The site handles of a group, in the group's site order.
fn group_sites<'a>(shared: &'a Shared, group: &str) -> Vec<&'a str> {
    shared
        .sites
        .group(group)
        .map(|group| group.sites().iter().map(|site| site.handle()).collect())
        .unwrap_or_default()
}

fn corrupt(what: &str) -> StorageError {
    StorageError::Database {
        message: format!("a stored tree holds {what}"),
    }
}

/// The localization row of a leaf on one site: (`state` is not `absent`, `path`, `reachable`).
async fn localization_of(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
) -> Result<Option<(bool, Option<String>, bool)>, StorageError> {
    let row = exec
        .fetch_optional(
            "SELECT state, path, reachable FROM oxleaf_localizations \
             WHERE leaf_id = $1 AND site = $2",
            vec![leaf.into(), site.into()],
        )
        .await?;
    row.map(|row| {
        Ok((
            row.text("state")? != LocalizationState::Absent.as_str(),
            row.opt_text("path")?,
            row.bool("reachable")?,
        ))
    })
    .transpose()
}

// --- Slugs (6.3) ---------------------------------------------------------------------------------

/// Sets the effective slug of a localization and recomputes the paths of its subtree on that
/// site, rows in the trash included. Returns one `PathChange` per row outside the trash whose
/// path changed, in ascending `old_path` order; an unchanged slug returns an empty list.
pub(crate) async fn set_slug(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    slug: &str,
    stamp: Stamp,
) -> Result<Vec<PathChange>, StorageError> {
    let shared = exec.shared();
    let Some(group) = lock_tree_of_leaf(exec, leaf).await? else {
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: Some(site.to_owned()),
        });
    };
    let rows = read_rows(exec, leaf, None, false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    let (parent, lineage) = (row.parent, row.lineage.clone());
    check_slug(slug, parent == ParentRef::SiteRoot)?;
    reject_nul(slug)?;

    let nodes = subtree(exec, &lineage, Some(site)).await?;
    let top = nodes
        .iter()
        .find(|node| node.leaf == leaf)
        .ok_or_else(|| corrupt("a localization without its leaf"))?;
    if top.slug.as_deref() == Some(slug) {
        bump_tree(exec, &group).await?;
        return Ok(Vec::new());
    }
    let parent_path = match parent {
        ParentRef::Leaf(parent) => localization_of(exec, parent, site)
            .await?
            .and_then(|(_, path, _)| path)
            .ok_or_else(|| corrupt("a localization whose parent has none"))?,
        ParentRef::SiteRoot | ParentRef::DataRoot => String::new(),
    };
    let top_paths = HashMap::from([(site.to_owned(), path_of(parent, &parent_path, slug))]);
    let paths = new_paths(&nodes, leaf, &top_paths);
    let mut changes = changed(&nodes, &paths, site);
    for (_, path) in &changes {
        check_path(site, path)?;
    }
    let wanted: Vec<&str> = changes
        .iter()
        .filter(|(node, _)| !node.trashed)
        .map(|(_, path)| path.as_str())
        .collect();
    if let Some((path, by)) = first_taken(exec, site, &lineage, &wanted).await? {
        return Err(StorageError::PathTaken {
            site: site.to_owned(),
            path,
            by,
        });
    }

    // Every check passed: write.
    exec.execute(
        "UPDATE oxleaf_localizations SET slug = $3 WHERE leaf_id = $1 AND site = $2",
        vec![leaf.into(), site.into(), slug.into()],
    )
    .await?;
    write_paths(exec, site, &changes).await?;
    touch_leaf(exec, leaf, StampColumns::of(&stamp).at).await?;
    bump_tree(exec, &group).await?;
    changes.sort_by(|a, b| a.0.path.cmp(&b.0.path));
    Ok(path_changes(&changes))
}

// --- Enabled and reachable (6.4) -----------------------------------------------------------------

/// Switches the leaf's own state on a site and recomputes `reachable` and `status` of its
/// subtree on that site. The document, its version and its revisions are untouched.
pub(crate) async fn set_enabled(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    site: &str,
    enabled: bool,
    stamp: Stamp,
) -> Result<(), StorageError> {
    let shared = exec.shared();
    let Some(group) = lock_tree_of_leaf(exec, leaf).await? else {
        return Err(StorageError::NotFound {
            leaf: Some(leaf),
            site: Some(site.to_owned()),
        });
    };
    let rows = read_rows(exec, leaf, None, false).await?;
    let row = rows::pick(shared, leaf, site, &rows)?;
    let state = if enabled {
        LocalizationState::Enabled
    } else {
        LocalizationState::Disabled
    };
    if row.state != state {
        let (parent, lineage) = (row.parent, row.lineage.clone());
        let parent_reachable = match parent {
            ParentRef::Leaf(parent) => localization_of(exec, parent, site)
                .await?
                .is_some_and(|(_, _, reachable)| reachable),
            ParentRef::SiteRoot | ParentRef::DataRoot => true,
        };
        exec.execute(
            "UPDATE oxleaf_localizations SET state = $3 WHERE leaf_id = $1 AND site = $2",
            vec![leaf.into(), site.into(), state.as_str().into()],
        )
        .await?;
        touch_leaf(exec, leaf, StampColumns::of(&stamp).at).await?;
        // The row's status follows its `reachable`: with the state written, a row whose
        // `reachable` changes gets its status recomputed, and every other row keeps a status
        // that is still right (a row that is not `enabled` is never reachable).
        refresh_reachable(exec, site, &lineage, parent_reachable).await?;
    }
    bump_tree(exec, &group).await
}

// --- Moving and reordering (6.6) -----------------------------------------------------------------

/// Moves a leaf among its current siblings to `index`, clamped to the last position; positions
/// stay dense and no path changes.
pub(crate) async fn reorder(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    index: u32,
    stamp: Stamp,
) -> Result<(), StorageError> {
    let not_found = || StorageError::NotFound {
        leaf: Some(leaf),
        site: None,
    };
    let Some(group) = lock_tree_of_leaf(exec, leaf).await? else {
        return Err(not_found());
    };
    let row = leaf_row(exec, leaf).await?.ok_or_else(not_found)?;
    if let Some(item) = row.trashed_in {
        return Err(StorageError::Trashed { leaf, item });
    }
    place(exec, leaf, &row, index, StampColumns::of(&stamp).at).await?;
    bump_tree(exec, &group).await
}

/// Puts a leaf at `index` (clamped to the last position) among its current siblings.
async fn place(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    row: &LeafRow,
    index: u32,
    at: DateTime<Utc>,
) -> Result<(), StorageError> {
    let count = count_siblings(exec, &row.site_group, &row.area, row.parent).await?;
    let to = index.min(count.saturating_sub(1));
    let from = row.position;
    if to == from {
        return Ok(());
    }
    let (range, delta) = if to < from {
        ((to, Some(from - 1)), 1)
    } else {
        ((from + 1, Some(to)), -1)
    };
    shift_siblings(
        exec,
        &row.site_group,
        &row.area,
        row.parent,
        range,
        delta,
        at,
    )
    .await?;
    let backend = exec.backend();
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET position = $2, updated_at = {} WHERE id = $1",
            backend.time_param(3)
        ),
        vec![leaf.into(), to.into(), at.into()],
    )
    .await?;
    Ok(())
}

/// Moves a leaf with its subtree under another parent, at `index` (clamped as in 6.2; `None`
/// appends). Returns one `PathChange` per row outside the trash whose path changed, by site in
/// the group's site order, then by ascending `old_path`. A move to the current parent is a
/// reorder.
pub(crate) async fn move_leaf(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    to: ParentRef,
    index: Option<u32>,
    stamp: Stamp,
) -> Result<Vec<PathChange>, StorageError> {
    let shared = exec.shared();
    let not_found = |leaf: LeafId| StorageError::NotFound {
        leaf: Some(leaf),
        site: None,
    };
    let Some(group) = lock_tree_of_leaf(exec, leaf).await? else {
        return Err(not_found(leaf));
    };
    let row = leaf_row(exec, leaf).await?.ok_or_else(|| not_found(leaf))?;
    if let Some(item) = row.trashed_in {
        return Err(StorageError::Trashed { leaf, item });
    }
    let at = StampColumns::of(&stamp).at;

    // Integrity checks, in the order of 6.6.
    let target = match to {
        ParentRef::Leaf(target) => {
            let target_row = leaf_row(exec, target)
                .await?
                .ok_or_else(|| not_found(target))?;
            if let Some(item) = target_row.trashed_in {
                return Err(StorageError::Trashed { leaf: target, item });
            }
            if target_row.site_group != row.site_group {
                return Err(StorageError::CrossGroup {
                    leaf,
                    target_group: target_row.site_group,
                });
            }
            if target_row.area != row.area {
                return Err(StorageError::AreaMismatch { leaf });
            }
            if target_row.lineage.starts_with(&row.lineage) {
                return Err(StorageError::CycleMove { leaf, target });
            }
            Some(target_row)
        }
        ParentRef::DataRoot | ParentRef::SiteRoot => {
            let area = if to == ParentRef::DataRoot {
                "data"
            } else {
                "site"
            };
            if row.area != area {
                return Err(StorageError::AreaMismatch { leaf });
            }
            None
        }
    };
    if to == row.parent_ref() {
        place(exec, leaf, &row, index.unwrap_or(u32::MAX), at).await?;
        bump_tree(exec, &group).await?;
        return Ok(Vec::new());
    }

    let nodes = subtree(exec, &row.lineage, None).await?;
    let new_depth = target.as_ref().map_or(1, |target| target.depth + 1);
    let deepest = nodes
        .iter()
        .map(|node| node.depth)
        .max()
        .unwrap_or(row.depth)
        .saturating_sub(row.depth)
        + new_depth;
    if deepest > MAX_DEPTH {
        return Err(StorageError::TooDeep { depth: deepest });
    }
    let sites = group_sites(shared, &group);
    let own: HashMap<&str, &Node> = nodes
        .iter()
        .filter(|node| node.leaf == leaf && node.localized)
        .map(|node| (node.site.as_str(), node))
        .collect();
    // The new parent's localization on each site where the leaf has one.
    let mut parent_rows: HashMap<&str, (Option<String>, bool)> = HashMap::new();
    for site in sites.iter().filter(|site| own.contains_key(*site)) {
        let found = match to {
            ParentRef::Leaf(target) => match localization_of(exec, target, site).await? {
                Some((true, path, reachable)) => (path, reachable),
                _ => {
                    return Err(StorageError::ParentNotLocalized {
                        parent: target,
                        site: (*site).to_owned(),
                    });
                }
            },
            ParentRef::SiteRoot | ParentRef::DataRoot => (None, true),
        };
        parent_rows.insert(site, found);
    }
    let top_paths: HashMap<String, String> = own
        .iter()
        .map(|(site, node)| {
            let parent_path = parent_rows
                .get(site)
                .and_then(|(path, _)| path.clone())
                .unwrap_or_default();
            let slug = node.slug.clone().unwrap_or_default();
            ((*site).to_owned(), path_of(to, &parent_path, &slug))
        })
        .collect();
    let paths = new_paths(&nodes, leaf, &top_paths);
    let changes: Vec<(&str, Vec<(&Node, String)>)> = sites
        .iter()
        .map(|site| (*site, changed(&nodes, &paths, site)))
        .collect();
    for (site, site_changes) in &changes {
        for (_, path) in site_changes {
            check_path(site, path)?;
        }
    }
    for (site, site_changes) in &changes {
        let mut wanted: Vec<&str> = site_changes
            .iter()
            .filter(|(node, _)| !node.trashed)
            .map(|(_, path)| path.as_str())
            .collect();
        if wanted.is_empty() {
            continue;
        }
        wanted.sort_unstable();
        if let Some((path, by)) = first_taken(exec, site, &row.lineage, &wanted).await? {
            return Err(StorageError::PathTaken {
                site: (*site).to_owned(),
                path,
                by,
            });
        }
    }

    // Every check passed: write. 1. Positions: the old siblings after the leaf move down, the
    // new siblings from `index` on move up.
    let new_parent = parent_leaf(to);
    shift_siblings(
        exec,
        &group,
        &row.area,
        row.parent,
        (row.position + 1, None),
        -1,
        at,
    )
    .await?;
    let count = count_siblings(exec, &group, &row.area, new_parent).await?;
    let position = index.map_or(count, |index| index.min(count));
    if position < count {
        shift_siblings(exec, &group, &row.area, new_parent, (position, None), 1, at).await?;
    }
    let backend = exec.backend();
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET parent_id = $2, position = $3, updated_at = {} WHERE id = $1",
            backend.time_param(4)
        ),
        vec![leaf.into(), new_parent.into(), position.into(), at.into()],
    )
    .await?;
    // 2. `lineage` and `depth` of the leaf and its descendants, the trash included.
    let lineage = match &target {
        Some(target) => format!("{}{leaf}/", target.lineage),
        None => format!("{leaf}/"),
    };
    let old_length = i64::try_from(row.lineage.len()).unwrap_or(i64::MAX);
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET lineage = $1 || substr(lineage, CAST($2 AS INTEGER)), \
             depth = depth + $3, updated_at = {} WHERE lineage >= $5 AND lineage < $6",
            backend.time_param(4)
        ),
        vec![
            lineage.as_str().into(),
            (old_length + 1).into(),
            (i64::from(new_depth) - i64::from(row.depth)).into(),
            at.into(),
            row.lineage.as_str().into(),
            format!("{}~", row.lineage).into(),
        ],
    )
    .await?;
    // 3. Paths on every site (the trash included), then `reachable` and `status`.
    for (site, site_changes) in &changes {
        write_paths(exec, site, site_changes).await?;
    }
    for site in sites.iter().filter(|site| own.contains_key(*site)) {
        let parent_reachable = parent_rows
            .get(site)
            .is_some_and(|(_, reachable)| *reachable);
        refresh_reachable(exec, site, &lineage, parent_reachable).await?;
    }
    bump_tree(exec, &group).await?;

    let mut result = Vec::new();
    for (_, mut site_changes) in changes {
        site_changes.sort_by(|a, b| a.0.path.cmp(&b.0.path));
        result.extend(path_changes(&site_changes));
    }
    Ok(result)
}
