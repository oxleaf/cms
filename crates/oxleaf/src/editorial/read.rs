//! The reads of leaves: `leaf_get` (one leaf on one site with its document and lifecycle),
//! `tree_list` (one level of a site group's tree, or the search of a tree panel) and
//! `leaf_usages` (where a leaf and its subtree are referenced).
//!
//! They read committed state through the storage contract and ask `Access` for every permission.
//! A target that does not exist, or is in the trash, is `NotFound`; one the principal may not view
//! is `PermissionDenied`; list rows the principal may not view are left out without a trace, and
//! totals count only the rows the principal may view. They show working drafts, except
//! `leaf_get` with `variant: "live"`.

use std::collections::HashSet;

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use super::Status;
use super::lifecycle::{self, DraftInfo, Lifecycle, LiveInfo, ScheduleInfo};
use super::refs::{self, KnownTargets};
use super::schedule::store::{self, Schedule};
use crate::action::{
    Error, ErrorData, ErrorKind, Handle, Permission, Principal, Read, ReadCx, ReadMeta,
};
use crate::auth::{Access, LeafAction, ViewFilter};
use crate::id::{AssetId, LeafId};
use crate::query::{Load, OrderBy, OrderKey, Page, QuerySpec, ReadScope, SystemKey, TreeSet};
use crate::schema::{ExcludedBranch, Fields, PanelKind, PanelRoot, Problem, RefTarget};
use crate::search::{LeafSearch, MatchTier};
use crate::site::follow::FollowState;
use crate::site::tree::{self, TreeRoot};
use crate::site::{LocalizationState, Site};
use crate::storage::{
    LeafSummary as Stored, ParentRef, StorageRead, Usage, UsageList, UsageQuery, UsageTarget,
    Variant, Version,
};

/// What the reads of a leaf need to be listed and to run: `view` somewhere.
pub(super) const VIEW: &[Permission] = &[Permission::Leaf(LeafAction::View)];

/// The page size of `tree_list` when the input leaves it out.
const TREE_PER_PAGE: u32 = 100;

/// The largest page size `tree_list` takes.
const MAX_TREE_PER_PAGE: u32 = 200;

/// How many search hits the search of a tree panel reads per statement.
const SEARCH_BATCH: u32 = 200;

/// Which document of a localization `leaf_get` returns: `Draft`, the working draft, or `Live`,
/// the live version. Wire form: `draft`, `live`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum LeafVariant {
    /// `draft`: the working draft; the default.
    #[default]
    Draft,
    /// `live`: the live version.
    Live,
}

/// The input of `leaf_get`: one leaf on one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeafGet {
    /// The leaf to read.
    pub leaf: LeafId,
    /// The handle of the site to read the leaf on.
    pub site: Handle,
    /// `draft` (the default) returns the working draft, `live` the live version.
    #[serde(default)]
    pub variant: LeafVariant,
}

/// The input of `tree_list`: one level of a site's tree, or the search of a tree panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeList {
    /// The handle of the site whose tree to list.
    pub site: Handle,
    /// The leaf whose children to list. Without it the top of the tree is listed.
    #[serde(default)]
    pub parent: Option<LeafId>,
    /// Without `parent`: `routable` (the default) lists the home leaf, `data` the leaves directly
    /// under `/_data`. Not together with `parent`.
    #[serde(default)]
    pub root: Option<TreeRoot>,
    /// A tree panel's handle: its root and exclusions apply. Without `parent` the item is the
    /// panel's root leaf.
    #[serde(default)]
    pub panel: Option<Handle>,
    /// Searches the titles of the leaves `panel` includes; the matches come with their ancestors
    /// up to the panel's root. Needs `panel`, not together with `parent`.
    #[serde(default)]
    pub q: Option<String>,
    /// With `q`: leaves out the leaves a move of this leaf can never take as its parent: the leaf
    /// itself, its descendants, and leaves without a document on a site where it has one (the
    /// move dialog's parent search; a search runs on one site, so the client cannot tell).
    #[serde(default)]
    pub move_of: Option<LeafId>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
    /// 100 when absent; at most 200.
    #[serde(default)]
    #[schemars(range(min = 1, max = 200))]
    pub per_page: Option<u32>,
}

/// The input of `leaf_usages`: one leaf, with its subtree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeafUsages {
    /// The leaf whose usages to list; the usages of its subtree count too.
    pub leaf: LeafId,
}

/// A leaf on a site as a list row: what `tree_list` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LeafSummary {
    /// The leaf's identifier.
    pub leaf: LeafId,
    /// The handle of the site the row is about.
    pub site: String,
    /// The handle of the leaf's site group.
    pub site_group: String,
    /// The handle of the leaf's content type.
    pub content_type: String,
    /// The parent leaf; `null` under one of the two roots.
    pub parent: Option<LeafId>,
    /// The working draft's title on `site`; without a document there, the title on the first site
    /// of the group where the leaf has one. `""` when empty.
    pub title: String,
    /// The site the title comes from.
    pub title_site: String,
    /// The current slug; `null` without a document on this site.
    pub slug: Option<String>,
    /// The current path; `null` without a document on this site.
    pub path: Option<String>,
    /// The absolute URL of a routable leaf that is enabled on the site, else `null`.
    pub url: Option<String>,
    /// The status of the leaf on the site.
    pub status: Status,
    /// A scheduled publish.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub publish_at: Option<Timestamp>,
    /// A scheduled unpublish.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub unpublish_at: Option<Timestamp>,
    /// The leaf has a child the reader may view.
    pub has_children: bool,
    /// With `panel` only: the other panel the row's children belong to, when the row is an
    /// excluded branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children_panel: Option<String>,
    /// With `q` only: `true` for a match, `false` for an ancestor listed to show the way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched: Option<bool>,
    /// When the working draft was last written; `null` without a document on this site.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub updated_at: Option<Timestamp>,
}

