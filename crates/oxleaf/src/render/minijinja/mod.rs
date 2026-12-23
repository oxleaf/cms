//! The minijinja adapter: a [`Renderer`] that answers every page with one of the app's views,
//! rendered on the framework's view layer, so a site needs no JavaScript at all.
//!
//! ```ignore
//! // src/oxleaf.rs
//! pub fn configure(ox: &mut Oxleaf) {
//!     ox.renderer(oxleaf::render::minijinja::renderer())
//!         .not_found_page("not-found");
//! }
//! ```
//!
//! The page of a content type is the view named like its handle (`landing-page` renders
//! `resources/views/landing-page.html`), or the page name it declares with `/` read as a directory
//! (`Special/Landing` renders `resources/views/Special/Landing.html`). A page gets the members of
//! the leaf props as variables: `leaf`, `fields`, `site`, `alternates`, `ancestors`, `seo`,
//! `layout`, `data` and `preview`; the not-found page gets `site` and `layout`. At boot every page
//! view must exist.
//!
//! The views have these helpers, besides the framework's own:
//!
//! | Helper | Gives |
//! |---|---|
//! | `oxleaf_t("cta.read_more", name=value)` | A translated interface string rendered as ordinary escaped text |
//! | `oxleaf_blocks(value)` | every block of a blocks field, each through the view `blocks.{type}` with the page's variables, `block` and `attrs` |
//! | `oxleaf_block_attrs(block)` | `data-oxleaf-uid="…" data-oxleaf-block="…"`, for a block's root element |
//! | `value\|oxleaf_richtext` | the HTML of a rich text value; `image_transform="…"` renders its images and posters with a transform, `consent_url="…"` is that of `oxleaf_embed` for its videos |
//! | `oxleaf_route(leaf, "name", param=value)` | the link to a route of a leaf on the current site; `""` when it has no such route |
//! | `oxleaf_image(asset, transform=none, sizes=none, class=none, loading="lazy")` | an `img`, in a `picture` when the transform has several formats |
//! | `oxleaf_image_url(asset, transform=none)` | the URL of the transform, or of the original |
//! | `oxleaf_embed(embed, transform=none, sizes=none, class=none, consent_url=none)` | the player of an embed field: the poster, the title and a play button, and the provider's player in the same place once the visitor presses play. With `consent_url`, play leads there instead |
//! | `oxleaf_link_attrs(link)` | `href="…"`, and `target` and `rel` for a link that opens a new tab; nothing for an `href` that `sanitize_url` refuses |
//!
//! The head of a page comes from the framework: a layout renders it with `{{ head() }}`. A page
//! has no preview script: a preview request renders the working draft as it is stored, and the
//! admin saves and reloads.
//!
//! Oxleaf renders public pages and 404s without a session. The template helpers `session()`,
//! `csrf_token()` and `csrf_field()` require one and will fail during rendering. Use an explicit
//! application `web` route for a form that needs a CSRF field, flash data or validation errors.

#![allow(
    clippy::result_large_err,
    reason = "the renderer returns oxleaf::Error, as the trait says"
)]

mod embed;
mod helpers;

use laravel::http::{IntoResponse as _, Response};
use laravel::view::ViewConfig;
use serde::Serialize;

use crate::action::{Error, ErrorData, ErrorKind};
use crate::delivery::{
    BoxFuture, LeafProps, NotFoundProps, PageBinding, PreviewMode, RenderContext, Renderer,
};

/// The name of the adapter: what [`Renderer::name`] returns.
pub(crate) const NAME: &str = "minijinja";

/// The minijinja adapter, to register with `Oxleaf::renderer`.
#[must_use]
pub fn renderer() -> MinijinjaRenderer {
    MinijinjaRenderer { _private: () }
}

/// The [`Renderer`] of template sites, made by [`renderer`].
#[derive(Clone, Copy, Debug)]
pub struct MinijinjaRenderer {
    _private: (),
}

impl MinijinjaRenderer {
    /// The view `page` rendered with the members of `props` as its variables. A failure keeps the
    /// framework's error, which names the view file and line, for its debug page.
    fn render_view(page: &str, props: &impl Serialize) -> Result<Response, Error> {
        laravel::view::view(page, props)
            .render()
            .map(laravel::view::Html::into_response)
            .map_err(Error::framework)
    }
}

impl Renderer for MinijinjaRenderer {
    fn name(&self) -> &'static str {
        NAME
    }

    fn preview_mode(&self) -> PreviewMode {
        PreviewMode::AutosaveReload
    }

    fn page_name(&self, content_type: &str, declared: Option<&str>) -> String {
        match declared {
            Some(declared) => declared.replace('/', "."),
            None => content_type.to_owned(),
        }
    }

    fn validate(&self, pages: &[PageBinding], not_found_page: Option<&str>) -> Result<(), Error> {
        let mut missing: Vec<String> = pages
            .iter()
            .filter(|binding| !laravel::view::exists(&binding.page))
            .map(|binding| {
                format!(
                    "template \"{}\" not found (content type \"{}\")",
                    binding.page, binding.content_type
                )
            })
            .collect();
        if let Some(page) = not_found_page.filter(|page| !laravel::view::exists(page)) {
            missing.push(format!("template \"{page}\" not found (not-found page)"));
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(Error::new(
                ErrorKind::Internal,
                missing.join("\n"),
                ErrorData::None,
            ))
        }
    }

    fn render<'a>(
        &'a self,
        _cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Response, Error>> {
        Box::pin(async move { Self::render_view(page, props) })
    }

    fn render_not_found<'a>(
        &'a self,
        _cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a NotFoundProps,
    ) -> BoxFuture<'a, Result<Response, Error>> {
        Box::pin(async move { Ok(Self::render_view(page, props)?.with_status(404)) })
    }
}

/// Adds the `oxleaf_` helpers to the environment that renders the app's views.
pub(crate) fn register_helpers(views: &mut ViewConfig) {
    views.minijinja(helpers::register);
}
