//! The reads of the admin's preview: `preview_url`, the URL of the preview frame with a fresh
//! preview token, and `refs_resolve`, the resolved forms of references the admin's form holds but
//! has not saved. Neither is a CLI command or an MCP tool, and neither writes anything.

use std::sync::Arc;

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::builder::PropsBuilder;
use super::plan::ResolvedRefs;
use super::preview::{PreviewTokens, owner_page};
use super::renderer::{Delivery, PreviewMode};
use crate::action::{Error, ErrorData, ErrorKind, Handle, Permission, Read, ReadCx, ReadMeta};
use crate::auth::LeafAction;
use crate::id::{AssetId, LeafId};
use crate::schema::PreviewTarget;
use crate::site::Site;
use crate::storage::LocalizationState;

/// What both reads need: `view`.
const VIEW: &[Permission] = &[Permission::Leaf(LeafAction::View)];

/// The most identifiers `refs_resolve` takes, leaves and assets together.
const MAX_REFS: usize = 200;

/// The input of `preview_url`: one leaf on one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewUrl {
    /// The leaf to preview.
    pub leaf: LeafId,
    /// The handle of the site to preview the leaf on.
    pub site: Handle,
}

/// What `preview_url` returns: the URL of the preview frame, the renderer's preview mode, when the
/// URL's token expires, and what the URL shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct PreviewLink {
    /// The page's URL on the site with `?token=` and a fresh preview token.
    pub url: String,
    /// How the admin previews the renderer's pages.
    pub mode: PreviewMode,
    /// When the URL's preview token expires.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub expires_at: Timestamp,
    /// What the URL shows.
    pub target: PreviewLinkTarget,
}

/// What a preview URL shows: the leaf's own page, the page that owns an owned child leaf, or the
/// preview target of its non-routable content type. Wire form: `leaf`, `owner`, `preview-target`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PreviewLinkTarget {
    /// `leaf`: the leaf's own page.
    Leaf,
    /// `owner`: the owner page of an owned child leaf, its nearest routable ancestor.
    Owner,
    /// `preview-target`: the preview target of the leaf's non-routable content type.
    PreviewTarget,
}

/// `preview_url`: `view` on the leaf on the site.
impl Read for PreviewUrl {
    type Output = PreviewLink;
    const META: ReadMeta = ReadMeta {
        name: "preview_url",
        struct_name: "PreviewUrl",
        title: "Get the preview URL of a leaf",
        description: "Returns the URL that shows a leaf's working draft on one site for an hour: \
                      its own page; for an owned child leaf the page that owns it; for a leaf \
                      under /_data the preview target of its content type. Also returns the \
                      preview mode, when the URL expires, and what it shows.",
        needs: VIEW,
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<PreviewLink, Error> {
        let site = site_of(cx, &self.site)?;
        let not_found = || Error::not_found("leaf", self.leaf.to_string());
        let localizations = cx.storage().localizations(self.leaf).await?;
        let Some(first) = localizations.first() else {
            return Err(not_found());
        };
        if first.trashed_in.is_some() || first.site_group != site.site_group() {
            return Err(not_found());
        }
        cx.access()
            .leaf(cx.principal(), LeafAction::View, self.leaf, site.handle())
            .await?;

        let delivery = service::<Delivery>().await?;
        let Some(renderer) = delivery.renderer() else {
            return Err(Error::conflict(
                "no_renderer",
                json!({}),
                "The app registers no renderer, so nothing can be previewed.",
            ));
        };
        let enabled = localizations.iter().find(|summary| {
            summary.site == site.handle()
                && summary.state == LocalizationState::Enabled
                && summary.reachable
        });
        let Some(path) = enabled.and_then(|summary| summary.path.as_deref()) else {
            return Err(Error::conflict(
                "not_enabled",
                json!({ "site": site.handle() }),
                format!("The leaf is not enabled on {}.", site.handle()),
            ));
        };
        let content_type = &first.content_type;
        let def = cx.schema().content_type(content_type).ok_or_else(|| {
            Error::new(
                ErrorKind::Internal,
                format!("the content type `{content_type}` of a leaf is not registered"),
                ErrorData::None,
            )
        })?;
        let (page, target, mode) = if def.routable {
            (
                site.url(path),
                PreviewLinkTarget::Leaf,
                renderer.preview_mode(),
            )
        } else if let Some(owner) =
            owner_page(cx.storage(), cx.schema(), self.leaf, site.handle()).await?
        {
            // The owner page renders the child where its own code puts it, so the browser cannot
            // merge the form into it: the admin saves and reloads.
            let owner_path = owner.path.as_deref().unwrap_or("/");
            (
                site.url(owner_path),
                PreviewLinkTarget::Owner,
                PreviewMode::AutosaveReload,
            )
        } else {
            match &def.preview {
                PreviewTarget::Path(target) => (
                    site.url(target),
                    PreviewLinkTarget::PreviewTarget,
                    renderer.preview_mode(),
                ),
                PreviewTarget::Own | PreviewTarget::None => {
                    return Err(Error::conflict(
                        "no_preview_target",
                        json!({}),
                        format!(
                            "The content type {content_type} names no preview target, so its \
                             leaves cannot be previewed."
                        ),
                    ));
                }
            }
        };

        let tokens = service::<PreviewTokens>().await?;
        if !tokens.can_issue() {
            return Err(Error::new(
                ErrorKind::Internal,
                "APP_KEY is not set, so no preview token can be signed.",
                ErrorData::None,
            ));
        }
        let (token, expires_at) = tokens.issue(self.leaf, site.handle());
        Ok(PreviewLink {
            url: format!("{page}?token={token}"),
            mode,
            expires_at,
            target,
        })
    }
}

/// The input of `refs_resolve`: leaves and assets to resolve on one site, at most 200 identifiers
/// together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefsResolve {
    /// The handle of the site to resolve the references on.
    pub site: Handle,
    /// The leaves to resolve in the first-level form; none when absent.
    #[serde(default)]
    pub leaves: Vec<LeafId>,
    /// The leaves to resolve in the full form, as a `full` relation shows them; none when absent.
    #[serde(default)]
    pub full: Vec<LeafId>,
    /// The assets to resolve; none when absent.
    #[serde(default)]
    pub assets: Vec<AssetId>,
}

