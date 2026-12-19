//! Moving a leaf with its subtree under another parent, and reordering it among its siblings.
//!
//! A move applies to every site of the group at once: the leaf keeps its identity, its
//! localizations, its slugs and its subtree; only its parent, its place and the paths change. A
//! move to the parent the leaf already has only changes its place. [`plan_move`] runs the checks
//! and lists the paths that would change; [`move_leaf`] runs it and then writes. [`reorder`] places
//! a leaf among its current siblings and changes no path.

use std::collections::HashMap;

use laravel::time::Timestamp;
use serde_json::json;

use super::place::{MAX_DEPTH, sibling_index};
use super::slug::{blocked, children, descendants};
use super::{MAX_PATH_CHARS, Parent, Position, path_of};
use crate::action::Error;
use crate::id::LeafId;
use crate::schema::ParentKind;
use crate::storage::{
    LeafSummary, LocalizationState, ParentRef, PathChange, Stamp, StampActor, StampNames,
    StampSource, StorageError, StorageRead as _, StoredPlace, Tx,
};

/// What a move would change: every path of the moved subtree that changes, on every site.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovePlan {
    /// One entry per leaf of the subtree and site whose path changes, routable or not, published
    /// or not: sites in the group's order, and within a site ascending by the old path (byte
    /// order). A move to the leaf's current parent changes no path.
    pub changes: Vec<PathChange>,
}

/// A checked move, with what the action that writes it needs beside the plan.
#[derive(Clone, Debug)]
pub(crate) struct Planned {
    pub(crate) plan: MovePlan,
    /// The leaf's site group.
    pub(crate) site_group: String,
    /// The parent the leaf has now; `None` for the root that fits its content type.
    pub(crate) from_parent: Option<LeafId>,
    /// The parent after the move; `None` for the root that fits its content type.
    pub(crate) to_parent: Option<LeafId>,
    /// The new parent as storage names it.
    to: ParentRef,
    /// The new parent is the current one: the move only changes the place.
    pub(crate) same_parent: bool,
    /// The leaf's 0-based index among its siblings outside the trash, now.
    pub(crate) current_index: u32,
    /// Its index after the move, counted without the leaf.
    pub(crate) index: u32,
    /// The changes of paths that are public before the move (the leaf is routable, enabled there
    /// and has a live version): sites in the group's order, then depth-first in sibling order.
    pub(crate) public: Vec<PathChange>,
    /// The leaf's content type is routable. Its subtree may hold owned child leaves, which are not;
    /// a non-routable leaf has only non-routable descendants.
    pub(crate) routable: bool,
}

impl Planned {
    /// The move changes neither the parent nor the place.
    pub(crate) fn is_noop(&self) -> bool {
        self.same_parent && self.index == self.current_index
    }
}

/// A checked reorder.
#[derive(Clone, Debug)]
pub(crate) struct Reordering {
    /// The leaf's site group.
    pub(crate) site_group: String,
    /// The leaf's parent; `None` for the root that fits its content type.
    pub(crate) parent: Option<LeafId>,
    /// The leaf's 0-based index among its siblings outside the trash, now.
    pub(crate) current_index: u32,
    /// Its index after the reorder.
    pub(crate) index: u32,
}

