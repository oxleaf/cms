//! The read `redirect_list`: one page of a site's redirects.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{Redirect, RedirectOrigin, RedirectTarget, store};
use crate::action::{Error, Handle, Permission, Read, ReadCx, ReadMeta};
use crate::auth::Capability;
use crate::id::LeafId;
use crate::query::Page;
use crate::storage::LocalizationState;

/// The redirects of a page of `redirect_list`.
const PER_PAGE: u32 = 50;

/// The input of `redirect_list`: one page of a site's redirects, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RedirectList {
    /// The site.
    pub site: Handle,
    /// Keeps the redirects whose `from`, target URL, or target leaf's title or path contains this
    /// text, compared without case.
    #[serde(default)]
    pub q: Option<String>,
    /// Keeps the redirects of this origin.
    #[serde(default)]
    pub origin: Option<RedirectOrigin>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
}

/// One redirect of `redirect_list`: the redirect and, for a leaf target, the leaf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct RedirectListItem {
    /// The redirect; its members are flattened into this object.
    #[serde(flatten)]
    pub redirect: Redirect,
    /// The target leaf; `null` for a URL target.
    pub leaf: Option<RedirectLeaf>,
}

/// The target leaf of a redirect in `redirect_list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct RedirectLeaf {
    /// The identifier of the target leaf.
    pub id: LeafId,
    /// The working draft's title on the redirect's site; `null` for a leaf in the trash or without
    /// a localization there.
    pub title: Option<String>,
    /// The current path on the redirect's site; `null` when `title` is.
    pub path: Option<String>,
    /// Whether the target leaf is in the trash.
    pub in_trash: bool,
}

/// `redirect_list`: needs `redirects.view` on the site.
impl Read for RedirectList {
    type Output = Page<RedirectListItem>;
    const META: ReadMeta = ReadMeta {
        name: "redirect_list",
        struct_name: "RedirectList",
        title: "List redirects",
        description: "Lists the redirects of a site newest first, 50 per page, filtered by origin \
                      and by a text in the path, the target URL or the target leaf's title or \
                      path. Needs the capability redirects.view on the site.",
        needs: &[Permission::Capability(Capability::RedirectsView)],
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<RedirectListItem>, Error> {
        if cx.sites().site(&self.site).is_none() {
            return Err(Error::not_found("site", self.site.as_str()));
        }
        cx.access()
            .capability(cx.principal(), Capability::RedirectsView, Some(&self.site))
            .await?;
        if self.page == Some(0) {
            return Err(Error::invalid_input(
                "/page",
                "range",
                "The page starts at 1.",
            ));
        }
        let page = self.page.unwrap_or(1);
        let redirects = store::of_site(&cx.reader().exec(), &self.site).await?;
        let mut leaves: HashMap<LeafId, RedirectLeaf> = HashMap::new();
        for redirect in &redirects {
            if let RedirectTarget::Leaf(leaf) = redirect.to
                && !leaves.contains_key(&leaf)
            {
                let summary = cx.storage().head(leaf, &self.site).await?;
                leaves.insert(leaf, leaf_of(leaf, summary));
            }
        }
        let q = self.q.as_deref().map(str::to_lowercase);
        let items: Vec<RedirectListItem> = redirects
            .into_iter()
            .filter(|redirect| self.origin.is_none_or(|origin| redirect.origin == origin))
            .map(|redirect| {
                let leaf = match redirect.to {
                    RedirectTarget::Leaf(leaf) => leaves.get(&leaf).cloned(),
                    RedirectTarget::Url(_) => None,
                };
                RedirectListItem { redirect, leaf }
            })
            .filter(|item| q.as_deref().is_none_or(|q| matches(item, q)))
            .collect();
        let total = items.len() as u64;
        let skip = usize::try_from(u64::from(page - 1) * u64::from(PER_PAGE)).unwrap_or(usize::MAX);
        Ok(Page {
            items: items
                .into_iter()
                .skip(skip)
                .take(PER_PAGE as usize)
                .collect(),
            total,
            page,
            per_page: PER_PAGE,
        })
    }
}

/// The leaf of a leaf target as the list shows it on the site.
fn leaf_of(id: LeafId, summary: Option<crate::storage::LeafSummary>) -> RedirectLeaf {
    let Some(summary) = summary else {
        return RedirectLeaf {
            id,
            title: None,
            path: None,
            in_trash: false,
        };
    };
    let in_trash = summary.trashed_in.is_some();
    let shown = !in_trash && summary.state != LocalizationState::Absent;
    RedirectLeaf {
        id,
        title: shown.then(|| summary.title.clone()),
        path: summary.path.filter(|_| shown),
        in_trash,
    }
}

/// Whether `from`, the target URL, or the leaf's title or path contains `q` (lower case), compared
/// without case.
fn matches(item: &RedirectListItem, q: &str) -> bool {
    let contains = |text: &str| text.to_lowercase().contains(q);
    let url = match &item.redirect.to {
        RedirectTarget::Url(url) => contains(url),
        RedirectTarget::Leaf(_) => false,
    };
    let leaf = item.leaf.as_ref().is_some_and(|leaf| {
        leaf.title.as_deref().is_some_and(contains) || leaf.path.as_deref().is_some_and(contains)
    });
    contains(&item.redirect.from) || url || leaf
}
