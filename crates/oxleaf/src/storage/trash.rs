//! The trash primitives (docs/spec/storage.md 6.7): `trash`, `restore` and `purge`. The trash
//! rules, `oxleaf_trash_items` and the 30 days are editorial-access.md's; storage keeps the tree
//! consistent.
//!
//! A trash item is a leaf whose `trashed_in` is its own id, with every leaf trashed together with
//! it; a descendant that was trashed earlier keeps its own item. Slugs and paths of trashed rows
//! stay current (`set_slug` and `move_leaf` rewrite them too), so `restore` checks the paths as
//! they are stored.

use std::collections::HashMap;

use super::derived;
use super::exec::{Bind, Exec};
use super::rows::{self, StampColumns, read_rows, status_case};
use super::tree::{
    bump_tree, count_siblings, leaf_row, lock_tree_of_leaf, parent_clause, refresh_reachable,
    shift_siblings,
};
use super::{LocalizationState, Stamp, StorageError};
use crate::id::LeafId;

/// Moves a leaf and its subtree to the trash as one trash item; returns the leaf, then the other
/// newly trashed leaves by depth, position and `seq`.
pub(crate) async fn trash(
    exec: &mut Exec<'_>,
    leaf: LeafId,
    stamp: Stamp,
) -> Result<Vec<LeafId>, StorageError> {
    let not_found = StorageError::NotFound {
        leaf: Some(leaf),
        site: None,
    };
    let Some(group) = lock_tree_of_leaf(exec, leaf).await? else {
        return Err(not_found);
    };
    let row = exec
        .fetch_optional(
            "SELECT parent_id, area, position, lineage, trashed_in FROM oxleaf_leaves WHERE id = $1",
            vec![leaf.into()],
        )
        .await?
        .ok_or(not_found)?;
    if let Some(item) = rows::opt_leaf_id(&row, "trashed_in")? {
        return Err(StorageError::Trashed { leaf, item });
    }
    let parent = rows::opt_leaf_id(&row, "parent_id")?;
    let area = row.text("area")?;
    let position = rows::number(&row, "position")?;
    let lineage = row.text("lineage")?;
    let upper = format!("{lineage}~");
    let at = StampColumns::of(&stamp).at;
    let backend = exec.backend();

    // The leaf, then the descendants not yet in the trash by depth, position and `seq`.
    let entered = exec
        .fetch_all(
            "SELECT id FROM oxleaf_leaves WHERE lineage >= $1 AND lineage < $2 \
             AND trashed_in IS NULL ORDER BY depth, position, seq",
            vec![lineage.as_str().into(), upper.as_str().into()],
        )
        .await?
        .iter()
        .map(|row| rows::leaf_id(row, "id"))
        .collect::<Result<Vec<_>, _>>()?;
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET trashed_in = $1, updated_at = {} \
             WHERE lineage >= $2 AND lineage < $3 AND trashed_in IS NULL",
            backend.time_param(4)
        ),
        vec![
            leaf.into(),
            lineage.as_str().into(),
            upper.as_str().into(),
            at.into(),
        ],
    )
    .await?;
    let newly = "leaf_id IN (SELECT id FROM oxleaf_leaves WHERE trashed_in = $1)";
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET trashed = {} WHERE {newly}",
            backend.bool_literal(true)
        ),
        vec![leaf.into()],
    )
    .await?;

    // The siblings after the leaf move down; the leaf keeps its position as a memory.
    let mut binds: Vec<Bind> = vec![group.as_str().into(), area.as_str().into()];
    if let Some(parent) = parent {
        binds.push(parent.into());
    }
    let n = binds.len();
    binds.push(position.into());
    binds.push(at.into());
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET position = position - 1, updated_at = {} \
             WHERE site_group = $1 AND area = $2 AND {} AND trashed_in IS NULL AND position > ${}",
            backend.time_param(n + 2),
            parent_clause(parent, 3),
            n + 1
        ),
        binds,
    )
    .await?;

    // Schedules of the newly trashed leaves are cancelled and do not come back.
    exec.execute(
        &format!("DELETE FROM oxleaf_documents WHERE variant = 'scheduled' AND {newly}"),
        vec![leaf.into()],
    )
    .await?;
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET scheduled_hash = NULL, status = {} \
             WHERE scheduled_hash IS NOT NULL AND {newly}",
            status_case("reachable", "draft_hash", "live_hash", "NULL")
        ),
        vec![leaf.into()],
    )
    .await?;
    bump_tree(exec, &group).await?;
    Ok(entered)
}