/// Runs the checks of a move of `leaf` with its subtree under `parent` at `position`, against the
/// state the `Tx` sees, and lists the paths that would change. It writes nothing. The checks, in
/// order; the first failure ends it:
///
/// 1. the leaf and the new parent exist (`NotFound`);
/// 2. neither is in the trash (the leaf: `Trashed`; the new parent: `Conflict`, reason
///    `parent_trashed`, details `{ parent, label }`);
/// 3. the new parent belongs to the leaf's site group (`NotAllowedHere`, `other_site_group`);
/// 4. the leaf is not the home leaf (`home_fixed`);
/// 5. the new parent is neither the leaf nor one of its descendants (`own_subtree`);
/// 6. a routable leaf never moves under a non-routable leaf (`mixed_routability`) or to the root
///    (`home_exists`), and a non-routable leaf stays on its side of the tree: under `/_data`, or
///    in the page tree as an owned child leaf (`data_boundary`);
/// 7. the new parent's content type allows the leaf's (`child_type_not_allowed`);
/// 8. `position` names a valid sibling under the new parent (`not_a_sibling`);
/// 9. where the leaf has a localization the new parent has one too, and where the leaf is enabled
///    the new parent is enabled (`Conflict`, `parent_not_enabled`, details `{ sites }`);
/// 10. on every site where the leaf has a localization, no sibling under the new parent uses its
///     current slug (`Conflict`, `slug_taken`, details `{ clashes: [{ site, slug, path,
///     taken_by }] }`);
/// 11. no resulting URL path in the subtree is blocked (`Conflict`, `path_reserved`, details
///     `{ paths: [{ leaf, site, path }] }`);
/// 12. no resulting path in the subtree has more than 1024 characters (`Conflict`,
///     `path_too_long`, details `{ paths }`);
/// 13. no leaf of the subtree ends more than 32 levels deep (`NotAllowedHere`, `too_deep`).
///
/// A move to the current parent checks only 1 to 5 and 8, because it changes the place alone.
///
/// # Errors
///
/// The errors of the checks; the storage errors of the reads.
pub async fn plan_move(
    tx: &mut Tx,
    leaf: LeafId,
    parent: Parent,
    position: Position,
) -> Result<MovePlan, Error> {
    Ok(plan(tx, leaf, parent, position).await?.plan)
}

/// Moves `leaf` with its subtree under `parent` at `position`: [`plan_move`], then the write. The
/// leaf gets the new parent and place; on every site where it has a localization, its path and the
/// paths of its descendants with a localization there are recomputed. Leaves in the trash below it
/// keep their place under it. Documents, versions, revisions, slugs and live versions are not
/// touched. Returns the plan of the paths that changed.
///
/// # Errors
///
/// The errors of [`plan_move`]; the same errors when another write changed the tree after the
/// checks; the storage errors of the reads and the write.
pub async fn move_leaf(
    tx: &mut Tx,
    leaf: LeafId,
    parent: Parent,
    position: Position,
) -> Result<MovePlan, Error> {
    let at = tx.shared().clock.now();
    let mut planned = plan(tx, leaf, parent, position).await?;
    write(tx, leaf, &mut planned, at).await?;
    Ok(planned.plan)
}

/// Places `leaf` at `position` among its current siblings, which every site of the group shares.
/// No slug, path or document changes, on any site.
///
/// # Errors
///
/// `NotFound` for an unknown leaf; `Trashed`; `NotAllowedHere` with reason `not_a_sibling` for a
/// position that names no sibling outside the trash or the leaf itself; the storage errors of the
/// reads and the write.
pub async fn reorder(tx: &mut Tx, leaf: LeafId, position: Position) -> Result<(), Error> {
    let at = tx.shared().clock.now();
    let reordering = plan_reorder(tx, leaf, position).await?;
    write_reorder(tx, leaf, &reordering, at).await
}