/// One leaf on one site with its document and lifecycle: what `leaf_get` returns.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct LeafDetail {
    /// The leaf's identifier.
    pub leaf: LeafId,
    /// The handle of the site the leaf is read on.
    pub site: String,
    /// The handle of the leaf's site group.
    pub site_group: String,
    /// The handle of the leaf's content type.
    pub content_type: String,
    /// The parent leaf; `null` under one of the two roots.
    pub parent: Option<LeafId>,
    /// The working draft's title on `site`; without a document there, the title on the first site
    /// of the group where the leaf has one.
    pub title: String,
    /// The site the title comes from.
    pub title_site: String,
    /// The working draft's slug; `null` without a document on this site.
    pub slug: Option<String>,
    /// The parent's literal route that this leaf takes precedence over at the draft slug.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_clash: Option<String>,
    /// The localization's current path; `null` without a document on this site.
    pub path: Option<String>,
    /// The absolute URL of a routable leaf that is enabled on the site, else `null`.
    pub url: Option<String>,
    /// The status of the leaf on the site.
    pub status: Status,
    /// A scheduled publish.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub publish_at: Option<Timestamp>,
    /// A scheduled unpublish.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub unpublish_at: Option<Timestamp>,
    /// The leaf has a child the reader may view.
    pub has_children: bool,
    /// When the working draft was last written; `null` without a document on this site.
    #[serde(serialize_with = "crate::time::serialize_option")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub updated_at: Option<Timestamp>,
    /// Which document `fields` holds: the working draft or the live version.
    pub variant: LeafVariant,
    /// The read form of the document: exactly the fields of the content type, defaults filled.
    /// `null` without a document on this site, or for `live` without a live version.
    pub fields: Option<Fields>,
    /// The leaf is switched on for the site and no ancestor is switched off there.
    pub enabled: bool,
    /// The working draft's version, whichever variant was asked; pass it as `base_version`.
    pub version: Option<Version>,
    /// The working draft; `null` without a document on this site.
    pub draft: Option<DraftInfo>,
    /// The live version; `null` without one.
    pub live: Option<LiveInfo>,
    /// The pending schedule; `null` when nothing is scheduled.
    pub schedule: Option<ScheduleInfo>,
    /// One entry per site of the leaf's group, in group order.
    pub localizations: Vec<LeafLocalization>,
    /// Only on a site that follows another site: how the working draft stands beside the
    /// followed site's (the paths that differ, and the texts that are still the followed site's
    /// text). `null` for `live`, without a document on either site, and when the reader may not
    /// view the leaf on the followed site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<Option<FollowState>>,
    /// The problems of both tiers in the working draft: what a publish would meet. `[]` for
    /// `live` and without a document.
    pub problems: Vec<Problem>,
    /// The leaf actions the reader holds on this leaf on this site.
    pub can: Vec<LeafAction>,
}

/// One site of a leaf's group in `leaf_get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LeafLocalization {
    /// The site's handle.
    pub site: String,
    /// The localization's state on the site: `absent`, `enabled` or `disabled`.
    pub state: LocalizationState,
    /// The current slug; `null` when absent.
    pub slug: Option<String>,
    /// `null` when absent.
    pub path: Option<String>,
    /// `null` when absent or for a non-routable leaf.
    pub url: Option<String>,
    /// On a localization disabled through an ancestor: that ancestor.
    pub disabled_via: Option<LeafId>,
    /// The status of the leaf on the site.
    pub status: Status,
}

/// What `leaf_usages` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UsageItems {
    /// The usages in leaves the reader may view, sources under `/_data` first, then by title.
    pub items: Vec<UsageRow>,
    /// Every usage of the leaf and its subtree.
    pub total: u64,
}

/// One usage: a referencing leaf on the site of the referencing document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UsageRow {
    /// The referencing leaf.
    pub leaf: LeafId,
    /// The handle of the site of the referencing document.
    pub site: String,
    /// The handle of the referencing leaf's site group.
    pub site_group: String,
    /// The handle of the referencing leaf's content type.
    pub content_type: String,
    /// The referencing leaf's title on the site.
    pub title: String,
    /// The referencing leaf's current path on the site; `null` without one.
    pub path: Option<String>,
    /// The status of the referencing leaf on the site.
    pub status: Status,
    /// Each field that refers to the leaf or a leaf of its subtree, once per target.
    pub paths: Vec<UsageRef>,
}

/// One reference of a usage: where, to what, and in which variants.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UsageRef {
    /// The path of the field that holds the reference.
    pub field_path: String,
    /// The schema path of `field_path`: block identifiers replaced by their block type handles,
    /// list item identifiers removed. The admin labels the path by it without the document.
    pub schema_path: String,
    /// The leaf or asset the reference points to.
    pub target: TargetRef,
    /// Whether the working draft holds the reference.
    pub in_draft: bool,
    /// Whether the live version holds the reference.
    pub in_live: bool,
}

