//! The Inertia adapter: a [`Renderer`] that answers every page with the framework's Inertia page,
//! for Inertia Vue and Inertia React sites alike.
//!
//! ```ignore
//! // src/oxleaf.rs
//! pub fn configure(ox: &mut Oxleaf) {
//!     ox.renderer(oxleaf::render::inertia::renderer())
//!         .not_found_page("NotFound");
//! }
//! ```
//!
//! The page of a content type is its handle in Pascal case (`landing-page` renders the component
//! `LandingPage`), or the page name it declares, unchanged. [`PROP_KEY`] holds the leaf props.
//! A site with interface strings also gets `oxleafStrings` once per site and catalogue version.
//!
//! The adapter adds nothing to the app's Inertia setup: the root view, the shared props of the
//! app's own Inertia middleware, the asset version and server-side rendering stay the app's. The
//! site handler runs in the `web` group, where that middleware is. The head tags of a page reach
//! the root view's `{{ inertia_head }}` and the page object's `head` prop through the framework's
//! head layer.
//!
//! # Sessions on site pages
//!
//! Oxleaf's public GET and HEAD fallbacks, including 404s, skip the session and CSRF middleware.
//! Other web middleware still runs. In `HandleInertiaRequests::share`, requiring a session with
//! `request.session()?` turns a site visit into a 500. Read shared values conditionally, for example
//! `request.session().ok().and_then(|session| session.get::<String>("status"))`.
//!
//! A site page cannot recover a signed-in user, flash messages or validation errors from a session.
//! Use explicit `web` routes for pages that need them, including the redirect target of a form.
//! Those routes keep the application's session and CSRF protection.

#![allow(
    clippy::result_large_err,
    reason = "the renderer returns oxleaf::Error, as the trait says"
)]

use laravel::http::{IntoResponse as _, Response};
use laravel::inertia::Props;
use serde::Serialize;

use crate::action::Error;
use crate::delivery::{BoxFuture, LeafProps, NotFoundProps, PreviewMode, RenderContext, Renderer};
use crate::site::Site;

#[cfg(feature = "testing")]
pub(crate) mod kit;

/// The name of the adapter: what [`Renderer::name`] returns.
pub(crate) const NAME: &str = "inertia";

/// The one page prop that carries the leaf props, or the props of the not-found page.
pub const PROP_KEY: &str = "oxleaf";

/// The Inertia adapter, to register with `Oxleaf::renderer`.
#[must_use]
pub fn renderer() -> InertiaRenderer {
    InertiaRenderer { _private: () }
}

/// The [`Renderer`] of Inertia sites, made by [`renderer`].
#[derive(Clone, Copy, Debug)]
pub struct InertiaRenderer {
    _private: (),
}

impl InertiaRenderer {
    /// The props shared by normal and not-found pages.
    fn props(site: &Site, props: &impl Serialize) -> Props {
        let mut props = Props::new().with(PROP_KEY, props);
        if let Some(strings) = site.strings() {
            let key = strings.once_key().to_owned();
            let strings = strings.clone();
            props = props.with(
                "oxleafStrings",
                laravel::inertia::once(async move || strings).once_as(key),
            );
        }
        props
    }
}

/// Laravel applies the app's error head only when a response passes through its error handler.
/// Keep Oxleaf's component and layout props while letting Laravel render the 404.
#[derive(Debug)]
struct MissingPage {
    site: Site,
    component: String,
    props: NotFoundProps,
}

impl std::fmt::Display for MissingPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Page not found")
    }
}

impl std::error::Error for MissingPage {}

pub(super) fn register(app: &mut laravel::container::Registrar) {
    app.errors().render(|error: &MissingPage, request, status| {
        let props = InertiaRenderer::props(&error.site, &error.props);
        Some(
            request
                .inertia()?
                .render(&error.component, props)
                .with_status(status),
        )
    });
}

impl Renderer for InertiaRenderer {
    fn name(&self) -> &'static str {
        NAME
    }

    fn preview_mode(&self) -> PreviewMode {
        PreviewMode::ClientMerge
    }

    fn page_name(&self, content_type: &str, declared: Option<&str>) -> String {
        match declared {
            Some(declared) => declared.to_owned(),
            None => pascal_case(content_type),
        }
    }

    fn render<'a>(
        &'a self,
        cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Response, Error>> {
        Box::pin(async move {
            Ok(laravel::inertia::render(page, Self::props(&cx.site.site, props)).into_response())
        })
    }

    fn render_not_found<'a>(
        &'a self,
        cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a NotFoundProps,
    ) -> BoxFuture<'a, Result<Response, Error>> {
        Box::pin(async move {
            let missing = MissingPage {
                site: cx.site.site.clone(),
                component: page.to_owned(),
                props: props.clone(),
            };
            Ok(laravel::Error::new(404, missing).into_response())
        })
    }
}

/// A type handle as a component name: split at `-`, the first character of each part upper-cased,
/// joined (`landing-page` gives `LandingPage`).
fn pascal_case(handle: &str) -> String {
    handle
        .split('-')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::pascal_case;

    #[test]
    fn pascal_case_joins_the_parts_of_a_handle() {
        assert_eq!(pascal_case("article"), "Article");
        assert_eq!(pascal_case("landing-page"), "LandingPage");
        assert_eq!(pascal_case("faq2"), "Faq2");
        assert_eq!(pascal_case("a-b-c"), "ABC");
    }
}