/// The checks of a move and its plan: [`plan_move`] with what the action needs beside it.
///
/// # Errors
///
/// As [`plan_move`].
pub(crate) async fn plan(
    tx: &mut Tx,
    leaf: LeafId,
    parent: Parent,
    position: Position,
) -> Result<Planned, Error> {
    let shared = tx.shared();
    // 1. Both exist.
    let Some(place) = crate::storage::place(&mut tx.exec(), leaf).await? else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    crate::storage::lock_tree(&mut tx.exec(), &place.site_group).await?;
    let rows = tx.localizations(leaf).await?;
    let Some(head) = rows.first().cloned() else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    let target = match parent {
        Parent::Root => None,
        Parent::Leaf(target) => match crate::storage::place(&mut tx.exec(), target).await? {
            Some(target_place) => Some((target, target_place, tx.localizations(target).await?)),
            None => return Err(Error::not_found("leaf", target.to_string())),
        },
    };
    if let Some((target, _, target_rows)) = &target
        && target_rows.is_empty()
    {
        return Err(Error::not_found("leaf", target.to_string()));
    }

    // 2. Neither is in the trash.
    if let Some(item) = place.trashed_in {
        return Err(crate::editorial::trash::trashed_leaf(tx, leaf, item).await);
    }
    if let Some((target, target_place, target_rows)) = &target
        && target_place.trashed_in.is_some()
    {
        let label = target_rows
            .iter()
            .find(|row| row.state != LocalizationState::Absent)
            .or_else(|| target_rows.first())
            .map(|row| row.title.clone())
            .unwrap_or_default();
        return Err(Error::conflict(
            "parent_trashed",
            json!({ "parent": target, "label": label }),
            format!("The new parent {target} is in the trash."),
        ));
    }
    // 3. The same site group.
    if let Some((target, target_place, _)) = &target
        && target_place.site_group != place.site_group
    {
        return Err(Error::not_allowed_here(
            "other_site_group",
            json!({}),
            format!(
                "The new parent {target} belongs to another site group than the leaf ({}).",
                place.site_group
            ),
        ));
    }
    // 4. The home leaf stays where it is.
    if head.parent == ParentRef::SiteRoot {
        return Err(Error::not_allowed_here(
            "home_fixed",
            json!({}),
            "The home leaf cannot be moved.",
        ));
    }
    // 5. Not into its own subtree.
    if let Some((target, target_place, _)) = &target
        && (*target == leaf || target_place.ancestors.contains(&leaf))
    {
        return Err(Error::not_allowed_here(
            "own_subtree",
            json!({}),
            "A leaf cannot move under itself or one of its descendants.",
        ));
    }
    // 6. Routability; the root that fits the content type.
    let routable = routable(&shared.schema, &place);
    let to = match &target {
        None if routable => {
            return Err(Error::not_allowed_here(
                "home_exists",
                json!({}),
                "A routable leaf cannot move to the root: the tree has its home leaf there.",
            ));
        }
        None if !place.under_data => return Err(data_boundary()),
        None => ParentRef::DataRoot,
        Some((target, target_place, _)) => {
            if routable && !self::routable(&shared.schema, target_place) {
                return Err(Error::not_allowed_here(
                    "mixed_routability",
                    json!({}),
                    format!(
                        "A {} leaf cannot go under a {} leaf: a page never goes under a leaf \
                         without a URL.",
                        place.content_type, target_place.content_type
                    ),
                ));
            }
            if place.under_data != target_place.under_data {
                return Err(data_boundary());
            }
            ParentRef::Leaf(*target)
        }
    };
    let same_parent = to == head.parent;
    // 7. The allowed child types; a move to the current parent changes the place only.
    if !same_parent {
        let kind = match &target {
            Some((_, target_place, _)) => ParentKind::Leaf(&target_place.content_type),
            None => ParentKind::DataRoot,
        };
        if !shared.schema.allows_child(kind, &place.content_type) {
            return Err(Error::not_allowed_here(
                "child_type_not_allowed",
                json!({}),
                format!(
                    "The new parent does not allow a {} child.",
                    place.content_type
                ),
            ));
        }
    }
    // 8. The position, counted without the leaf.
    let first_site = rows.first().map(|row| row.site.clone()).unwrap_or_default();
    let index = index_among(tx, &first_site, to, leaf, position).await?;
    let current_index = head.position;
    let from_parent = leaf_of(head.parent);
    let to_parent = leaf_of(to);
    let mut planned = Planned {
        plan: MovePlan::default(),
        site_group: place.site_group.clone(),
        from_parent,
        to_parent,
        to,
        same_parent,
        current_index,
        index,
        public: Vec::new(),
        routable,
    };
    if same_parent {
        return Ok(planned);
    }

    let target_rows: HashMap<&str, &LeafSummary> = target
        .as_ref()
        .map(|(_, _, rows)| rows.iter().map(|row| (row.site.as_str(), row)).collect())
        .unwrap_or_default();
    let localized: Vec<&LeafSummary> = rows
        .iter()
        .filter(|row| row.state != LocalizationState::Absent)
        .collect();
    // 9. The new parent has a localization where the leaf has one, and is enabled where it is.
    if target.is_some() {
        let sites: Vec<&str> = localized
            .iter()
            .filter(|row| match target_rows.get(row.site.as_str()) {
                Some(parent) if parent.state != LocalizationState::Absent => {
                    enabled(row) && !enabled(parent)
                }
                _ => true,
            })
            .map(|row| row.site.as_str())
            .collect();
        if !sites.is_empty() {
            return Err(Error::conflict(
                "parent_not_enabled",
                json!({ "sites": sites }),
                format!(
                    "The new parent is not enabled on {}, where the leaf is.",
                    sites.join(", ")
                ),
            ));
        }
    }
    // 10. No sibling under the new parent uses the leaf's current slug.
    let mut clashes = Vec::new();
    for row in &localized {
        let Some(slug) = row.slug.as_deref() else {
            continue;
        };
        let siblings = tx.find(&children(&row.site, to, false)).await?.summaries;
        if let Some(taker) = siblings
            .iter()
            .find(|sibling| sibling.id != leaf && sibling.slug.as_deref() == Some(slug))
        {
            clashes.push(json!({
                "site": row.site,
                "slug": slug,
                "path": taker.path,
                "taken_by": taker.id,
            }));
        }
    }
    if !clashes.is_empty() {
        return Err(Error::conflict(
            "slug_taken",
            json!({ "clashes": clashes }),
            "A sibling under the new parent already uses the leaf's slug.",
        ));
    }

    // The subtree on each site, with the paths it gets.
    let mut reserved = Vec::new();
    let mut too_long = Vec::new();
    let mut deepest = head.depth;
    let mut changes = Vec::new();
    let mut public = Vec::new();
    for row in &localized {
        let Some(site) = shared.sites.site(&row.site) else {
            continue;
        };
        let (Some(slug), Some(old_top)) = (row.slug.as_deref(), row.path.as_deref()) else {
            continue;
        };
        let parent_path = target_rows
            .get(row.site.as_str())
            .and_then(|parent| parent.path.clone())
            .unwrap_or_default();
        let new_top = path_of(to, &parent_path, slug);
        let below = tx.find(&descendants(&row.site, leaf)).await?.summaries;
        let mut nodes: Vec<&LeafSummary> = Vec::with_capacity(below.len() + 1);
        nodes.push(row);
        nodes.extend(below.iter());
        let rank = depth_first(
            leaf,
            below
                .iter()
                .map(|node| (node.id, node.parent, node.position)),
        );
        let mut site_changes = Vec::new();
        for node in nodes {
            deepest = deepest.max(node.depth);
            let Some(old) = node.path.as_deref() else {
                continue;
            };
            let Some(rest) = old.strip_prefix(old_top) else {
                continue;
            };
            let new = format!("{new_top}{rest}");
            // An owned child leaf in a routable subtree has a path but no URL.
            let node_routable = shared
                .schema
                .content_type(&node.content_type)
                .map_or(routable, |def| def.routable);
            if node_routable && blocked(&shared.sites, site, &site.url_path(&new)) {
                reserved.push(json!({ "leaf": node.id, "site": row.site, "path": new }));
            }
            if new.chars().count() > MAX_PATH_CHARS {
                too_long.push(json!({ "leaf": node.id, "site": row.site, "path": new }));
            }
            if new != old {
                let change = PathChange {
                    leaf: node.id,
                    site: row.site.clone(),
                    old_path: old.to_owned(),
                    new_path: new,
                    had_live: node.has_live,
                };
                if node_routable && enabled(node) && node.has_live {
                    public.push((rank.get(&node.id).copied().unwrap_or(0), change.clone()));
                }
                site_changes.push(change);
            }
        }
        site_changes.sort_by(|a, b| a.old_path.cmp(&b.old_path));
        changes.extend(site_changes);
    }
    // 11. No resulting URL path is blocked.
    if !reserved.is_empty() {
        return Err(Error::conflict(
            "path_reserved",
            json!({ "paths": reserved }),
            "The move would give a leaf a reserved URL.",
        ));
    }
    // 12. No resulting path is too long.
    if !too_long.is_empty() {
        return Err(Error::conflict(
            "path_too_long",
            json!({ "paths": too_long }),
            format!("The move would give a leaf a path of more than {MAX_PATH_CHARS} characters."),
        ));
    }
    // 13. No leaf of the subtree ends too deep.
    let new_depth = target_rows
        .values()
        .next()
        .map_or(1, |parent| parent.depth + 1);
    if deepest - head.depth + new_depth > MAX_DEPTH {
        return Err(Error::not_allowed_here(
            "too_deep",
            json!({}),
            format!("A leaf is at most {MAX_DEPTH} levels deep."),
        ));
    }

    // The public changes: the sites in the group's order (as `rows`), then depth-first.
    let order: Vec<&str> = rows.iter().map(|row| row.site.as_str()).collect();
    public
        .sort_by_key(|(rank, change)| (order.iter().position(|site| *site == change.site), *rank));
    planned.public = public.into_iter().map(|(_, change)| change).collect();
    planned.plan.changes = changes;
    Ok(planned)
}