/// The target of a reference: `{ "kind": "leaf", "id": … }` or `{ "kind": "asset", "id": … }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TargetRef {
    /// A leaf; wire form `{ "kind": "leaf", "id": … }`.
    Leaf {
        /// The leaf's identifier.
        id: LeafId,
    },
    /// An asset; wire form `{ "kind": "asset", "id": … }`.
    Asset {
        /// The asset's identifier.
        id: AssetId,
    },
}

/// `leaf_get`: `view` on the leaf on the site.
impl Read for LeafGet {
    type Output = LeafDetail;
    const META: ReadMeta = ReadMeta {
        name: "leaf_get",
        struct_name: "LeafGet",
        title: "Get a leaf",
        description: "Returns one leaf on one site: its working draft as fields (or, with \
                      variant live, its live version), its slug, path and URL, its status and \
                      version, its state on every site of its group, the problems a publish \
                      would meet, and the leaf actions you hold on it. Pass the version as \
                      base_version when you write.",
        needs: VIEW,
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<LeafDetail, Error> {
        let site = site_of(cx, &self.site)?;
        let storage = cx.storage();
        let head = storage
            .head(self.leaf, site.handle())
            .await?
            .filter(|head| head.trashed_in.is_none())
            .ok_or_else(|| Error::not_found("leaf", self.leaf.to_string()))?;
        let principal = cx.principal();
        cx.access()
            .leaf(principal, LeafAction::View, self.leaf, site.handle())
            .await?;

        let schema = cx.schema();
        let draft = storage
            .load(self.leaf, site.handle(), Variant::Draft)
            .await?;
        let stored_fields = match self.variant {
            LeafVariant::Draft => draft.as_ref().map(|draft| draft.document.fields.clone()),
            LeafVariant::Live => live_fields(storage, &head).await?,
        };
        let fields =
            stored_fields.map(|stored| schema.read(&head.content_type, &stored).unwrap_or(stored));
        let problems = match (self.variant, &draft) {
            (LeafVariant::Draft, Some(draft)) => {
                problems_of(
                    cx,
                    site.handle(),
                    &head.content_type,
                    &draft.document.fields,
                )
                .await?
            }
            _ => Vec::new(),
        };
        let stored_localizations = storage.localizations(self.leaf).await?;
        let localizations =
            crate::site::derive_localizations(storage, cx.sites(), schema, &stored_localizations)
                .await?
                .into_iter()
                .zip(&stored_localizations)
                .map(|(info, stored)| LeafLocalization {
                    site: info.site,
                    state: info.state,
                    slug: info.slug,
                    path: info.path,
                    url: info.url,
                    disabled_via: info.disabled_via,
                    status: stored.status,
                })
                .collect();
        let visible = Visible::of(cx, site.handle()).await?;
        let has_children = visible.has_children(cx, site.handle(), &[&head]).await?[0];
        let can = cx
            .access()
            .leaf_actions(principal, self.leaf, site.handle())
            .await?;
        let follows = match site.follows() {
            None => None,
            Some(followed) => Some(match self.variant {
                LeafVariant::Live => None,
                LeafVariant::Draft => {
                    let may_view = cx
                        .access()
                        .leaf_actions(principal, self.leaf, followed)
                        .await?
                        .contains(&LeafAction::View);
                    if may_view {
                        crate::site::follow::state_of(
                            storage,
                            schema,
                            cx.sites(),
                            self.leaf,
                            site.handle(),
                        )
                        .await?
                    } else {
                        None
                    }
                }
            }),
        };
        let schedule = schedule_of(cx, self.leaf, site.handle()).await?;
        let lifecycle = Lifecycle::of(&head, schedule.as_ref());
        let mut summary = row(cx, site, &head, has_children);
        with_schedule(&mut summary, schedule.as_ref());
        let route_clash = match &draft {
            Some(draft)
                if schema
                    .content_type(&head.content_type)
                    .is_some_and(|def| def.routable) =>
            {
                crate::delivery::route_clash(cx, site, summary.parent, &draft.document.slug).await?
            }
            _ => None,
        };
        Ok(LeafDetail {
            leaf: summary.leaf,
            site: summary.site,
            site_group: summary.site_group,
            content_type: summary.content_type,
            parent: summary.parent,
            title: summary.title,
            title_site: summary.title_site,
            slug: draft.map(|draft| draft.document.slug),
            route_clash,
            path: summary.path,
            url: summary.url,
            status: summary.status,
            publish_at: summary.publish_at,
            unpublish_at: summary.unpublish_at,
            has_children,
            updated_at: summary.updated_at,
            variant: self.variant,
            fields,
            enabled: lifecycle::enabled(&head),
            version: lifecycle.as_ref().map(|lifecycle| lifecycle.version),
            draft: lifecycle.as_ref().map(|lifecycle| lifecycle.draft.clone()),
            live: lifecycle.as_ref().and_then(|lifecycle| lifecycle.live),
            schedule: lifecycle.and_then(|lifecycle| lifecycle.schedule),
            localizations,
            follows,
            problems,
            can,
        })
    }
}

/// `tree_list`: the rows the reader may view.
impl Read for TreeList {
    type Output = Page<LeafSummary>;
    const META: ReadMeta = ReadMeta {
        name: "tree_list",
        struct_name: "TreeList",
        title: "List a tree level",
        description: "Lists one level of a site's tree in sibling order, 100 per page by \
                      default: the children of parent, or without parent the home leaf (root \
                      routable, the default) or the leaves under /_data (root data). With panel \
                      a tree panel's root and exclusions apply; with panel and q, the panel's \
                      leaves whose title matches q, with their ancestors.",
        needs: VIEW,
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<LeafSummary>, Error> {
        let paging = Paging::of(self.page, self.per_page)?;
        if self.parent.is_some() && self.root.is_some() {
            return Err(Error::invalid_input(
                "/root",
                "format",
                "Give parent or root, not both.",
            ));
        }
        if self.q.is_some() {
            if self.panel.is_none() {
                return Err(Error::invalid_input(
                    "/panel",
                    "missing",
                    "A search of the tree (q) needs a panel.",
                ));
            }
            if self.parent.is_some() {
                return Err(Error::invalid_input(
                    "/parent",
                    "format",
                    "A search of the tree (q) covers the whole panel: leave parent out.",
                ));
            }
        }
        if self.move_of.is_some() && self.q.is_none() {
            return Err(Error::invalid_input(
                "/move_of",
                "format",
                "move_of narrows a search of the tree: give q as well.",
            ));
        }
        let site = site_of(cx, &self.site)?;
        let panel = match &self.panel {
            Some(handle) => Some(TreePanel::of(cx, site.site_group(), handle).await?),
            None => None,
        };
        let principal = cx.principal();
        if let Some(parent) = self.parent {
            cx.storage()
                .head(parent, site.handle())
                .await?
                .filter(|head| head.trashed_in.is_none())
                .ok_or_else(|| Error::not_found("leaf", parent.to_string()))?;
            cx.access()
                .leaf(principal, LeafAction::View, parent, site.handle())
                .await?;
        }
        let visible = Visible::of(cx, site.handle()).await?;
        if self.parent.is_none() && visible.filter == ViewFilter::Nothing {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "The principal may not view the leaves of the site {}.",
                    site.handle()
                ),
                ErrorData::PermissionDenied {
                    permission: Some(LeafAction::View.as_str().to_owned()),
                    site: Some(site.handle().to_owned()),
                    reason: None,
                },
            ));
        }
        let moved = match self.move_of {
            Some(leaf) => Some(MovedLeaf::of(cx, leaf).await?),
            None => None,
        };
        let listing = Listing {
            cx,
            site,
            visible: &visible,
            panel: panel.as_ref(),
            paging,
            moved: moved.as_ref(),
        };
        match (self.q.as_deref(), self.parent, &panel) {
            (Some(q), _, Some(panel)) => listing.search(panel, q).await,
            (None, Some(parent), _) => listing.children(parent).await,
            (None, None, Some(panel)) => listing.panel_root(panel).await,
            (_, _, _) => listing.top(self.root.unwrap_or(TreeRoot::Routable)).await,
        }
    }
}