/// Brings a trash item back (6.7): checks that its parent is not in the trash and that no leaf
/// outside the trash has one of its paths, then takes every leaf of the item out of the trash,
/// puts the item's root back among its siblings at `min(saved position, number of siblings)` and
/// recomputes `reachable` and `status`. States, slugs, documents, versions and revisions stay as
/// they are. Returns the restored leaves in the order of `trash`.
pub(crate) async fn restore(
    exec: &mut Exec<'_>,
    item: LeafId,
    stamp: Stamp,
) -> Result<Vec<LeafId>, StorageError> {
    let shared = exec.shared();
    let not_found = || StorageError::NotFound {
        leaf: Some(item),
        site: None,
    };
    let Some(group) = lock_tree_of_leaf(exec, item).await? else {
        return Err(not_found());
    };
    let row = leaf_row(exec, item).await?.ok_or_else(not_found)?;
    if row.trashed_in != Some(item) {
        return Err(not_found());
    }

    // 1. Checks.
    let parent_rows = match row.parent {
        Some(parent) => {
            let parent_row = leaf_row(exec, parent)
                .await?
                .ok_or_else(|| corrupt("a parent"))?;
            if parent_row.trashed_in.is_some() {
                return Err(StorageError::ParentTrashed { parent });
            }
            read_rows(exec, parent, None, false).await?
        }
        None => Vec::new(),
    };
    let order = site_order(shared, &group);
    let conflicts = exec
        .fetch_all(
            "SELECT c.site, c.path, o.leaf_id FROM oxleaf_leaves l \
             JOIN oxleaf_localizations c ON c.leaf_id = l.id \
             JOIN oxleaf_localizations o ON o.site = c.site AND o.path = c.path AND NOT o.trashed \
             WHERE l.trashed_in = $1",
            vec![item.into()],
        )
        .await?;
    let mut first: Option<(usize, String, String, LeafId)> = None;
    for conflict in &conflicts {
        let site = conflict.text("site")?;
        let path = conflict.text("path")?;
        let rank = order.get(site.as_str()).copied().unwrap_or(usize::MAX);
        let earlier = first
            .as_ref()
            .is_none_or(|(r, _, p, _)| (rank, path.as_str()) < (*r, p.as_str()));
        if earlier {
            first = Some((rank, site, path, rows::leaf_id(conflict, "leaf_id")?));
        }
    }
    if let Some((_, site, path, by)) = first {
        return Err(StorageError::PathTaken { site, path, by });
    }
    if row.parent.is_none()
        && row.area == "site"
        && let Some(root) = exec
            .fetch_optional(
                "SELECT id FROM oxleaf_leaves WHERE site_group = $1 AND parent_id IS NULL \
                 AND area = 'site' AND trashed_in IS NULL",
                vec![group.as_str().into()],
            )
            .await?
    {
        // A second root leaf; its path `/` is taken on the group's first site.
        let first_site = shared
            .sites
            .group(&group)
            .and_then(|group| group.sites().first().map(|site| site.handle().to_owned()))
            .unwrap_or_default();
        return Err(StorageError::PathTaken {
            site: first_site,
            path: "/".to_owned(),
            by: rows::leaf_id(&root, "id")?,
        });
    }

    // 2. Every check passed: write.
    let restored = exec
        .fetch_all(
            "SELECT id FROM oxleaf_leaves WHERE trashed_in = $1 ORDER BY depth, position, seq",
            vec![item.into()],
        )
        .await?
        .iter()
        .map(|row| rows::leaf_id(row, "id"))
        .collect::<Result<Vec<_>, _>>()?;
    let restored = in_trash_order(item, restored);
    let at = StampColumns::of(&stamp).at;
    let backend = exec.backend();
    let count = count_siblings(exec, &group, &row.area, row.parent).await?;
    let position = row.position.min(count);
    if position < count {
        shift_siblings(exec, &group, &row.area, row.parent, (position, None), 1, at).await?;
    }
    exec.execute(
        &format!(
            "UPDATE oxleaf_localizations SET trashed = {} \
             WHERE leaf_id IN (SELECT id FROM oxleaf_leaves WHERE trashed_in = $1)",
            backend.bool_literal(false)
        ),
        vec![item.into()],
    )
    .await?;
    exec.execute(
        &format!(
            "UPDATE oxleaf_leaves SET trashed_in = NULL, updated_at = {}, \
             position = CASE WHEN id = $1 THEN $2 ELSE position END WHERE trashed_in = $1",
            backend.time_param(3)
        ),
        vec![item.into(), position.into(), at.into()],
    )
    .await?;

    // 3. `reachable` and `status` of the restored subtree, on every site where it has a
    // localization.
    let item_rows = read_rows(exec, item, None, false).await?;
    for item_row in item_rows
        .iter()
        .filter(|item_row| item_row.state != LocalizationState::Absent)
    {
        let parent_reachable = match row.parent {
            Some(_) => parent_rows
                .iter()
                .find(|parent_row| parent_row.site == item_row.site)
                .is_some_and(|parent_row| parent_row.reachable),
            None => true,
        };
        refresh_reachable(exec, &item_row.site, &row.lineage, parent_reachable).await?;
    }
    bump_tree(exec, &group).await?;
    Ok(restored)
}