/// `refs_resolve`: `view` on the site through any assignment, whatever its panels.
impl Read for RefsResolve {
    type Output = ResolvedRefs;
    const META: ReadMeta = ReadMeta {
        name: "refs_resolve",
        struct_name: "RefsResolve",
        title: "Resolve references for a preview",
        description: "Returns leaves and assets as references to them appear in the leaf props \
                      of a page on one site: a leaf with its title, link and first-level fields, \
                      the leaves of `full` with all their fields, an asset with its URLs and its \
                      texts for the site. Identifiers that the public site would not show are \
                      left out. At most 200 identifiers in all.",
        needs: VIEW,
        user_only: false,
        cli: false,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<ResolvedRefs, Error> {
        if self.leaves.len() + self.full.len() + self.assets.len() > MAX_REFS {
            return Err(Error::invalid_input(
                if self.leaves.len() > MAX_REFS {
                    "/leaves"
                } else if self.leaves.len() + self.full.len() > MAX_REFS {
                    "/full"
                } else {
                    "/assets"
                },
                "range",
                format!(
                    "refs_resolve takes at most {MAX_REFS} identifiers in leaves, full and assets \
                     together."
                ),
            ));
        }
        let site = site_of(cx, &self.site)?;
        if !cx
            .access()
            .can_reference(cx.principal(), site.site_group())
            .await
        {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                format!(
                    "The principal may not reference the leaves of the site {}.",
                    site.handle()
                ),
                ErrorData::PermissionDenied {
                    permission: Some(LeafAction::View.as_str().to_owned()),
                    site: Some(site.handle().to_owned()),
                    reason: None,
                },
            ));
        }
        let builder = service::<PropsBuilder>().await?;
        builder
            .preview_refs(site, &self.leaves, &self.full, &self.assets)
            .await
    }
}

/// The site of a handle, or `NotFound`.
fn site_of<'a>(cx: &'a ReadCx<'_>, handle: &Handle) -> Result<&'a Site, Error> {
    cx.sites()
        .site(handle)
        .ok_or_else(|| Error::not_found("site", handle.as_str()))
}

/// A real child takes precedence over a literal route on its parent. Only look up the
/// parent when some route on this site could actually match the proposed slug.
pub(crate) async fn route_clash(
    cx: &ReadCx<'_>,
    site: &Site,
    parent: Option<LeafId>,
    slug: &str,
) -> Result<Option<String>, Error> {
    let Some(parent) = parent else {
        return Ok(None);
    };
    let table = cx.delivery().route_table();
    if !table
        .types
        .iter()
        .flat_map(|routes| &routes.routes)
        .any(|route| route.matches_slug(site, slug))
    {
        return Ok(None);
    }
    if !cx
        .access()
        .leaf_actions(cx.principal(), parent, site.handle())
        .await?
        .contains(&LeafAction::View)
    {
        return Ok(None);
    }
    let Some(owner) = cx.storage().head(parent, site.handle()).await? else {
        return Ok(None);
    };
    let route = table.of(&owner.content_type).and_then(|routes| {
        routes
            .routes
            .iter()
            .find(|route| route.matches_slug(site, slug))
    });
    Ok(route.map(|route| route.name.clone()))
}

/// A service of the running app's container.
async fn service<T: Send + Sync + 'static>() -> Result<Arc<T>, Error> {
    laravel::resolve::<T>()
        .await
        .map(Into::into)
        .map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                format!(
                    "the service {} is not available: {error}",
                    std::any::type_name::<T>()
                ),
                ErrorData::None,
            )
        })
}