/// `leaf_usages`: `view` on the leaf on any site of its group.
impl Read for LeafUsages {
    type Output = UsageItems;
    const META: ReadMeta = ReadMeta {
        name: "leaf_usages",
        struct_name: "LeafUsages",
        title: "List the usages of a leaf",
        description: "Lists where a leaf and its subtree are referenced from working drafts and \
                      live versions outside the subtree: one row per referencing leaf and site, \
                      with the field paths. total counts every usage; the rows are the ones in \
                      leaves you may view.",
        needs: VIEW,
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<UsageItems, Error> {
        let storage = cx.storage();
        let stored = storage.localizations(self.leaf).await?;
        if stored.is_empty() || stored.iter().any(|row| row.trashed_in.is_some()) {
            return Err(Error::not_found("leaf", self.leaf.to_string()));
        }
        let principal = cx.principal();
        cx.access()
            .leaf_anywhere(principal, LeafAction::View, self.leaf)
            .await?;
        let usages = visible_usages(storage, cx.access(), principal, self.leaf, None).await?;
        Ok(UsageItems {
            items: usages.items.iter().map(usage_row).collect(),
            total: usages.total,
        })
    }
}

/// The usages of a leaf and its subtree as a principal sees them: what `leaf_usages` lists, and
/// what the `InUse` error of `DeleteLeaf` and `leaf_delete_check` carry. The usages come from
/// working drafts and live versions of leaves outside the subtree and outside the trash; the items
/// are the ones in leaves the principal may view, in storage's order, at most `limit`; `total`
/// counts every usage, the ones it may not view included.
///
/// # Errors
///
/// The storage errors of the reads.
pub(crate) async fn visible_usages(
    storage: &dyn StorageRead,
    access: &Access,
    principal: &Principal,
    leaf: LeafId,
    limit: Option<u32>,
) -> Result<UsageList, Error> {
    let usages = storage
        .usages(&UsageQuery {
            target: UsageTarget::LeafSubtree(leaf),
            limit: None,
        })
        .await?;
    let pairs: Vec<(LeafId, &str)> = usages
        .items
        .iter()
        .map(|usage| (usage.source.id, usage.source.site.as_str()))
        .collect();
    let allowed = access
        .allowed_each(principal, LeafAction::View, &pairs)
        .await?;
    let shown = limit.map_or(usize::MAX, |limit| {
        usize::try_from(limit).unwrap_or(usize::MAX)
    });
    let items = usages
        .items
        .iter()
        .zip(allowed)
        .filter(|(_, allowed)| *allowed)
        .map(|(usage, _)| usage.clone())
        .take(shown)
        .collect();
    Ok(UsageList {
        total: usages.total,
        items,
    })
}

/// The registered site with this handle.
pub(super) fn site_of<'a>(cx: &'a ReadCx<'_>, handle: &Handle) -> Result<&'a Site, Error> {
    cx.sites()
        .site(handle)
        .ok_or_else(|| Error::not_found("site", handle.as_str()))
}

/// The stored live version's fields: the live document, or, for a localization that is not
/// enabled, the revision the live pointer marks, which holds the same content.
async fn live_fields(storage: &dyn StorageRead, head: &Stored) -> Result<Option<Fields>, Error> {
    if !head.has_live {
        return Ok(None);
    }
    if let Some(live) = storage.load(head.id, &head.site, Variant::Live).await? {
        return Ok(Some(live.document.fields));
    }
    let Some(number) = head.live_revision else {
        return Ok(None);
    };
    Ok(storage
        .revision(head.id, &head.site, number)
        .await?
        .map(|revision| revision.document.fields))
}

/// The problems of both tiers in a stored working draft, with its leaf references looked up in
/// the site's group. A content type the schema no longer knows has none.
async fn problems_of(
    cx: &ReadCx<'_>,
    site: &str,
    content_type: &str,
    fields: &Fields,
) -> Result<Vec<Problem>, Error> {
    let schema = cx.schema();
    let Ok(references) = schema.references(content_type, fields) else {
        return Ok(Vec::new());
    };
    let known = KnownTargets::load(cx.storage(), site, &references)
        .await?
        .with_assets(&cx.reader().exec(), &references)
        .await?;
    known
        .problems(
            &mut cx.reader().exec(),
            site,
            content_type,
            fields,
            &references,
        )
        .await
}

/// A stored summary as a list row.
pub(super) fn row(
    cx: &ReadCx<'_>,
    site: &Site,
    stored: &Stored,
    has_children: bool,
) -> LeafSummary {
    let routable = cx
        .schema()
        .content_type(&stored.content_type)
        .is_some_and(|def| def.routable);
    let url = match &stored.path {
        Some(path) if lifecycle::enabled(stored) => tree::url_of(site, routable, path),
        _ => None,
    };
    LeafSummary {
        leaf: stored.id,
        site: stored.site.clone(),
        site_group: stored.site_group.clone(),
        content_type: stored.content_type.clone(),
        parent: match stored.parent {
            ParentRef::Leaf(parent) => Some(parent),
            ParentRef::SiteRoot | ParentRef::DataRoot => None,
        },
        title: stored.title.clone(),
        title_site: stored.title_site.clone(),
        slug: stored.slug.clone(),
        path: stored.path.clone(),
        url,
        status: stored.status,
        publish_at: None,
        unpublish_at: None,
        has_children,
        children_panel: None,
        matched: None,
        updated_at: stored.draft_updated_at,
    }
}

/// The schedule of `leaf` on `site`, if it has one.
///
/// # Errors
///
/// The errors of the read.
async fn schedule_of(cx: &ReadCx<'_>, leaf: LeafId, site: &str) -> Result<Option<Schedule>, Error> {
    Ok(store::of_many(&cx.reader().exec(), &[(leaf, site)])
        .await?
        .remove(&(leaf, site.to_owned())))
}

/// Sets the scheduled times of a row from its schedule.
fn with_schedule(row: &mut LeafSummary, schedule: Option<&Schedule>) {
    row.publish_at = schedule.and_then(|schedule| schedule.publish_at);
    row.unpublish_at = schedule.and_then(|schedule| schedule.unpublish_at);
}

/// Sets the scheduled times of list rows from their schedules, read in one batch.
///
/// # Errors
///
/// The errors of the read.
pub(super) async fn with_schedules<'r>(
    cx: &ReadCx<'_>,
    rows: impl IntoIterator<Item = &'r mut LeafSummary>,
) -> Result<(), Error> {
    let mut rows: Vec<&mut LeafSummary> = rows.into_iter().collect();
    if rows.is_empty() {
        return Ok(());
    }
    let owned: Vec<(LeafId, String)> = rows
        .iter()
        .map(|row| (row.leaf, row.site.clone()))
        .collect();
    let keys: Vec<(LeafId, &str)> = owned
        .iter()
        .map(|(leaf, site)| (*leaf, site.as_str()))
        .collect();
    let schedules = store::of_many(&cx.reader().exec(), &keys).await?;
    for row in &mut rows {
        with_schedule(row, schedules.get(&(row.leaf, row.site.clone())));
    }
    Ok(())
}

