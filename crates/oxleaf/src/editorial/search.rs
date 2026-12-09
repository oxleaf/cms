//! The search read `leaf_search`: leaves by title and indexed text, working drafts included, on one
//! site or on every site the reader may view; or, for a picker, every leaf of a site's group that
//! is not in the trash.
//!
//! A ranked read (a query with tokens and `sort: "relevance"`) runs storage's leaf search over all
//! its sites at once, so the tier, the time of the working draft and the place of the site rank the
//! hits in one statement. A read by title (a query without tokens, or `sort: "title"`) runs one
//! `LeafQuery` per site, ordered by title and then by position; over several sites it reads the
//! rows of each site up to the end of the page and merges them by title key, position and the
//! site's place in registry order. The reader's scope, the content types and the status are applied
//! inside the statements, so pages and totals are exact.

use serde::{Deserialize, Serialize};

use super::Status;
use super::read::{LeafSummary, Paging, VIEW, Visible, row, site_of, with_schedules};
use crate::action::{Error, ErrorData, ErrorKind, Handle, Read, ReadCx, ReadMeta};
use crate::auth::{LeafAction, ViewFilter};
use crate::query::{LeafQuery, Page, ReadScope, ScopeRule, SystemKey, TreeSet, leaves};
use crate::schema::Fields;
use crate::search::LeafSearch as SearchSpec;
use crate::site::Site;
use crate::storage::LeafSummary as Stored;

/// The page size of `leaf_search` when the input leaves it out.
const PER_PAGE: u32 = 20;

/// The largest page size `leaf_search` takes.
const MAX_PER_PAGE: u32 = 200;

/// The longest search text, in Unicode scalar values.
const MAX_QUERY_CHARS: usize = 200;

/// Which leaves `leaf_search` searches. Wire form: `accessible`, `picker`.
///
/// - `Accessible` (the default): the leaves the reader may view, with a document on the site: the
///   command palette and agents.
/// - `Picker`: every leaf of the site's group that is not in the trash, whatever panel includes it:
///   the relation and link pickers. A leaf without a document on the site is listed with `path`
///   `null`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum SearchScope {
    /// `accessible`: the leaves the reader may view, with a document on the site; the default.
    #[default]
    Accessible,
    /// `picker`: every leaf of the site's group that is not in the trash.
    Picker,
}

/// How `leaf_search` orders its items. Wire form: `relevance`, `title`.
///
/// - `Relevance` (the default): exact title, title prefix, every word in the title, a word in the
///   text; then the most recently updated working draft first. A query without words is ordered by
///   title.
/// - `Title`: by title, then by the leaf's position, whatever the query is.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum SearchSort {
    /// `relevance`: the best match first; the default.
    #[default]
    Relevance,
    /// `title`: by title, then by the leaf's position.
    Title,
}

/// The input of `leaf_search`: a text query over the titles and the indexed text of working drafts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeafSearch {
    /// Every word must match the start of a word of the title or of the indexed text. Empty (the
    /// default): every leaf of the scope, by title.
    #[serde(default)]
    #[schemars(length(max = 200))]
    pub q: String,
    /// The site to search. Without it, every site you may view. Needed with the picker scope.
    #[serde(default)]
    pub site: Option<Handle>,
    /// Only leaves of these content types.
    #[serde(default)]
    pub content_types: Option<Vec<Handle>>,
    /// Only leaves with this status on their site.
    #[serde(default)]
    pub status: Option<Status>,
    /// `accessible` (the default): the leaves you may view. `picker`: every leaf of the site's
    /// group that is not in the trash, as a reference shows it.
    #[serde(default)]
    pub scope: SearchScope,
    /// `relevance` (the default) or `title`.
    #[serde(default)]
    pub sort: SearchSort,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
    /// 20 when absent; at most 200.
    #[serde(default)]
    #[schemars(range(min = 1, max = 200))]
    pub per_page: Option<u32>,
}

