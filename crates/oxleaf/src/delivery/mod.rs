//! Site delivery: the site handler, leaf props, the renderer contract and rich text, independent
//! of any renderer.
//!
//! An app registers one [`Renderer`] with `Oxleaf::renderer`, and options on the [`Delivery`] it
//! returns:
//!
//! ```ignore
//! ox.renderer(my_renderer)
//!     .layout_leaf("main_menu", "/_data/main-menu")
//!     .layout_leaf("settings", "/_data/settings")
//!     .not_found_page("NotFound");
//! ```
//!
//! [`SiteHandler`] resolves a request on a site's host to a page, a redirect or a not-found answer
//! and hands a page to the renderer. [`PropsBuilder`] builds the [`LeafProps`] of a page: its fields mapped by the [`PropsPlan`] of
//! its content type ([`map_fields`]), references resolved one level deep, asset data, layout
//! leaves, site, alternates and ancestors, and what the [`PropsExtension`]s add. [`richtext`]
//! resolves and renders rich text; [`sanitize_url`] checks every link.
//!
//! A request with a valid [`PreviewTokens`] token renders a leaf's working draft for the admin's
//! preview frame; the reads `preview_url` ([`PreviewUrl`]) and `refs_resolve` ([`RefsResolve`])
//! give the admin the frame's URL and the resolved forms of unsaved references.
//!
//! [`derive_seo`] gives the SEO members of a page and [`SeoProps::head`] its head tags; every site
//! serves its sitemap at `{prefix}/sitemap.xml`, with or without a renderer.
//!
//! [`redirects`] stores the redirects of each site, manages the manual ones through actions and
//! answers a path that no leaf answers.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod builder;
mod frames;
mod handler;
mod plan;
mod preview;
mod props;
mod reads;
pub mod redirects;
mod renderer;
pub mod richtext;
mod routes;
mod seo;
mod sitemap;
mod url;

use std::future::Future;
use std::pin::Pin;

pub use self::builder::{PropsBuilder, PropsContext, PropsExtension, Variant};
pub(crate) use self::handler::register as register_routes;
pub use self::handler::{RedirectStatus, Resolution, SiteHandler, SiteRequest};
pub use self::plan::{FieldPlan, PropsPlan, ResolvedRefs, map_fields, props_plan};
pub use self::preview::{
    PREVIEW_TOKEN_TTL_SECONDS, PreviewClaims, PreviewTokenError, PreviewTokens,
};
pub use self::props::{
    Alternate, AssetRef, BlockProps, EmbedProps, ItemProps, LeafData, LeafMeta, LeafProps, LeafRef,
    LinkValue, LinkedAsset, LinkedLeaf, NotFoundProps, OgImage, PreviewInfo, PropMap, PropValue,
    SeoProps, SiteProps, TransformRef,
};
pub(crate) use self::reads::route_clash;
pub use self::reads::{PreviewLink, PreviewLinkTarget, PreviewUrl, RefsResolve};
pub(crate) use self::renderer::boot_check;
pub use self::renderer::{
    Delivery, PageBinding, PreviewMode, RenderContext, Renderer, SITEMAP_PAGE_SIZE,
};
pub use self::richtext::{RICH_TEXT_MAX_DEPTH, RenderOptions, RichText};
pub use self::routes::{
    LeafRoutes, PageContext, PageHandler, PageOutcome, RouteBuilder, RouteProps,
};
pub use self::seo::{SeoInput, derive_seo};
pub(crate) use self::sitemap::{numbered_sitemap, register as register_sitemap};
pub use self::url::{UrlPolicy, sanitize_url};

/// A boxed future that can move between threads: what the methods of [`Renderer`] and
/// [`PropsExtension`] return.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