/// A usage of the storage contract as a row of `leaf_usages`.
pub(super) fn usage_row(usage: &Usage) -> UsageRow {
    let source = &usage.source;
    UsageRow {
        leaf: source.id,
        site: source.site.clone(),
        site_group: source.site_group.clone(),
        content_type: source.content_type.clone(),
        title: source.title.clone(),
        path: source.path.clone(),
        status: source.status,
        paths: usage
            .paths
            .iter()
            .map(|path| UsageRef {
                field_path: path.field_path.clone(),
                schema_path: path.schema_path.clone(),
                target: match path.target {
                    RefTarget::Leaf(id) => TargetRef::Leaf { id },
                    RefTarget::Asset(id) => TargetRef::Asset { id },
                },
                in_draft: path.in_draft,
                in_live: path.in_live,
            })
            .collect(),
    }
}

/// `page` and `per_page` of a paged read of leaves, checked.
#[derive(Clone, Copy, Debug)]
pub(super) struct Paging {
    pub(super) page: u32,
    pub(super) per_page: u32,
}

impl Paging {
    /// The paging of `tree_list`: 100 per page by default, at most 200.
    fn of(page: Option<u32>, per_page: Option<u32>) -> Result<Paging, Error> {
        Paging::checked(page, per_page, TREE_PER_PAGE, MAX_TREE_PER_PAGE)
    }