/// `leaf_search`: `view` on the site for the accessible scope; reference access to the site's
/// group for the picker.
impl Read for LeafSearch {
    type Output = Page<LeafSummary>;
    const META: ReadMeta = ReadMeta {
        name: "leaf_search",
        struct_name: "LeafSearch",
        title: "Search leaves",
        description: "Finds leaves by title and indexed text, working drafts included: on site, \
                      or without site on every site you may view, once per site. Ranked by \
                      exact title, title prefix, title, then text, newest first; with sort title, \
                      or an empty q, ordered by title. scope picker lists every leaf of the \
                      site's group that is not in the trash, also where it has no document \
                      (path null). Filter with content_types and status; 20 per page by \
                      default, at most 200.",
        needs: VIEW,
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<LeafSummary>, Error> {
        let paging = Paging::checked(self.page, self.per_page, PER_PAGE, MAX_PER_PAGE)?;
        if self.q.chars().count() > MAX_QUERY_CHARS {
            return Err(Error::invalid_input(
                "/q",
                "range",
                format!("q holds at most {MAX_QUERY_CHARS} characters."),
            ));
        }
        let picker = self.scope == SearchScope::Picker;
        if picker && self.site.is_none() {
            return Err(Error::invalid_input(
                "/site",
                "missing",
                "leaf_search with scope picker needs the input field `site`.",
            ));
        }
        let searched = match &self.site {
            Some(handle) if picker => vec![picked(cx, handle).await?],
            Some(handle) => vec![viewable(cx, handle).await?],
            None => every_viewable_site(cx).await?,
        };
        let content_types = match &self.content_types {
            Some(types) => Some(known_content_types(cx, types)?),
            None => None,
        };
        if searched.is_empty() || content_types.as_ref().is_some_and(Vec::is_empty) {
            return Ok(paging.page(Vec::new(), 0));
        }

        let search = Search {
            cx,
            searched: &searched,
            q: &self.q,
            content_types: content_types.as_deref(),
            statuses: self.status.map(|status| vec![status]),
            include_absent: picker,
            paging,
        };
        let ranked =
            self.sort == SearchSort::Relevance && !crate::search::tokens(&self.q).is_empty();
        let (stored, total) = if ranked {
            search.ranked().await?
        } else {
            search.by_title().await?
        };
        let items = search.rows(&stored).await?;
        Ok(paging.page(items, total))
    }
}

/// One site a search reads, with what the reader may see there.
struct Searched<'a> {
    site: &'a Site,
    visible: Visible,
}

/// The site of the accessible scope: `NotFound` for an unknown site, `PermissionDenied` for one
/// the reader may view nothing on.
async fn viewable<'a>(cx: &'a ReadCx<'_>, handle: &Handle) -> Result<Searched<'a>, Error> {
    let site = site_of(cx, handle)?;
    let visible = Visible::of(cx, site.handle()).await?;
    if visible.filter == ViewFilter::Nothing {
        return Err(denied(
            format!(
                "The principal may not view the leaves of the site {}.",
                site.handle()
            ),
            site,
        ));
    }
    Ok(Searched { site, visible })
}

/// Every site the reader may view something on, in registry order.
async fn every_viewable_site<'a>(cx: &'a ReadCx<'_>) -> Result<Vec<Searched<'a>>, Error> {
    let mut searched = Vec::new();
    for site in cx.sites().sites() {
        let visible = Visible::of(cx, site.handle()).await?;
        if visible.filter != ViewFilter::Nothing {
            searched.push(Searched { site, visible });
        }
    }
    Ok(searched)
}

/// The site of the picker scope: `NotFound` for an unknown site, `PermissionDenied` without
/// reference access to its group. The reader then sees every leaf of the group on the site.
async fn picked<'a>(cx: &'a ReadCx<'_>, handle: &Handle) -> Result<Searched<'a>, Error> {
    let site = site_of(cx, handle)?;
    if !cx
        .access()
        .can_reference(cx.principal(), site.site_group())
        .await
    {
        return Err(denied(
            format!(
                "The principal may not reference the leaves of the site group {}.",
                site.site_group()
            ),
            site,
        ));
    }
    Ok(Searched {
        site,
        visible: Visible {
            filter: ViewFilter::All,
            scope: ReadScope::all(),
        },
    })
}

/// The content types of the input as handles of the schema description.
///
/// # Errors
///
/// `InvalidInput` with the code `unknown_content_type` at the first handle the description does
/// not know.
fn known_content_types(cx: &ReadCx<'_>, types: &[Handle]) -> Result<Vec<String>, Error> {
    let schema = cx.schema();
    types
        .iter()
        .enumerate()
        .map(|(at, handle)| match schema.content_type(handle) {
            Some(_) => Ok(handle.as_str().to_owned()),
            None => Err(Error::invalid_input(
                &format!("/content_types/{at}"),
                "unknown_content_type",
                format!("There is no content type {handle}."),
            )),
        })
        .collect()
}

/// `PermissionDenied` with the permission `view` and the site.
fn denied(message: String, site: &Site) -> Error {
    Error::new(
        ErrorKind::PermissionDenied,
        message,
        ErrorData::PermissionDenied {
            permission: Some(LeafAction::View.as_str().to_owned()),
            site: Some(site.handle().to_owned()),
            reason: None,
        },
    )
}

/// One `leaf_search` read after its checks.
struct Search<'a> {
    cx: &'a ReadCx<'a>,
    searched: &'a [Searched<'a>],
    q: &'a str,
    content_types: Option<&'a [String]>,
    statuses: Option<Vec<Status>>,
    /// Placeholders too (the picker).
    include_absent: bool,
    paging: Paging,
}

