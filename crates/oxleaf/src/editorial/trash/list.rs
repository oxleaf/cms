//! The read `trash_list`: the trash items a principal may restore, newest first.

use std::collections::{BTreeMap, HashSet};

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::TrashKind;
use super::store::{self, TrashItem};
use crate::action::{Error, ErrorData, ErrorKind, Permission, Read, ReadCx, ReadMeta};
use crate::audit::ActorRef;
use crate::auth::{Capability, LeafAction, Reach};
use crate::id::LeafId;
use crate::query::Page;

/// The items of a page of `trash_list`.
const PER_PAGE: u32 = 50;

/// The input of `trash_list`: one page of the trash items the principal may restore.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrashList {
    /// Keeps the items of this kind.
    #[serde(default)]
    pub kind: Option<TrashKind>,
    /// Keeps the leaf items of this site group; no asset item matches.
    #[serde(default)]
    pub site_group: Option<String>,
    /// Keeps the items whose title on any site, or whose filename, contains this text, compared
    /// without case.
    #[serde(default)]
    pub q: Option<String>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
}

/// One item of `trash_list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TrashListItem {
    /// The trashed leaf or asset.
    pub id: Uuid,
    /// `leaf` or `asset`.
    pub kind: TrashKind,
    /// A leaf's title on the first site of its group where it has a document; an asset's filename.
    pub label: String,
    /// A leaf's title on every site where it has a document; empty for an asset.
    pub titles: BTreeMap<String, String>,
    /// The leaf's content type; `null` for an asset.
    pub content_type: Option<String>,
    /// The leaf's site group; `null` for an asset.
    pub site_group: Option<String>,
    /// The other leaves that went to the trash with it; 0 for an asset.
    pub child_count: u32,
    /// Who moved the item to the trash, with the names stored then.
    pub trashed_by: ActorRef,
    /// When the item was moved to the trash.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub trashed_at: Timestamp,
    /// When the item is purged: 30 days after `trashed_at`.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub purge_at: Timestamp,
    /// Whether the item can be restored now: false while its parent is in the trash.
    pub restorable: bool,
    /// The parent in the trash that blocks a restore; `null` when the item is restorable.
    pub blocked_by: Option<TrashBlockedBy>,
}

/// The parent in the trash that a leaf item waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TrashBlockedBy {
    /// The parent leaf.
    pub parent: LeafId,
    /// The parent's title on the first site of its group where it has a document.
    pub label: String,
}

/// `trash_list`: `delete` on any site or `assets.delete`.
impl Read for TrashList {
    type Output = Page<TrashListItem>;
    const META: ReadMeta = ReadMeta {
        name: "trash_list",
        struct_name: "TrashList",
        title: "List the trash",
        description: "Lists the trash items you may restore, newest first, 50 per page: leaves \
                      with their subtree and assets, filtered by kind, site group and a text in \
                      their titles or filename.",
        needs: &[
            Permission::Leaf(LeafAction::Delete),
            Permission::Capability(Capability::AssetsDelete),
        ],
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<TrashListItem>, Error> {
        let principal = cx.principal();
        let summary = cx.access().summary(principal).await;
        let deletes_leaves = summary
            .sites
            .iter()
            .any(|site| site.leaf_actions.contains(&LeafAction::Delete));
        let deletes_assets = cx
            .access()
            .capability(principal, Capability::AssetsDelete, None)
            .await
            .is_ok();
        if !deletes_leaves && !deletes_assets {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "The principal may restore nothing from the trash.",
                ErrorData::PermissionDenied {
                    permission: Some(LeafAction::Delete.as_str().to_owned()),
                    site: None,
                    reason: None,
                },
            ));
        }
        if self.page == Some(0) {
            return Err(Error::invalid_input(
                "/page",
                "range",
                "The page starts at 1.",
            ));
        }
        let page = self.page.unwrap_or(1);
        let q = self.q.as_deref().map(str::to_lowercase);
        let wants = |kind: TrashKind| self.kind.is_none_or(|wanted| wanted == kind);