    /// `page` from 1 (1 when absent) and `per_page` from 1 to `max` (`default` when absent).
    ///
    /// # Errors
    ///
    /// `InvalidInput` with the code `range` at `/page` or `/per_page`.
    pub(super) fn checked(
        page: Option<u32>,
        per_page: Option<u32>,
        default: u32,
        max: u32,
    ) -> Result<Paging, Error> {
        let page = page.unwrap_or(1);
        if page == 0 {
            return Err(Error::invalid_input(
                "/page",
                "range",
                "The page starts at 1.",
            ));
        }
        let per_page = per_page.unwrap_or(default);
        if per_page == 0 || per_page > max {
            return Err(Error::invalid_input(
                "/per_page",
                "range",
                format!("per_page is from 1 to {max}."),
            ));
        }
        Ok(Paging { page, per_page })
    }

    /// The rows before this page.
    pub(super) fn offset(self) -> u32 {
        (self.page - 1).saturating_mul(self.per_page)
    }

    /// The rows up to the end of this page.
    pub(super) fn end(self) -> u32 {
        self.page.saturating_mul(self.per_page)
    }

    pub(super) fn page<T>(self, items: Vec<T>, total: u64) -> Page<T> {
        Page {
            items,
            total,
            page: self.page,
            per_page: self.per_page,
        }
    }
}

/// A tree panel of the site's group, resolved on the committed tree.
#[derive(Clone, Debug)]
struct TreePanel {
    /// `None` when the panel's root path resolves to no leaf: the panel includes nothing.
    root: Option<LeafId>,
    excluded: Vec<ExcludedBranch>,
}

impl TreePanel {
    /// The tree panel `handle` of `group`: `NotFound` (`panel`) for an unknown handle,
    /// `InvalidInput` for a list or single panel.
    async fn of(cx: &ReadCx<'_>, group: &str, handle: &Handle) -> Result<TreePanel, Error> {
        let schema = cx.schema();
        let def = schema
            .panels(group)
            .iter()
            .find(|def| def.handle == handle.as_str())
            .ok_or_else(|| Error::not_found("panel", handle.as_str()))?;
        if def.kind != PanelKind::Tree {
            return Err(Error::invalid_input(
                "/panel",
                "enum",
                format!("The panel {handle} is not a tree panel."),
            ));
        }
        let paths = crate::site::panel_paths::load(&mut cx.reader().exec(), group).await?;
        let resolved = schema.resolve_panel(group, handle, &paths);
        Ok(match resolved {
            Some(resolved) => TreePanel {
                root: match resolved.root {
                    Some(PanelRoot::Leaf(root)) => Some(root),
                    Some(PanelRoot::Data) | None => None,
                },
                excluded: resolved.excluded,
            },
            None => TreePanel {
                root: None,
                excluded: Vec::new(),
            },
        })
    }

    fn is_excluded(&self, leaf: LeafId) -> bool {
        self.excluded.iter().any(|branch| branch.leaf == leaf)
    }

    /// The panel the children of `leaf` belong to, when `leaf` is an excluded branch.
    fn children_panel(&self, leaf: LeafId) -> Option<String> {
        self.excluded
            .iter()
            .find(|branch| branch.leaf == leaf)
            .and_then(|branch| branch.children_panel.clone())
    }

    /// Whether the panel includes the children of a leaf whose chain, from the top of the tree
    /// down to the leaf itself, is `chain`: the root is in the chain, and no leaf from the root
    /// down is excluded (an excluded leaf is included, its descendants are not).
    fn includes_children_of(&self, chain: &[LeafId]) -> bool {
        let Some(root) = self.root else {
            return false;
        };
        chain
            .iter()
            .position(|leaf| *leaf == root)
            .is_some_and(|at| !chain[at..].iter().any(|leaf| self.is_excluded(*leaf)))
    }
}

/// Which leaves of a site the reader may view: the view filter and the read scope that storage
/// applies inside its statements.
pub(super) struct Visible {
    pub(super) filter: ViewFilter,
    pub(super) scope: ReadScope,
}

impl Visible {
    pub(super) async fn of(cx: &ReadCx<'_>, site: &str) -> Result<Visible, Error> {
        let principal = cx.principal();
        Ok(Visible {
            filter: cx.access().view_filter(principal, site).await,
            scope: cx.access().committed_read_scope(principal, site).await?,
        })
    }

    /// For each stored leaf, whether it has a child on the site that the reader may view.
    pub(super) async fn has_children(
        &self,
        cx: &ReadCx<'_>,
        site: &str,
        leaves: &[&Stored],
    ) -> Result<Vec<bool>, Error> {
        let storage = cx.storage();
        match self.filter {
            ViewFilter::Nothing => Ok(vec![false; leaves.len()]),
            ViewFilter::All => {
                if leaves.iter().all(|leaf| leaf.child_count.is_some()) {
                    return Ok(leaves
                        .iter()
                        .map(|leaf| leaf.child_count.unwrap_or(0) > 0)
                        .collect());
                }
                let mut spec =
                    refs::summaries_of(site, leaves.iter().map(|leaf| leaf.id).collect());
                spec.child_count = true;
                let counted = storage.find(&spec).await?.summaries;
                Ok(leaves
                    .iter()
                    .map(|leaf| {
                        counted
                            .iter()
                            .find(|row| row.id == leaf.id)
                            .and_then(|row| row.child_count)
                            .is_some_and(|count| count > 0)
                    })
                    .collect())
            }
            ViewFilter::Panels(_) => {
                let mut found = Vec::with_capacity(leaves.len());
                for leaf in leaves {
                    let mut spec = level(site, ParentRef::Leaf(leaf.id), self.scope.clone());
                    spec.limit = Some(1);
                    found.push(!storage.find(&spec).await?.summaries.is_empty());
                }
                Ok(found)
            }
        }
    }
}