/// Writes a checked move with the time `at`: a move to the current parent changes the place only.
/// Replaces the plan's changes with the paths storage changed, which are the same.
///
/// # Errors
///
/// The errors of the checks, when another write changed the tree after them; the storage errors of
/// the write.
pub(crate) async fn write(
    tx: &mut Tx,
    leaf: LeafId,
    planned: &mut Planned,
    at: Timestamp,
) -> Result<(), Error> {
    let stamp = structural(at);
    if planned.same_parent {
        if planned.index != planned.current_index {
            tx.reorder(leaf, planned.index, stamp).await?;
        }
        return Ok(());
    }
    let changes = tx
        .move_leaf(leaf, planned.to, Some(planned.index), stamp)
        .await
        .map_err(refused)?;
    planned.plan.changes = changes;
    Ok(())
}

/// The checks of a reorder: the leaf exists and is not in the trash, and `position` names a valid
/// sibling.
///
/// # Errors
///
/// As [`reorder`].
pub(crate) async fn plan_reorder(
    tx: &mut Tx,
    leaf: LeafId,
    position: Position,
) -> Result<Reordering, Error> {
    let Some(place) = crate::storage::place(&mut tx.exec(), leaf).await? else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    crate::storage::lock_tree(&mut tx.exec(), &place.site_group).await?;
    let rows = tx.localizations(leaf).await?;
    let Some(head) = rows.first() else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    if let Some(item) = place.trashed_in {
        return Err(crate::editorial::trash::trashed_leaf(tx, leaf, item).await);
    }
    let (parent, current_index, site) = (head.parent, head.position, head.site.clone());
    let index = index_among(tx, &site, parent, leaf, position).await?;
    Ok(Reordering {
        site_group: place.site_group,
        parent: leaf_of(parent),
        current_index,
        index,
    })
}