/// Removes a trash item permanently, with every leaf whose lineage starts with the item's (its
/// own leaves and descendants trashed as separate items). It deletes, in this order: search
/// rows, relation rows whose source is purged, typed index rows, revisions, documents,
/// localization rows and leaf rows. Relation rows that point at a purged leaf stay. Returns the
/// removed leaves in the order of `trash`.
pub(crate) async fn purge(exec: &mut Exec<'_>, item: LeafId) -> Result<Vec<LeafId>, StorageError> {
    let not_found = || StorageError::NotFound {
        leaf: Some(item),
        site: None,
    };
    let Some(group) = lock_tree_of_leaf(exec, item).await? else {
        return Err(not_found());
    };
    let row = leaf_row(exec, item).await?.ok_or_else(not_found)?;
    if row.trashed_in != Some(item) {
        return Err(not_found());
    }
    let range = || -> Vec<Bind> {
        vec![
            row.lineage.as_str().into(),
            format!("{}~", row.lineage).into(),
        ]
    };
    let removed = exec
        .fetch_all(
            "SELECT id FROM oxleaf_leaves WHERE lineage >= $1 AND lineage < $2 \
             ORDER BY depth, position, seq",
            range(),
        )
        .await?
        .iter()
        .map(|row| rows::leaf_id(row, "id"))
        .collect::<Result<Vec<_>, _>>()?;
    let removed = in_trash_order(item, removed);

    derived::purge_rows(exec, &row.lineage).await?;
    let leaves = "SELECT id FROM oxleaf_leaves WHERE lineage >= $1 AND lineage < $2";
    for table in [
        "oxleaf_revisions",
        "oxleaf_documents",
        "oxleaf_localizations",
    ] {
        exec.execute(
            &format!("DELETE FROM {table} WHERE leaf_id IN ({leaves})"),
            range(),
        )
        .await?;
    }
    exec.execute(
        "DELETE FROM oxleaf_leaves WHERE lineage >= $1 AND lineage < $2",
        range(),
    )
    .await?;
    bump_tree(exec, &group).await?;
    Ok(removed)
}

/// The leaves of a trash item in the order of `trash`: the item's root first, then the others as
/// they come (by depth, position and `seq`).
fn in_trash_order(item: LeafId, mut leaves: Vec<LeafId>) -> Vec<LeafId> {
    if let Some(index) = leaves.iter().position(|leaf| *leaf == item) {
        let root = leaves.remove(index);
        leaves.insert(0, root);
    }
    leaves
}

/// The index of every site of a group in the group's site order.
fn site_order<'a>(shared: &'a super::exec::Shared, group: &str) -> HashMap<&'a str, usize> {
    shared
        .sites
        .group(group)
        .map(|group| {
            group
                .sites()
                .iter()
                .enumerate()
                .map(|(index, site)| (site.handle(), index))
                .collect()
        })
        .unwrap_or_default()
}

fn corrupt(what: &str) -> StorageError {
    StorageError::Database {
        message: format!("a stored leaf names {what} that has no row"),
    }
}