/// The working-draft summaries of the children of `parent` on `site` within `scope`,
/// placeholders included, in sibling order.
fn level(site: &str, parent: ParentRef, scope: ReadScope) -> QuerySpec {
    QuerySpec {
        site: Some(site.to_owned()),
        variant: Variant::Draft,
        include_absent: true,
        content_types: None,
        ids: None,
        tree: Some(TreeSet::ChildrenOf(parent)),
        scope,
        filters: Vec::new(),
        statuses: None,
        matching: None,
        order: vec![OrderKey {
            by: OrderBy::System(SystemKey::Position),
            descending: false,
        }],
        limit: None,
        offset: 0,
        load: Load::Summaries,
        child_count: false,
        values: Vec::new(),
    }
}

/// One `tree_list` read after its checks.
struct Listing<'a> {
    cx: &'a ReadCx<'a>,
    site: &'a Site,
    visible: &'a Visible,
    panel: Option<&'a TreePanel>,
    paging: Paging,
    /// The leaf a parent search is for (`move_of`).
    moved: Option<&'a MovedLeaf>,
}

/// The leaf of a parent search (`move_of`): it, and the sites where it has a document, which a new
/// parent must have a document on too.
struct MovedLeaf {
    leaf: LeafId,
    sites: Vec<String>,
}

impl MovedLeaf {
    /// The leaf with the sites of its documents; `not_found` for an unknown leaf or one in the
    /// trash.
    async fn of(cx: &ReadCx<'_>, leaf: LeafId) -> Result<MovedLeaf, Error> {
        let rows = cx.storage().localizations(leaf).await?;
        if rows.is_empty() || rows.iter().any(|row| row.trashed_in.is_some()) {
            return Err(Error::not_found("leaf", leaf.to_string()));
        }
        Ok(MovedLeaf {
            leaf,
            sites: rows
                .into_iter()
                .filter(|row| row.state != crate::storage::LocalizationState::Absent)
                .map(|row| row.site)
                .collect(),
        })
    }

    /// Whether a move of the leaf can take `candidate`, whose ancestors are `ancestors`, as its
    /// parent: not the leaf or a descendant, and a document wherever the leaf has one.
    async fn may_take(
        &self,
        storage: &dyn StorageRead,
        candidate: LeafId,
        ancestors: &[Stored],
    ) -> Result<bool, Error> {
        if candidate == self.leaf || ancestors.iter().any(|ancestor| ancestor.id == self.leaf) {
            return Ok(false);
        }
        let rows = storage.localizations(candidate).await?;
        Ok(self.sites.iter().all(|site| {
            rows.iter().any(|row| {
                &row.site == site && row.state != crate::storage::LocalizationState::Absent
            })
        }))
    }
}