/// Writes a checked reorder with the time `at`; nothing when the place does not change.
///
/// # Errors
///
/// The storage errors of the write.
pub(crate) async fn write_reorder(
    tx: &mut Tx,
    leaf: LeafId,
    reordering: &Reordering,
    at: Timestamp,
) -> Result<(), Error> {
    if reordering.index != reordering.current_index {
        tx.reorder(leaf, reordering.index, structural(at)).await?;
    }
    Ok(())
}

/// The index that `position` names among the children of `parent` outside the trash, the leaf
/// left out: `First` is 0, `Last` the number of the others, `Before(x)` the index of `x`,
/// `After(x)` that index plus 1. The order is the group's; `site` is any site of it.
async fn index_among(
    tx: &mut Tx,
    site: &str,
    parent: ParentRef,
    leaf: LeafId,
    position: Position,
) -> Result<u32, Error> {
    let siblings: Vec<LeafSummary> = tx
        .find(&children(site, parent, true))
        .await?
        .summaries
        .into_iter()
        .filter(|sibling| sibling.id != leaf)
        .collect();
    let index = match position {
        Position::First => 0,
        Position::Last => siblings.len(),
        Position::Before(sibling) => sibling_index(&siblings, sibling)?,
        Position::After(sibling) => sibling_index(&siblings, sibling)? + 1,
    };
    Ok(u32::try_from(index).unwrap_or(u32::MAX))
}

