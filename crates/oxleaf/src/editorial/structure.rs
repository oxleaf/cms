//! `MoveLeaf` and `ReorderLeaf`: structural changes to the tree of a site group. They take effect
//! at once on every site of the group, are part of no draft and carry no `base_version`; no
//! working draft, version, revision, live version, schedule or status changes.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::action::events;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, ContentEvent, Error, EventMeta, Outcome, Permission,
    Read, ReadCx, ReadMeta,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::LeafAction;
use crate::delivery::redirects::{self, RedirectChange};
use crate::id::LeafId;
use crate::site::tree::{self, Parent, PlannedMove, Position, Reordering};
use crate::storage::{LeafSummary, LocalizationState, PathChange, StorageRead as _};

/// One public path that a move changed: the leaf is enabled on the site and has a live version
/// there. Not storage's `PathChange`, which lists every changed path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UrlChange {
    /// The site of the path.
    pub site: String,
    /// The leaf whose path changed.
    pub leaf: LeafId,
    /// The path before the move.
    pub from: String,
    /// The path after the move.
    pub to: String,
}

impl From<&PathChange> for UrlChange {
    fn from(change: &PathChange) -> UrlChange {
        UrlChange {
            site: change.site.clone(),
            leaf: change.leaf,
            from: change.old_path.clone(),
            to: change.new_path.clone(),
        }
    }
}

/// What `MoveLeaf` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafMoved {
    /// The moved leaf.
    pub leaf: LeafId,
    /// The parent after the move; `null` for the root that fits the content type.
    pub parent: Option<LeafId>,
    /// The public paths that changed, by the group's site order and then depth-first in sibling
    /// order.
    pub changes: Vec<UrlChange>,
    /// The automatic redirects the move created.
    pub redirects_created: u32,
}

/// What `ReorderLeaf` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafReordered {
    /// The placed leaf.
    pub leaf: LeafId,
    /// The leaf's parent; `null` for the root that fits the content type.
    pub parent: Option<LeafId>,
    /// The leaf's 0-based place among its siblings outside the trash after the action.
    pub index: u32,
}

/// Moves a leaf with its subtree under another parent, or to another place under its parent, on
/// every site of its group at once. The leaf keeps its identity, its localizations and its slugs;
/// the paths of the subtree are recomputed on every site from the current slugs, and a slug that
/// waits in a working draft stays pending. The old public paths become automatic redirects.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveLeaf {
    /// The leaf to move, with its subtree.
    pub leaf: LeafId,
    /// The new parent leaf. Left out or `null`: the root that fits the content type, which is
    /// `/_data` for a non-routable leaf (a routable leaf never moves to the root).
    #[serde(default)]
    #[schemars(extend("x-oxleaf-nullable" = true))]
    pub parent: Option<LeafId>,
    /// The place among the new siblings: `"first"`, `"last"` (the default), `{ "before": <leaf
    /// id> }` or `{ "after": <leaf id> }`.
    #[serde(default)]
    #[schemars(extend("default" = "last"))]
    pub position: Option<Position>,
}

impl Action for MoveLeaf {
    type Output = LeafMoved;
    const META: ActionMeta = ActionMeta {
        name: "MoveLeaf",
        wire_name: "leaf_move",
        audit_code: "moved",
        event: "LeafMoved",
        title: "Move a leaf",
        description: "Moves a leaf with everything below it under another parent, on every site \
                      of its group at once. Slugs stay; paths change, and the old public URLs \
                      redirect to the leaf. Drafts, versions and statuses do not change.",
        needs: MOVE,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// The leaf and the new parent exist (`NotFound`), and the principal holds `move` on every leaf
    /// of the subtree on every site where it is enabled and on the new parent on each of those
    /// sites. A parent of another site group is no place in this tree: the permission is evaluated
    /// as for the root, and the tree rules then refuse the parent.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let leaf = cx.tx().localizations(self.leaf).await?;
        let parent = match self.parent {
            Some(parent) => Some(cx.tx().localizations(parent).await?),
            None => None,
        };
        let new_parent = new_parent(self.leaf, &leaf, self.parent, parent.as_deref())?;
        cx.access()
            .subtree_move(cx.principal(), self.leaf, Some(new_parent))
            .await
    }

