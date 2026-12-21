//! The renderer contract, the registration through `Oxleaf::renderer` and boot check 8.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use laravel::http::{Request, Response};
use serde::Serialize;

use super::BoxFuture;
use super::builder::PropsExtension;
use super::props::{LeafProps, NotFoundProps};
use super::routes::{LeafRoutes, RouteTable};
use crate::action::Error;
use crate::schema::{ContentTypeDef, SchemaDescription};
use crate::site::{Site, SiteContext, SiteRegistry};

/// The largest number of entries one sitemap page holds, and the default page size.
pub const SITEMAP_PAGE_SIZE: usize = 50_000;

/// The content type handle the not-found page is named for.
const NOT_FOUND: &str = "not-found";

/// Turns leaf props into an HTTP response. Oxleaf ships adapters; an app may implement its own.
pub trait Renderer: Send + Sync + 'static {
    /// The renderer's name: an adapter's, or a custom renderer's own.
    fn name(&self) -> &'static str;

    /// How the admin previews this renderer's pages.
    fn preview_mode(&self) -> PreviewMode;

    /// The page of a content type. `declared` is the page name the content type names in code, if
    /// any; with `declared` given, the result must depend on `declared` only.
    fn page_name(&self, content_type: &str, declared: Option<&str>) -> String;

    /// Called once at boot, after the schema description is built, with one binding per routable
    /// content type and the registered not-found page as `page_name` returns it. An error stops
    /// the boot.
    ///
    /// # Errors
    ///
    /// Whatever the renderer finds missing: the boot stops with its message.
    fn validate(&self, pages: &[PageBinding], not_found_page: Option<&str>) -> Result<(), Error> {
        let _ = (pages, not_found_page);
        Ok(())
    }

    /// The response of a page, with status 200. A renderer never reads storage for the leaf it
    /// renders: everything it needs is in the props.
    fn render<'a>(
        &'a self,
        cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Response, Error>>;

    /// The response of the not-found page, with status 404.
    fn render_not_found<'a>(
        &'a self,
        cx: &'a RenderContext<'a>,
        page: &'a str,
        props: &'a NotFoundProps,
    ) -> BoxFuture<'a, Result<Response, Error>>;
}

/// How the admin previews a renderer's pages.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, schemars::JsonSchema)]
pub enum PreviewMode {
    /// The page renders the working draft, and the browser merges unsaved form state into it.
    #[serde(rename = "client-merge")]
    ClientMerge,
    /// The page renders the working draft; the admin saves and reloads.
    #[serde(rename = "autosave-reload")]
    AutosaveReload,
}

/// The page of one routable content type.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PageBinding {
    /// The handle of the routable content type.
    pub content_type: String,
    /// The name of its page, as the renderer's `page_name` returns it.
    pub page: String,
}

/// What a renderer gets besides the props.
pub struct RenderContext<'a> {
    /// The framework's request.
    pub request: &'a Request,
    /// The site of the request.
    pub site: &'a SiteContext,
}

/// What an app registers on the value `Oxleaf::renderer` returns: layout leaves, props
/// extensions, the not-found page, the transform of the sharing image and the sitemap page size.
/// Everything is fixed at boot; a registration error stops the boot (check 8).
#[derive(Clone)]
pub struct Delivery {
    renderer: Option<Arc<dyn Renderer>>,
    layout_leaves: Vec<(String, String)>,
    extensions: Vec<(String, Arc<dyn PropsExtension>)>,
    not_found_page: Option<String>,
    not_found_leaves: BTreeMap<String, String>,
    og_image_transform: Option<String>,
    sitemap_page_size: usize,
    routes: RouteTable,
    errors: Vec<String>,
}

impl Default for Delivery {
    fn default() -> Self {
        Delivery {
            renderer: None,
            layout_leaves: Vec::new(),
            extensions: Vec::new(),
            not_found_page: None,
            not_found_leaves: BTreeMap::new(),
            og_image_transform: None,
            sitemap_page_size: SITEMAP_PAGE_SIZE,
            routes: RouteTable::default(),
            errors: Vec::new(),
        }
    }
}