        // Leaf items by site group, from the principal's assignments: a group where it may delete
        // every leaf on every site needs no check per item, and one where it may delete none is
        // left out; only the others are checked item by item.
        let mut groups = Vec::new();
        let mut checked = Vec::new();
        if deletes_leaves && wants(TrashKind::Leaf) {
            for group in cx.sites().groups() {
                let handle = group.handle();
                if self
                    .site_group
                    .as_deref()
                    .is_some_and(|wanted| wanted != handle)
                {
                    continue;
                }
                match cx
                    .access()
                    .group_reach(principal, LeafAction::Delete, handle)
                    .await?
                {
                    Reach::All => groups.push(handle.to_owned()),
                    Reach::Some => {
                        groups.push(handle.to_owned());
                        checked.push(handle.to_owned());
                    }
                    Reach::Nothing => {}
                }
            }
        }
        let listing = store::Listing {
            assets: deletes_assets && wants(TrashKind::Asset) && self.site_group.is_none(),
            leaf_groups: &groups,
            q: q.as_deref(),
        };
        let exec = cx.reader().exec();
        let skip = u64::from(page - 1) * u64::from(PER_PAGE);
        let (items, total) = if checked.is_empty() {
            (
                listing
                    .items_on(&exec, skip, Some(u64::from(PER_PAGE)))
                    .await?,
                listing.count_on(&exec).await?,
            )
        } else {
            let mut allowed = Vec::new();
            for item in listing.items_on(&exec, 0, None).await? {
                let needs_check = item.kind == TrashKind::Leaf
                    && item
                        .site_group
                        .as_ref()
                        .is_some_and(|group| checked.contains(group));
                if !needs_check || may_restore(cx, &item).await? {
                    allowed.push(item);
                }
            }
            let total = allowed.len() as u64;
            let skip = usize::try_from(skip).unwrap_or(usize::MAX);
            (
                allowed
                    .into_iter()
                    .skip(skip)
                    .take(PER_PAGE as usize)
                    .collect(),
                total,
            )
        };
        Ok(Page {
            items: listed(cx, items).await?,
            total,
            page,
            per_page: PER_PAGE,
        })
    }
}

/// Whether the principal could restore the leaf item: `delete` on every leaf that carries its
/// mark, on every site where that leaf has a document.
async fn may_restore(cx: &ReadCx<'_>, item: &TrashItem) -> Result<bool, Error> {
    let Ok(leaf) = LeafId::from_uuid(item.id) else {
        return Ok(false);
    };
    match cx.access().subtree_delete(cx.principal(), leaf).await {
        Ok(()) => Ok(true),
        Err(error) if error.kind == ErrorKind::PermissionDenied => Ok(false),
        Err(error) => Err(error),
    }
}

/// The list form of a page of items, with whether each one's parent blocks a restore: one read of
/// the parents' trash marks, and the labels of the parents that are in the trash.
async fn listed(cx: &ReadCx<'_>, items: Vec<TrashItem>) -> Result<Vec<TrashListItem>, Error> {
    let parents: Vec<LeafId> = items
        .iter()
        .filter(|item| item.kind == TrashKind::Leaf)
        .filter_map(|item| item.parent)
        .collect();
    let trashed: HashSet<LeafId> = crate::storage::trash_marks(&mut cx.reader().exec(), &parents)
        .await?
        .into_iter()
        .filter_map(|(leaf, mark)| mark.map(|_| leaf))
        .collect();
    let mut listed = Vec::with_capacity(items.len());
    for item in items {
        let mut blocked_by = None;
        if item.kind == TrashKind::Leaf
            && let Some(parent) = item.parent
            && trashed.contains(&parent)
        {
            let rows = cx.storage().localizations(parent).await?;
            let (label, _) = super::labels(&rows);
            blocked_by = Some(TrashBlockedBy { parent, label });
        }
        listed.push(TrashListItem {
            id: item.id,
            kind: item.kind,
            label: item.label,
            titles: item.titles,
            content_type: item.content_type,
            site_group: item.site_group,
            child_count: item.child_count,
            trashed_by: item.by,
            trashed_at: item.trashed_at,
            purge_at: item.purge_at,
            restorable: blocked_by.is_none(),
            blocked_by,
        });
    }
    Ok(listed)
}