/// The rank of each descendant of `top`, given as (leaf, parent, position), in depth-first order,
/// children in sibling order; `top` itself is 0.
pub(crate) fn depth_first(
    top: LeafId,
    below: impl Iterator<Item = (LeafId, ParentRef, u32)>,
) -> HashMap<LeafId, usize> {
    let mut children: HashMap<LeafId, Vec<(u32, LeafId)>> = HashMap::new();
    for (id, parent, position) in below {
        if let ParentRef::Leaf(parent) = parent {
            children.entry(parent).or_default().push((position, id));
        }
    }
    for list in children.values_mut() {
        list.sort_unstable_by_key(|(position, _)| *position);
    }
    let mut rank = HashMap::new();
    let mut stack = vec![top];
    while let Some(next) = stack.pop() {
        rank.insert(next, rank.len());
        if let Some(list) = children.get(&next) {
            stack.extend(list.iter().rev().map(|(_, child)| *child));
        }
    }
    rank
}

/// The refusal of a move across the edge of `/_data`: a leaf keeps the part of the tree it was
/// created in, because storage never changes a leaf's area.
fn data_boundary() -> Error {
    Error::not_allowed_here(
        "data_boundary",
        json!({}),
        "A leaf under /_data stays under /_data, and a leaf in the page tree stays in the page \
         tree.",
    )
}

/// Whether a leaf's content type is routable; for a content type the schema no longer knows, the
/// part of the tree it sits in.
fn routable(schema: &crate::schema::SchemaDescription, place: &StoredPlace) -> bool {
    schema
        .content_type(&place.content_type)
        .map_or(!place.under_data, |def| def.routable)
}

/// The derived state `enabled`: the own switch is on and no ancestor's is off on the site.
fn enabled(row: &LeafSummary) -> bool {
    row.state == LocalizationState::Enabled && row.reachable
}

/// The parent leaf of a parent reference; `None` for a root.
const fn leaf_of(parent: ParentRef) -> Option<LeafId> {
    match parent {
        ParentRef::Leaf(leaf) => Some(leaf),
        ParentRef::SiteRoot | ParentRef::DataRoot => None,
    }
}

/// The stamp of a structural write: only its time is stored.
fn structural(at: Timestamp) -> Stamp {
    Stamp {
        actor: StampActor::System,
        source: StampSource::Admin,
        at,
        names: StampNames::default(),
    }
}

/// Brings the trash item of `leaf` back into its tree, in the caller's transaction: on every site
/// where the leaf has a localization, no sibling outside the trash may use its current slug, and a
/// second home leaf fails the same way (`Conflict`, `slug_taken`, details `{ clashes: [{ site,
/// slug, path, taken_by }] }` in the group's site order). The paths of the restored subtree are the
/// ones storage kept current while it was in the trash, so they follow the parent's current paths;
/// a leaf whose parent is no longer enabled on a site comes back disabled through that ancestor
/// there; the leaf returns to the place it kept.
///
/// # Errors
///
/// `NotFound` for a leaf that is not the root of a trash item; `Conflict` with the reason
/// `parent_trashed` (details `{ parent, label }`) while its parent is in the trash; `slug_taken`;
/// the storage errors of the reads and the write.
pub async fn reattach(tx: &mut Tx, leaf: LeafId) -> Result<(), Error> {
    let at = tx.shared().clock.now();
    reattach_at(tx, leaf, at).await.map(|_| ())
}