impl fmt::Debug for Delivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Delivery")
            .field(
                "renderer",
                &self.renderer.as_ref().map(|renderer| renderer.name()),
            )
            .field("layout_leaves", &self.layout_leaves)
            .field(
                "extensions",
                &self
                    .extensions
                    .iter()
                    .map(|(content_type, _)| content_type)
                    .collect::<Vec<_>>(),
            )
            .field("not_found_page", &self.not_found_page)
            .field("not_found_leaves", &self.not_found_leaves)
            .field("og_image_transform", &self.og_image_transform)
            .field("sitemap_page_size", &self.sitemap_page_size)
            .field(
                "routes",
                &self
                    .routes
                    .types
                    .iter()
                    .map(|routes| {
                        (
                            &routes.content_type,
                            routes
                                .routes
                                .iter()
                                .map(|route| route.name.as_str())
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
            .field("errors", &self.errors)
            .finish()
    }
}

impl Delivery {
    /// Registers a layout leaf: `layout[key]` of every page is the leaf at the tree path `path`
    /// of the request's site group. `key` matches `^[a-z][a-z0-9_]*$` and `path` starts with `/`;
    /// an invalid or duplicate key, or an invalid path, stops the boot with an error that names
    /// the key.
    pub fn layout_leaf(&mut self, key: &str, path: &str) -> &mut Self {
        if !is_layout_key(key) {
            self.errors.push(format!(
                "the layout leaf key `{key}` must match ^[a-z][a-z0-9_]*$"
            ));
        } else if self.layout_leaves.iter().any(|(known, _)| known == key) {
            self.errors
                .push(format!("the layout leaf `{key}` is registered twice"));
        } else if !path.starts_with('/') {
            self.errors.push(format!(
                "the path `{path}` of the layout leaf `{key}` must start with /"
            ));
        } else {
            self.layout_leaves.push((key.to_owned(), path.to_owned()));
        }
        self
    }

    /// Registers a props extension for the pages of a content type. Extensions of one type run in
    /// registration order after the props are built, and their maps are merged into `data`, a later
    /// key winning. The handle must name a registered routable content type, else the boot stops
    /// with an error naming it.
    pub fn extend(&mut self, content_type: &str, extension: impl PropsExtension) -> &mut Self {
        self.extensions
            .push((content_type.to_owned(), Arc::new(extension)));
        self
    }

    /// Registers the page handler and the routes of a routable content type (2.9): the handler
    /// answers the page's own URL, a route the paths below it that its pattern matches. A second
    /// call for the same content type adds to the first. Registration errors stop the boot.
    pub fn routes(
        &mut self,
        content_type: &str,
        define: impl FnOnce(&mut LeafRoutes),
    ) -> &mut Self {
        define(self.routes.entry(content_type));
        self
    }

    /// The fallback page for a 404 when no published not-found leaf is available.
    pub fn not_found_page(&mut self, page: &str) -> &mut Self {
        self.not_found_page = Some(page.to_owned());
        self
    }

    /// Render this site's published leaf for a 404, using its ordinary component or view.
    /// The path is relative to the site, without its locale prefix. When the path does not
    /// resolve, [`not_found_page`](Self::not_found_page) still applies.
    pub fn not_found_leaf(&mut self, site: &str, path: &str) -> &mut Self {
        if !crate::schema::is_path_literal(path) || path == "/_data" || path.starts_with("/_data/")
        {
            self.errors.push(format!(
                "not_found_leaf needs a page path on `{site}`, got `{path}`"
            ));
        } else if self
            .not_found_leaves
            .insert(site.to_owned(), path.to_owned())
            .is_some()
        {
            self.errors
                .push(format!("not_found_leaf is registered twice for `{site}`"));
        }
        self
    }

    /// The path within the current site of its editable not-found page.
    pub(crate) fn not_found_path(&self, site: &Site) -> Option<&str> {
        self.not_found_leaves.get(site.handle()).map(String::as_str)
    }

    /// The transform the sharing image of a page uses, when the image has it.
    pub fn og_image_transform(&mut self, transform: &str) -> &mut Self {
        self.og_image_transform = Some(transform.to_owned());
        self
    }

    /// The number of entries of one sitemap page, 1 to 50,000; another number stops the boot.
    pub fn sitemap_page_size(&mut self, n: usize) -> &mut Self {
        if (1..=SITEMAP_PAGE_SIZE).contains(&n) {
            self.sitemap_page_size = n;
        } else {
            self.errors.push(format!(
                "sitemap_page_size must be 1 to {SITEMAP_PAGE_SIZE}, not {n}"
            ));
        }
        self
    }

    /// Sets the renderer, or records that one was already registered.
    pub(crate) fn set_renderer(&mut self, renderer: Arc<dyn Renderer>) {
        if self.renderer.is_some() {
            self.errors
                .push("a renderer is already registered".to_owned());
        } else {
            self.renderer = Some(renderer);
        }
    }

    /// The registered renderer.
    pub(crate) fn renderer(&self) -> Option<&Arc<dyn Renderer>> {
        self.renderer.as_ref()
    }

    /// The layout leaves as (key, path), in registration order.
    pub(crate) fn layout_leaves(&self) -> &[(String, String)] {
        &self.layout_leaves
    }

    /// The extensions of a content type, in registration order.
    pub(crate) fn extensions_of<'a>(
        &'a self,
        content_type: &'a str,
    ) -> impl Iterator<Item = &'a Arc<dyn PropsExtension>> + 'a {
        self.extensions
            .iter()
            .filter(move |(handle, _)| handle == content_type)
            .map(|(_, extension)| extension)
    }

    /// Every content type's page handler and routes.
    pub(crate) fn route_table(&self) -> &RouteTable {
        &self.routes
    }

    /// The link to a route of a leaf on a site: `href` is the leaf's own link as props carry it
    /// (`leaf.href`, a reference's `href`). `None` when the content type has no such route on the
    /// site, or a parameter is missing or does not fit its capture.
    #[must_use]
    pub fn route_href(
        &self,
        site: &Site,
        content_type: &str,
        href: &str,
        name: &str,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<String> {
        self.routes
            .route_href(site, content_type, href, name, params)
    }

    /// The transform of the sharing image.
    pub(crate) fn og_transform(&self) -> Option<&str> {
        self.og_image_transform.as_deref()
    }

    /// The sitemap page size.
    pub(crate) fn sitemap_size(&self) -> usize {
        self.sitemap_page_size
    }

    /// The page a renderer names for a content type of the description: from its declared page
    /// name when it has one.
    pub(crate) fn page_of(renderer: &dyn Renderer, def: &ContentTypeDef) -> String {
        renderer.page_name(&def.handle, declared_page(def))
    }

    /// The not-found page as the renderer names it.
    pub(crate) fn not_found_page_name(&self, renderer: &dyn Renderer) -> Option<String> {
        self.not_found_page
            .as_deref()
            .map(|page| renderer.page_name(NOT_FOUND, Some(page)))
    }
}

/// Boot check 8: the registration errors of the renderer and its options, the content types the
/// extensions name, and, when a renderer is registered, its own validation, called once with one
/// binding per routable content type and the not-found page. No renderer is no error: the app
/// then serves no site pages.
pub(crate) fn boot_check(
    delivery: &Delivery,
    schema: &SchemaDescription,
    sites: Option<&SiteRegistry>,
) -> laravel::Result<()> {
    let mut errors = delivery.errors.clone();
    if let Some(sites) = sites {
        for handle in delivery.not_found_leaves.keys() {
            if sites.site(handle).is_none() {
                errors.push(format!("not_found_leaf names an unknown site `{handle}`"));
            }
        }
    }
    errors.extend(route_errors(&delivery.routes, schema, sites));
    for (content_type, _) in &delivery.extensions {
        let routable = schema
            .content_type(content_type)
            .is_some_and(|def| def.routable);
        if !routable {
            errors.push(format!(
                "extend names `{content_type}`, which is not a registered routable content type"
            ));
        }
    }
    if !errors.is_empty() {
        return Err(laravel::Error::msg(format!(
            "oxleaf: {}",
            errors.join("\n")
        )));
    }
    let Some(renderer) = delivery.renderer() else {
        return Ok(());
    };
    let mut bindings: Vec<PageBinding> = schema
        .content_types()
        .iter()
        .filter(|def| def.routable)
        .map(|def| PageBinding {
            content_type: def.handle.clone(),
            page: Delivery::page_of(renderer.as_ref(), def),
        })
        .collect();
    // The pages routes render with, so the renderer checks them too.
    for routes in &delivery.routes.types {
        for route in &routes.routes {
            if let Some(page) = &route.page {
                bindings.push(PageBinding {
                    content_type: routes.content_type.clone(),
                    page: renderer.page_name(&routes.content_type, Some(page)),
                });
            }
        }
    }
    let not_found = delivery.not_found_page_name(renderer.as_ref());
    renderer
        .validate(&bindings, not_found.as_deref())
        .map_err(|error| laravel::Error::msg(format!("oxleaf: {}", error.message)))
}

/// The registration errors of the routes: a content type that is not a registered routable one,
/// a site that is not registered, the patterns of one route capturing different names or kinds,
/// and two routes of one content type that match the same paths on a site.
fn route_errors(
    table: &RouteTable,
    schema: &SchemaDescription,
    sites: Option<&SiteRegistry>,
) -> Vec<String> {
    let mut errors = Vec::new();
    for routes in &table.types {
        errors.extend(routes.errors.iter().cloned());
        let content_type = &routes.content_type;
        if !schema
            .content_type(content_type)
            .is_some_and(|def| def.routable)
        {
            errors.push(format!(
                "routes names `{content_type}`, which is not a registered routable content type"
            ));
        }
        for route in &routes.routes {
            let mut shapes = route.patterns().map(super::routes::Pattern::captures);
            if let Some(first) = shapes.next()
                && shapes.any(|other| other != first)
            {
                errors.push(format!(
                    "the patterns of the route `{}` of `{content_type}` capture different \
                     parameters",
                    route.name
                ));
            }
            for params in &route.sitemap_params {
                if !route.patterns().next().is_some_and(|pattern| {
                    !pattern.is_literal()
                        && pattern.captures().len() == params.len()
                        && pattern.format(params).is_some()
                }) {
                    errors.push(format!(
                        "sitemap parameters must match the captures of route `{}` of `{content_type}`",
                        route.name
                    ));
                }
            }
            if let Some(sites) = sites {
                for (handle, _) in &route.sites {
                    if sites.site(handle).is_none() {
                        errors.push(format!(
                            "the route `{}` of `{content_type}` names the site `{handle}`, which \
                             is not registered",
                            route.name
                        ));
                    }
                }
            }
        }
        let Some(sites) = sites else {
            continue;
        };
        for site in sites.sites() {
            let mut seen: Vec<(String, &str)> = Vec::new();
            for route in &routes.routes {
                let Some(pattern) = route.pattern(site) else {
                    continue;
                };
                let shape = pattern.shape();
                if let Some((_, other)) = seen.iter().find(|(known, _)| *known == shape) {
                    errors.push(format!(
                        "the routes `{other}` and `{}` of `{content_type}` match the same paths \
                         on the site `{}`",
                        route.name,
                        site.handle()
                    ));
                } else {
                    seen.push((shape, &route.name));
                }
            }
        }
    }
    errors
}

/// The page name a content type declares in code: the description's `page` when it is not the
/// default, the type handle in Pascal case.
fn declared_page(def: &ContentTypeDef) -> Option<&str> {
    def.page
        .as_deref()
        .filter(|page| *page != pascal_case(&def.handle))
}

/// `landing-page` gives `LandingPage`.
pub(crate) fn pascal_case(handle: &str) -> String {
    handle
        .split('-')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        })
        .collect()
}

/// `^[a-z][a-z0-9_]*$`.
fn is_layout_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pascal_case_joins_the_parts_of_a_handle() {
        assert_eq!(pascal_case("article"), "Article");
        assert_eq!(pascal_case("landing-page"), "LandingPage");
    }

    #[test]
    fn layout_keys_are_lower_case_identifiers() {
        assert!(is_layout_key("main_menu"));
        assert!(is_layout_key("m2"));
        assert!(!is_layout_key("Main-Menu"));
        assert!(!is_layout_key("2m"));
        assert!(!is_layout_key(""));
    }
}