impl Search<'_> {
    /// The page of a ranked search, in rank order, and the number of matches.
    async fn ranked(&self) -> Result<(Vec<Stored>, u64), Error> {
        let rules = self
            .searched
            .iter()
            .flat_map(|searched| match searched.visible.scope.rules() {
                Some(rules) => rules.to_vec(),
                None => vec![ScopeRule {
                    site: searched.site.handle().to_owned(),
                    include: TreeSet::All,
                    exclude: Vec::new(),
                    content_types: None,
                }],
            })
            .collect();
        let spec = SearchSpec {
            q: self.q.to_owned(),
            sites: self
                .searched
                .iter()
                .map(|searched| searched.site.handle().to_owned())
                .collect(),
            scope: ReadScope::any_of(rules),
            content_types: self.content_types.map(<[String]>::to_vec),
            include_absent: self.include_absent,
            limit: self.paging.per_page,
            offset: self.paging.offset(),
        };
        let found = match &self.statuses {
            None => self.cx.storage().search_leaves(&spec).await?,
            Some(statuses) => {
                crate::storage::search_leaves_by_status(self.cx.reader(), &spec, statuses).await?
            }
        };
        Ok((
            found.items.into_iter().map(|hit| hit.leaf).collect(),
            found.total,
        ))
    }

    /// The query of one site, ordered by title and then by position.
    fn query(&self, searched: &Searched<'_>) -> LeafQuery<Fields> {
        let mut query = leaves()
            .site(searched.site.handle())
            .working_draft()
            .within(searched.visible.scope.clone())
            .matching(self.q);
        if self.include_absent {
            query = query.include_absent();
        }
        if let Some(content_types) = self.content_types {
            query = query.content_types(content_types);
        }
        if let Some(statuses) = &self.statuses {
            query = query.where_status(statuses);
        }
        if searched.visible.filter == ViewFilter::All {
            query = query.with_child_count();
        }
        query
            .order_by_system(SystemKey::Title, false)
            .order_by_system(SystemKey::Position, false)
    }

    /// The page of a search by title and the number of matches. One site is paged by storage; the
    /// rows of several sites are merged by title key, position and the site's place, which keeps
    /// the order of each site.
    async fn by_title(&self) -> Result<(Vec<Stored>, u64), Error> {
        let source = self.cx.source();
        if let [searched] = self.searched {
            let page = self
                .query(searched)
                .paginate_summaries(source, self.paging.page, self.paging.per_page)
                .await?;
            return Ok((page.items, page.total));
        }
        let mut counts = Vec::with_capacity(self.searched.len());
        for searched in self.searched {
            counts.push(self.query(searched).count(source).await?);
        }
        let total: u64 = counts.iter().sum();
        if total <= u64::from(self.paging.offset()) {
            return Ok((Vec::new(), total));
        }
        let mut merged: Vec<(String, u32, usize, usize, Stored)> = Vec::new();
        for (place, (searched, count)) in self.searched.iter().zip(counts).enumerate() {
            if count == 0 {
                continue;
            }
            let rows = self
                .query(searched)
                .limit(self.paging.end())
                .summaries(source)
                .await?;
            for (at, stored) in rows.into_iter().enumerate() {
                let key = crate::storage::sort_key(&stored.title);
                merged.push((key, stored.position, place, at, stored));
            }
        }
        merged.sort_by(|a, b| (&a.0, a.1, a.2, a.3).cmp(&(&b.0, b.1, b.2, b.3)));
        let page = merged
            .into_iter()
            .skip(usize::try_from(self.paging.offset()).unwrap_or(usize::MAX))
            .take(usize::try_from(self.paging.per_page).unwrap_or(usize::MAX))
            .map(|(.., stored)| stored)
            .collect();
        Ok((page, total))
    }

    /// The rows of stored summaries, each with `has_children` over the children the reader may see
    /// on its site.
    async fn rows(&self, stored: &[Stored]) -> Result<Vec<LeafSummary>, Error> {
        let mut has_children = vec![false; stored.len()];
        for searched in self.searched {
            let site = searched.site.handle();
            let at: Vec<usize> = stored
                .iter()
                .enumerate()
                .filter(|(_, leaf)| leaf.site == site)
                .map(|(at, _)| at)
                .collect();
            if at.is_empty() {
                continue;
            }
            let leaves: Vec<&Stored> = at.iter().map(|&at| &stored[at]).collect();
            let found = searched
                .visible
                .has_children(self.cx, site, &leaves)
                .await?;
            for (at, found) in at.into_iter().zip(found) {
                has_children[at] = found;
            }
        }
        let mut rows: Vec<LeafSummary> = stored
            .iter()
            .zip(has_children)
            .filter_map(|(leaf, has_children)| {
                self.searched
                    .iter()
                    .find(|searched| searched.site.handle() == leaf.site)
                    .map(|searched| row(self.cx, searched.site, leaf, has_children))
            })
            .collect();
        with_schedules(self.cx, rows.iter_mut()).await?;
        Ok(rows)
    }
}