/// [`reattach`] at `at`; returns the restored leaves, the leaf first.
pub(crate) async fn reattach_at(
    tx: &mut Tx,
    leaf: LeafId,
    at: Timestamp,
) -> Result<Vec<LeafId>, Error> {
    let not_found = || Error::not_found("leaf", leaf.to_string());
    let Some(place) = crate::storage::place(&mut tx.exec(), leaf).await? else {
        return Err(not_found());
    };
    crate::storage::lock_tree(&mut tx.exec(), &place.site_group).await?;
    if place.trashed_in != Some(leaf) {
        return Err(not_found());
    }
    let parent = match place.ancestors.first() {
        Some(parent) => ParentRef::Leaf(*parent),
        None if place.under_data => ParentRef::DataRoot,
        None => ParentRef::SiteRoot,
    };
    if let ParentRef::Leaf(parent) = parent
        && let Some(parent_place) = crate::storage::place(&mut tx.exec(), parent).await?
        && parent_place.trashed_in.is_some()
    {
        let label = tx
            .localizations(parent)
            .await?
            .iter()
            .find(|row| row.state != LocalizationState::Absent)
            .map(|row| row.title.clone())
            .unwrap_or_default();
        return Err(Error::conflict(
            "parent_trashed",
            json!({ "parent": parent, "label": label }),
            format!("The parent {parent} is in the trash."),
        ));
    }

    let rows = tx.localizations(leaf).await?;
    let mut clashes = Vec::new();
    for row in rows
        .iter()
        .filter(|row| row.state != LocalizationState::Absent)
    {
        let Some(slug) = row.slug.as_deref() else {
            continue;
        };
        let siblings = tx
            .find(&children(&row.site, parent, false))
            .await?
            .summaries;
        if let Some(taker) = siblings
            .iter()
            .find(|sibling| sibling.id != leaf && sibling.slug.as_deref() == Some(slug))
        {
            clashes.push(json!({
                "site": row.site,
                "slug": slug,
                "path": taker.path,
                "taken_by": taker.id,
            }));
        }
    }
    if !clashes.is_empty() {
        return Err(Error::conflict(
            "slug_taken",
            json!({ "clashes": clashes }),
            "A sibling now uses the restored leaf's slug.",
        ));
    }
    match tx.restore(leaf, structural(at)).await {
        Ok(restored) => Ok(restored),
        Err(StorageError::PathTaken { site, path, by }) => {
            let slug = path.rsplit('/').next().unwrap_or_default().to_owned();
            Err(Error::conflict(
                "slug_taken",
                json!({ "clashes": [{ "site": site, "slug": slug, "path": path, "taken_by": by }] }),
                "Another leaf now uses a path of the restored subtree.",
            ))
        }
        Err(error) => Err(error.into()),
    }
}

/// A storage error of the write after the checks passed, when another write changed the tree in
/// between: the error the check gives.
fn refused(error: StorageError) -> Error {
    match error {
        StorageError::PathTaken { site, path, by } => {
            let slug = path.rsplit('/').next().unwrap_or_default().to_owned();
            Error::conflict(
                "slug_taken",
                json!({ "clashes": [{ "site": site, "slug": slug, "path": path, "taken_by": by }] }),
                "A sibling under the new parent already uses the leaf's slug.",
            )
        }
        StorageError::ParentNotLocalized { site, .. } => Error::conflict(
            "parent_not_enabled",
            json!({ "sites": [site] }),
            format!("The new parent is not enabled on {site}, where the leaf is."),
        ),
        StorageError::PathTooLong { .. } => Error::conflict(
            "path_too_long",
            json!({ "paths": [] }),
            format!("The move would give a leaf a path of more than {MAX_PATH_CHARS} characters."),
        ),
        error => Error::from(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_first_visits_children_in_sibling_order_before_the_next_sibling() {
        let top = LeafId::new();
        let (a, b, a1) = (LeafId::new(), LeafId::new(), LeafId::new());
        let below = [
            (b, ParentRef::Leaf(top), 1),
            (a1, ParentRef::Leaf(a), 0),
            (a, ParentRef::Leaf(top), 0),
        ];
        let rank = depth_first(top, below.into_iter());
        assert_eq!([rank[&top], rank[&a], rank[&a1], rank[&b]], [0, 1, 2, 3]);
    }
}