    /// The tree rules of a move, in order; they write nothing.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let planned = self.planned(cx).await?;
        cx.carry(planned);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafMoved>, Error> {
        let mut planned = match cx.carried::<PlannedMove>() {
            Some(planned) => planned,
            None => self.planned(cx).await?,
        };
        let leaf = self.leaf;
        if planned.is_noop() {
            return Ok(Outcome::unchanged(LeafMoved {
                leaf,
                parent: planned.to_parent,
                changes: Vec::new(),
                redirects_created: 0,
            }));
        }
        let now = cx.now();
        tree::write_move(cx.tx(), leaf, &mut planned, now).await?;
        let recorded = redirects::record_at(cx.tx(), &redirect_changes(&planned), now).await?;
        let redirects_created = recorded.count();
        let changes: Vec<UrlChange> = planned.public.iter().map(UrlChange::from).collect();
        let position = self.position.unwrap_or_default();

        let meta = EventMeta::new(Self::META.name, cx.principal(), now);
        let mut emitted: Vec<Box<dyn ContentEvent>> = vec![Box::new(events::LeafMoved {
            meta: meta.clone(),
            leaf,
            from_parent: planned.from_parent,
            to_parent: planned.to_parent,
            redirects_created,
        })];
        emitted.extend(recorded.events(&meta));
        let audit = AuditDraft {
            target: Some(target(cx, leaf).await?),
            site: None,
            site_group: Some(planned.site_group.clone()),
            details: json!({
                "from_parent": planned.from_parent,
                "to_parent": planned.to_parent,
                "position": position,
                "redirects_created": redirects_created,
                "changes": changes,
            }),
        };
        let output = LeafMoved {
            leaf,
            parent: planned.to_parent,
            changes,
            redirects_created,
        };
        Ok(Outcome::changed(output, audit, emitted))
    }
}

impl MoveLeaf {
    /// The checked move of the input.
    async fn planned(&self, cx: &mut ActionCx<'_>) -> Result<PlannedMove, Error> {
        tree::plan_checked_move(
            cx.tx(),
            self.leaf,
            Parent::from(self.parent),
            self.position.unwrap_or_default(),
        )
        .await
    }
}

/// Places a leaf elsewhere among its current siblings. The order is the same on every site of the
/// group; no slug, path or document changes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReorderLeaf {
    /// The leaf to place.
    pub leaf: LeafId,
    /// Its new place among its siblings: `"first"`, `"last"`, `{ "before": <leaf id> }` or
    /// `{ "after": <leaf id> }`.
    pub position: Position,
}

impl Action for ReorderLeaf {
    type Output = LeafReordered;
    const META: ActionMeta = ActionMeta {
        name: "ReorderLeaf",
        wire_name: "leaf_reorder",
        audit_code: "reordered",
        event: "LeafReordered",
        title: "Reorder a leaf",
        description: "Places a leaf before or after one of its siblings, first or last. The order \
                      is the same on every site of the group; no URL changes.",
        needs: MOVE,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// The leaf exists (`NotFound`), and the principal holds `move` on every leaf of the subtree on
    /// every site where it is enabled.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        site_group(cx, self.leaf).await?;
        cx.access()
            .subtree_move(cx.principal(), self.leaf, None)
            .await
    }