impl Listing<'_> {
    /// The children of a leaf the reader may view, within the panel when there is one.
    async fn children(&self, parent: LeafId) -> Result<Page<LeafSummary>, Error> {
        if let Some(panel) = self.panel {
            let mut chain: Vec<LeafId> = self
                .cx
                .storage()
                .ancestors(parent, self.site.handle())
                .await?
                .iter()
                .map(|ancestor| ancestor.id)
                .collect();
            chain.push(parent);
            if !panel.includes_children_of(&chain) {
                return Ok(self.paging.page(Vec::new(), 0));
            }
        }
        self.paged(level(
            self.site.handle(),
            ParentRef::Leaf(parent),
            self.visible.scope.clone(),
        ))
        .await
    }

    /// The top of the tree: the home leaf, or the leaves directly under `/_data`.
    async fn top(&self, root: TreeRoot) -> Result<Page<LeafSummary>, Error> {
        self.paged(level(
            self.site.handle(),
            root.parent_ref(),
            self.visible.scope.clone(),
        ))
        .await
    }

    /// The panel's root leaf, when the reader may view it.
    async fn panel_root(&self, panel: &TreePanel) -> Result<Page<LeafSummary>, Error> {
        let Some(root) = panel.root else {
            return Ok(self.paging.page(Vec::new(), 0));
        };
        let mut spec = refs::summaries_of(self.site.handle(), vec![root]);
        spec.scope = self.visible.scope.clone();
        self.paged(spec).await
    }

    /// One page of the rows of `spec`, with its total.
    async fn paged(&self, mut spec: QuerySpec) -> Result<Page<LeafSummary>, Error> {
        let storage = self.cx.storage();
        let total = storage.count(&spec).await?;
        spec.limit = Some(self.paging.per_page);
        spec.offset = self.paging.offset();
        spec.child_count = self.visible.filter == ViewFilter::All;
        let rows = storage.find(&spec).await?.summaries;
        let items = self.rows(&rows, |_| None).await?;
        Ok(self.paging.page(items, total))
    }

    /// The rows of stored summaries, with `has_children`, `children_panel` with a panel, and
    /// `matched` as `matched` gives it.
    async fn rows(
        &self,
        stored: &[Stored],
        matched: impl Fn(LeafId) -> Option<bool>,
    ) -> Result<Vec<LeafSummary>, Error> {
        let refs: Vec<&Stored> = stored.iter().collect();
        let has_children = self
            .visible
            .has_children(self.cx, self.site.handle(), &refs)
            .await?;
        let mut rows: Vec<LeafSummary> = stored
            .iter()
            .zip(has_children)
            .map(|(stored, has_children)| {
                let mut row = row(self.cx, self.site, stored, has_children);
                row.children_panel = self.panel.and_then(|panel| panel.children_panel(stored.id));
                // An excluded branch has no children in this panel: without another panel that
                // lists them, its row has nothing to expand.
                if row.children_panel.is_none()
                    && self.panel.is_some_and(|panel| panel.is_excluded(stored.id))
                {
                    row.has_children = false;
                }
                row.matched = matched(stored.id);
                row
            })
            .collect();
        with_schedules(self.cx, rows.iter_mut()).await?;
        Ok(rows)
    }

    /// The leaves the panel includes whose title on the site matches `q`, with their ancestors up
    /// to the panel's root, in tree order. `total` counts the matches; a page holds its matches
    /// and the ancestors they need.
    async fn search(&self, panel: &TreePanel, q: &str) -> Result<Page<LeafSummary>, Error> {
        let storage = self.cx.storage();
        let site = self.site.handle();
        let Some(root) = panel.root else {
            return Ok(self.paging.page(Vec::new(), 0));
        };
        if crate::search::tokens(q).is_empty() {
            return Ok(self.paging.page(Vec::new(), 0));
        }
        let mut hits = Vec::new();
        let mut offset = 0;
        loop {
            let found = storage
                .search_leaves(&LeafSearch {
                    q: q.to_owned(),
                    sites: vec![site.to_owned()],
                    scope: self.visible.scope.clone(),
                    content_types: None,
                    include_absent: true,
                    limit: SEARCH_BATCH,
                    offset,
                })
                .await?;
            let read = u32::try_from(found.items.len()).unwrap_or(u32::MAX);
            hits.extend(
                found
                    .items
                    .into_iter()
                    .filter(|hit| hit.tier != MatchTier::Text)
                    .map(|hit| hit.leaf),
            );
            offset = offset.saturating_add(read);
            if read < SEARCH_BATCH || u64::from(offset) >= found.total {
                break;
            }
        }

        // Each match with its chain: the ancestors from the panel's root down to its parent.
        let mut matches: Vec<(Stored, Vec<Stored>)> = Vec::new();
        for hit in hits {
            let ancestors = if hit.id == root {
                Vec::new()
            } else {
                storage.ancestors(hit.id, site).await?
            };
            if let Some(moved) = self.moved
                && !moved.may_take(storage, hit.id, &ancestors).await?
            {
                continue;
            }
            let chain = if hit.id == root {
                Vec::new()
            } else {
                let Some(at) = ancestors.iter().position(|ancestor| ancestor.id == root) else {
                    continue;
                };
                ancestors.into_iter().skip(at).collect::<Vec<Stored>>()
            };
            if chain.iter().any(|ancestor| panel.is_excluded(ancestor.id)) {
                continue;
            }
            matches.push((hit, chain));
        }
        let key = |chain: &[Stored], leaf: &Stored| -> Vec<u32> {
            chain
                .iter()
                .map(|ancestor| ancestor.position)
                .chain(std::iter::once(leaf.position))
                .collect()
        };
        matches.sort_by_cached_key(|(leaf, chain)| key(chain, leaf));
        let total = u64::try_from(matches.len()).unwrap_or(u64::MAX);
        let matched: HashSet<LeafId> = matches.iter().map(|(leaf, _)| leaf.id).collect();
        let on_page: Vec<&(Stored, Vec<Stored>)> = matches
            .iter()
            .skip(usize::try_from(self.paging.offset()).unwrap_or(usize::MAX))
            .take(usize::try_from(self.paging.per_page).unwrap_or(usize::MAX))
            .collect();

        // The ancestors on the page that the reader may view.
        let ancestors: Vec<LeafId> = on_page
            .iter()
            .flat_map(|(_, chain)| chain.iter().map(|ancestor| ancestor.id))
            .filter(|id| !matched.contains(id))
            .collect();
        let viewable: HashSet<LeafId> = if ancestors.is_empty() {
            HashSet::new()
        } else {
            let mut spec = refs::summaries_of(site, ancestors);
            spec.scope = self.visible.scope.clone();
            storage
                .find(&spec)
                .await?
                .summaries
                .into_iter()
                .map(|summary| summary.id)
                .collect()
        };

        let mut listed: Vec<(Vec<u32>, Stored)> = Vec::new();
        let mut seen: HashSet<LeafId> = HashSet::new();
        for (leaf, chain) in on_page {
            for (at, ancestor) in chain.iter().enumerate() {
                if (matched.contains(&ancestor.id) || viewable.contains(&ancestor.id))
                    && seen.insert(ancestor.id)
                {
                    listed.push((key(&chain[..at], ancestor), ancestor.clone()));
                }
            }
            if seen.insert(leaf.id) {
                listed.push((key(chain, leaf), leaf.clone()));
            }
        }
        listed.sort_by(|a, b| a.0.cmp(&b.0));
        let stored: Vec<Stored> = listed.into_iter().map(|(_, stored)| stored).collect();
        let items = self
            .rows(&stored, |leaf| Some(matched.contains(&leaf)))
            .await?;
        Ok(self.paging.page(items, total))
    }
}
