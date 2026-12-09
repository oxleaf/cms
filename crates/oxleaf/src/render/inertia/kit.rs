//! What the test kit needs of the Inertia adapter: the framework's Inertia middleware in the `web`
//! group of an app with this renderer, and Inertia visits.

use laravel::http::MiddlewareConfig;
use laravel::inertia::{self, RootPage};
use laravel::view::Html;

use crate::testing::TestRequest;

/// The Inertia middleware of an app the kit builds: the framework's defaults with a root view of
/// its own, so the app needs no view file. The root view holds the page's head and body, the page
/// object included.
struct KitInertia;

impl inertia::Middleware for KitInertia {
    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        Ok(Html::raw(format!(
            "<!DOCTYPE html><html><head>{}</head><body>{}</body></html>",
            page.head(),
            page.body()
        )))
    }
}

/// Appends the kit's Inertia middleware to the `web` group.
pub(crate) fn add_middleware(middleware: &mut MiddlewareConfig) {
    middleware.web(|web| {
        web.append(inertia::middleware(KitInertia));
    });
}

impl TestRequest<'_> {
    /// An Inertia visit: `X-Inertia: true` and `X-Inertia-Version` with the app's current asset
    /// version, so the response to a page is its Inertia page object as JSON.
    ///
    /// The version is the one the app's Inertia middleware answers: when the app refuses the
    /// visit's version with the `409` of an outdated client, which carries the current version,
    /// the kit sends the visit again with that version.
    pub fn inertia(self) -> Self {
        self.header("x-inertia", "true")
            .asset_version_in("x-inertia-version")
    }
}