    /// The leaf is not in the trash, and the position names a valid sibling.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let reordering = tree::plan_reorder(cx.tx(), self.leaf, self.position).await?;
        cx.carry(reordering);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafReordered>, Error> {
        let reordering = match cx.carried::<Reordering>() {
            Some(reordering) => reordering,
            None => tree::plan_reorder(cx.tx(), self.leaf, self.position).await?,
        };
        let leaf = self.leaf;
        let output = LeafReordered {
            leaf,
            parent: reordering.parent,
            index: reordering.index,
        };
        if reordering.index == reordering.current_index {
            return Ok(Outcome::unchanged(output));
        }
        let now = cx.now();
        tree::write_reorder(cx.tx(), leaf, &reordering, now).await?;

        let event = events::LeafReordered {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            leaf,
            parent: reordering.parent,
        };
        let audit = AuditDraft {
            target: Some(target(cx, leaf).await?),
            site: None,
            site_group: Some(reordering.site_group.clone()),
            details: json!({ "parent": reordering.parent, "position": self.position }),
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

/// What the two structural actions and `move_preview` need to be listed: `move` somewhere.
const MOVE: &[Permission] = &[Permission::Leaf(LeafAction::Move)];

/// The automatic redirects a planned move records: one per public path that changes, in the order
/// of the move's changes. Paths of non-routable leaves answer nothing, so they get none.
fn redirect_changes(planned: &PlannedMove) -> Vec<RedirectChange> {
    if !planned.routable {
        return Vec::new();
    }
    planned
        .public
        .iter()
        .map(|change| RedirectChange {
            site: change.site.clone(),
            leaf: change.leaf,
            old_path: Some(change.old_path.clone()),
            new_path: change.new_path.clone(),
        })
        .collect()
}

/// The new parent as the permission check of a move sees it, from the localizations of the leaf
/// and of the parent: `None` for the root, and also for a parent of another site group, which is no
/// place in this tree (the tree rules refuse it later).
///
/// # Errors
///
/// `NotFound` for a leaf or a parent that does not exist.
fn new_parent(
    leaf: LeafId,
    rows: &[LeafSummary],
    parent: Option<LeafId>,
    parent_rows: Option<&[LeafSummary]>,
) -> Result<Option<LeafId>, Error> {
    let Some(group) = rows.first().map(|row| row.site_group.as_str()) else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    let Some(parent) = parent else {
        return Ok(None);
    };
    match parent_rows.and_then(<[LeafSummary]>::first) {
        None => Err(Error::not_found("leaf", parent.to_string())),
        Some(row) if row.site_group == group => Ok(Some(parent)),
        Some(_) => Ok(None),
    }
}

/// The input of `move_preview`: the impact of a `MoveLeaf` with the same input, before it runs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MovePreview {
    /// The leaf to move, with its subtree.
    pub leaf: LeafId,
    /// The new parent leaf. Left out or `null`: the root that fits the content type.
    #[serde(default)]
    #[schemars(extend("x-oxleaf-nullable" = true))]
    pub parent: Option<LeafId>,
    /// The place among the new siblings: `"first"`, `"last"` (the default), `{ "before": <leaf
    /// id> }` or `{ "after": <leaf id> }`.
    #[serde(default)]
    #[schemars(extend("default" = "last"))]
    pub position: Option<Position>,
}

/// What `move_preview` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MoveImpact {
    /// The public paths the move would change, as `MoveLeaf` would return them.
    pub changes: Vec<UrlChange>,
    /// The number of automatic redirects the move would create.
    pub redirects: u32,
}

/// `move_preview`: the URL changes and the number of automatic redirects of a move, or the error
/// the move would fail with. It needs what `MoveLeaf` needs and writes nothing.
impl Read for MovePreview {
    type Output = MoveImpact;
    const META: ReadMeta = ReadMeta {
        name: "move_preview",
        struct_name: "MovePreview",
        title: "Preview a move",
        description: "Shows which public URLs a move of a leaf would change and how many \
                      automatic redirects it would create, or the error the move would fail with. \
                      Nothing is moved.",
        needs: MOVE,
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<MoveImpact, Error> {
        let storage = cx.storage();
        let rows = storage.localizations(self.leaf).await?;
        let parent_rows = match self.parent {
            Some(parent) => Some(storage.localizations(parent).await?),
            None => None,
        };
        let new_parent = new_parent(self.leaf, &rows, self.parent, parent_rows.as_deref())?;
        cx.access()
            .subtree_move(cx.principal(), self.leaf, Some(new_parent))
            .await?;
        // The checks of the move run in a transaction that is always rolled back.
        let mut tx = cx.source().begin().await?;
        let planned = tree::plan_checked_move(
            &mut tx,
            self.leaf,
            Parent::from(self.parent),
            self.position.unwrap_or_default(),
        )
        .await;
        tx.rollback().await?;
        let planned = planned?;
        let redirects = redirect_changes(&planned)
            .iter()
            .filter(|change| change.old_path.as_deref() != Some(change.new_path.as_str()))
            .count();
        Ok(MoveImpact {
            changes: planned.public.iter().map(UrlChange::from).collect(),
            redirects: u32::try_from(redirects).unwrap_or(u32::MAX),
        })
    }
}

/// The site group of a leaf in the tree or in the trash.
///
/// # Errors
///
/// `NotFound` for a leaf that does not exist; the storage errors of the read.
async fn site_group(cx: &mut ActionCx<'_>, leaf: LeafId) -> Result<String, Error> {
    cx.tx()
        .localizations(leaf)
        .await?
        .first()
        .map(|row| row.site_group.clone())
        .ok_or_else(|| Error::not_found("leaf", leaf.to_string()))
}

/// The audit target of a group-wide action on a leaf: its title on the first site of the group
/// where it has a document.
async fn target(cx: &mut ActionCx<'_>, leaf: LeafId) -> Result<AuditTargetDraft, Error> {
    let rows = cx.tx().localizations(leaf).await?;
    let label = rows
        .iter()
        .find(|row| row.state != LocalizationState::Absent)
        .or_else(|| rows.first())
        .map(|row| row.title.clone())
        .unwrap_or_default();
    Ok(AuditTargetDraft {
        kind: TargetKind::Leaf,
        id: Some(leaf.as_uuid()),
        label,
    })
}
