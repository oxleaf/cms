//! `SiteHandler`: a site request to a page, a redirect, a not-found or a forbidden answer, and the
//! fallback route that serves it.
//!
//! The provider registers the route only when the app registered a renderer: as the framework's
//! fallback route of the `web` group, once inside the route domain of every distinct site host and
//! once at the root. Only these fallbacks skip the session and CSRF middleware. An app's own root
//! fallback replaces only the root one. The framework hands a fallback only GET and HEAD; it
//! answers every other method on a path no route serves with its own 404 before any middleware. A host that a route domain cannot hold (a bracketed IPv6
//! literal) is served by the root fallback alone. [`SiteHandler::resolve`] is public and needs no
//! renderer, so an app with a handler of its own can call it.

use std::sync::Arc;

use laravel::axum::body::Body;
use laravel::container::Registrar;
use laravel::http::middleware::PreventRequestForgery;
use laravel::http::{Method, Next, Request, Response, header, middleware};
use laravel::routing::Router;
use laravel::session::StartSession;

use super::builder::{PageBuild, PropsBuilder};
use super::frames::{allow_players, can_embed};
use super::preview::{PreviewTokens, owner_page};
use super::props::{LeafProps, PreviewInfo};
use super::redirects::{Lookup, lookup};
use super::renderer::{Delivery, PreviewMode, RenderContext, Renderer};
use super::routes::{
    Candidate, PageContext, PageOutcome, RouteDef, RouteProps, join_link, join_path,
};
use crate::action::{Error, ErrorData, ErrorKind};
use crate::schema::{PreviewTarget, SchemaDescription};
use crate::site::{Site, SiteContext, SiteRegistry};
use crate::storage::{Reader, Storage, StoredLeaf, Variant};

/// The first path segment that never names a page: the leaves under it are data, read through
/// layout leaves and references.
const RESERVED_SEGMENT: &str = "_data";

/// The fault target that keeps a client-merge preview page from announcing that it is ready.
#[cfg(feature = "testing")]
const HANDSHAKE_FAULT: &str = "preview.handshake";

/// The CSP directive that names who may frame a page.
const FRAME_ANCESTORS: &str = "frame-ancestors";

/// A site request, as the site handler or an app's own handler hands it to
/// [`SiteHandler::resolve`].
#[derive(Clone, Copy, Debug)]
pub struct SiteRequest<'a> {
    /// The site of the request.
    pub site: &'a SiteContext,
    /// The path within the site, as the site context gives it.
    pub path: &'a str,
    /// The raw query string, without `?`.
    pub query: Option<&'a str>,
    /// The value of the `token` query parameter; `Some("")` when the parameter is present and empty.
    pub preview_token: Option<&'a str>,
}

/// What a site request resolves to.
#[derive(Debug)]
pub enum Resolution {
    /// The props of the page to render.
    Page(Box<LeafProps>),
    /// A redirect to `location`, a path on the same site or an absolute URL.
    Redirect {
        /// Where the redirect points: a path on the same site or an absolute URL.
        location: String,
        /// Whether the redirect is permanent (301) or temporary (302).
        status: RedirectStatus,
    },
    /// Nothing answers the path.
    NotFound,
    /// A preview token that is not valid, or valid for another path.
    Forbidden,
}

/// The status of a redirect.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RedirectStatus {
    /// 301.
    Permanent = 301,
    /// 302.
    Temporary = 302,
}

impl RedirectStatus {
    /// The HTTP status code.
    #[must_use]
    pub fn code(self) -> u16 {
        self as u16
    }
}

/// Resolves site requests to leaves. A container service of every app, with or without a
/// renderer: `Inject<SiteHandler>`, or `TestApp::resolve`. Like [`PropsBuilder`], call it inside a
/// request, a command, a job or `Application::scope`.
pub struct SiteHandler {
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    builder: Arc<PropsBuilder>,
    delivery: Arc<Delivery>,
    tokens: Arc<PreviewTokens>,
    /// Reads the site's redirects on the default connection.
    reader: Reader,
}

impl std::fmt::Debug for SiteHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SiteHandler").finish_non_exhaustive()
    }
}

#[laravel::container::singleton]
async fn site_handler(
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    builder: Arc<PropsBuilder>,
    delivery: Arc<Delivery>,
    tokens: Arc<PreviewTokens>,
    container: laravel::container::Container,
) -> laravel::Result<SiteHandler> {
    let reader = crate::install::storage_reader(&container).await?;
    Ok(SiteHandler {
        storage,
        schema,
        sites,
        builder,
        delivery,
        tokens,
        reader,
    })
}

impl SiteHandler {
    /// Resolves a site request.
    ///
    /// A path that does not start with `/` or contains `//` is not found. A trailing slash is
    /// removed and remembered; a path whose first segment is `_data` is not found. A request with a
    /// preview token is answered by the preview alone. Otherwise a leaf answers the path when it is
    /// in the tree, its content type is routable, its localization on the site is enabled and has
    /// this path, and it has a live version there: its live props are the page, or, for a path with
    /// a trailing slash, a permanent redirect to the leaf's path with the request's query string.
    /// Without such a leaf the site's redirects decide; without a redirect a route of the nearest
    /// page whose path the request's path starts with may answer (2.9), else the path is not
    /// found. A page and a route run their page handler. Matching is exact and case-sensitive,
    /// and the query string plays no part in it.
    ///
    /// # Errors
    ///
    /// When storage fails, and what a props extension returns.
    pub async fn resolve(&self, request: SiteRequest<'_>) -> Result<Resolution, Error> {
        // Even an invalid or reserved path can render a 404 with live layout leaves.
        crate::editorial::DueGate::before_read().await?;
        let mut path = request.path;
        if !path.starts_with('/') || path.contains("//") {
            return Ok(Resolution::NotFound);
        }
        let slash = path != "/" && path.ends_with('/');
        if slash {
            path = &path[..path.len() - 1];
        }
        if path.split('/').nth(1) == Some(RESERVED_SEGMENT) {
            return Ok(Resolution::NotFound);
        }
        if let Some(token) = request.preview_token {
            return self.preview(request.site, path, token, request.query).await;
        }
        let site = &request.site.site;
        if let Some(stored) = self.answering(site, path).await? {
            if slash {
                return Ok(Resolution::Redirect {
                    location: with_query(&site.url_path(path), request.query),
                    status: RedirectStatus::Permanent,
                });
            }
            let props = self.builder.live_page(site, stored).await?;
            return self
                .answer(site, props, None, request.query, Variant::Live)
                .await;
        }
        match self.redirect(site, path).await? {
            Lookup::Location(location, status) => {
                return Ok(Resolution::Redirect {
                    location: with_query(&location, request.query),
                    status,
                });
            }
            Lookup::NotFound => return Ok(Resolution::NotFound),
            Lookup::Nothing => {}
        }
        Ok(self
            .route(site, path, request.query, slash)
            .await?
            .unwrap_or(Resolution::NotFound))
    }

    /// What a route answers for a path no leaf and no redirect answers (2.9). Its candidates
    /// come from the patterns that match the end of the path; for each owner path, deepest
    /// first, the leaf that answers it serves the most specific candidate of its content type.
    /// An owner path that no leaf answers but a redirect to a path on this site does sends the
    /// client there with the route's part of the path appended. `None` when nothing answers.
    async fn route(
        &self,
        site: &Site,
        path: &str,
        query: Option<&str>,
        slash: bool,
    ) -> Result<Option<Resolution>, Error> {
        let candidates = self.delivery.route_table().candidates(site, path);
        let mut tried: Vec<&str> = Vec::new();
        for candidate in &candidates {
            let owner_path = candidate.owner_path.as_str();
            if tried.contains(&owner_path) {
                continue;
            }
            tried.push(owner_path);
            if let Some(stored) = self.answering(site, owner_path).await? {
                let Some(best) = candidates.iter().find(|other| {
                    other.owner_path == owner_path
                        && other.content_type == stored.summary.content_type
                }) else {
                    continue;
                };
                if slash {
                    let route_path = join_path(owner_path, &best.suffix);
                    return Ok(Some(Resolution::Redirect {
                        location: with_query(&site.url_path(&route_path), query),
                        status: RedirectStatus::Permanent,
                    }));
                }
                let props = self.builder.live_page(site, stored).await?;
                let props = self.with_route(site, props, best);
                return self
                    .answer(site, props, Some(best.route), query, Variant::Live)
                    .await
                    .map(Some);
            }
            if let Lookup::Location(location, status) = self.redirect(site, owner_path).await?
                && location.starts_with('/')
            {
                return Ok(Some(Resolution::Redirect {
                    location: with_query(&join_link(&location, &candidate.suffix), query),
                    status,
                }));
            }
        }
        Ok(None)
    }

    /// The owner page's props as a route answers them: `route`, the canonical URL of the route,
    /// and alternates only to the sites where the route has a pattern, each with the route's path
    /// there.
    fn with_route(
        &self,
        site: &Site,
        mut props: LeafProps,
        candidate: &Candidate<'_>,
    ) -> LeafProps {
        let path = join_path(&candidate.owner_path, &candidate.suffix);
        props.alternates = std::mem::take(&mut props.alternates)
            .into_iter()
            .filter_map(|mut alternate| {
                let other = self.sites.site(&alternate.site)?;
                let suffix = candidate.route.pattern(other)?.format(&candidate.params)?;
                alternate.url = join_link(&alternate.url, &suffix);
                Some(alternate)
            })
            .collect();
        props.seo.canonical = Some(site.url(&path));
        props.route = Some(RouteProps {
            name: candidate.route.name.clone(),
            params: candidate.params.clone(),
            href: site.url_path(&path),
            url: site.url(&path),
            path,
        });
        props
    }

    /// The answer of a page or a route: the props as they are, or what the page handler of the
    /// route (`route`), or of the page's content type for its own URL, answers. A route renders
    /// with its page unless the handler names another.
    async fn answer(
        &self,
        site: &Site,
        mut props: LeafProps,
        route: Option<&RouteDef>,
        query: Option<&str>,
        variant: Variant,
    ) -> Result<Resolution, Error> {
        let table = self.delivery.route_table();
        let handler = match route {
            Some(route) => {
                props.page.clone_from(&route.page);
                route.handler.as_ref()
            }
            None => table
                .of(&props.leaf.content_type)
                .and_then(|routes| routes.handler.as_ref()),
        };
        let Some(handler) = handler else {
            return Ok(Resolution::Page(Box::new(props)));
        };
        let route_props = props.route.clone();
        let cx = PageContext {
            site,
            variant,
            route: route_props.as_ref(),
            query,
            builder: &self.builder,
            routes: table,
        };
        Ok(match handler.handle(&cx, props).await? {
            PageOutcome::Render { mut props, page } => {
                if page.is_some() {
                    props.page = page;
                }
                Resolution::Page(props)
            }
            PageOutcome::Redirect { location, status } => Resolution::Redirect { location, status },
            PageOutcome::NotFound => Resolution::NotFound,
        })
    }

    /// The leaf that answers a path on a site, with its live document: the path lookup reads only
    /// leaves outside the trash whose localization is enabled and reachable and has a live version.
    async fn answering(&self, site: &Site, path: &str) -> Result<Option<StoredLeaf>, Error> {
        let stored = self
            .storage
            .resolve_path(site.handle(), path, Variant::Live)
            .await?;
        Ok(stored.filter(|stored| {
            self.schema
                .content_type(&stored.summary.content_type)
                .is_some_and(|def| def.routable)
        }))
    }

    /// The answer to a request with a preview token, never from a live version on its own and never
    /// a redirect. A token that does not verify for the site is forbidden; a token leaf that is not
    /// in the tree or not enabled on the site is not found. A routable leaf previews its working
    /// draft at its own path only. An owned child leaf previews at its owner page's path only, as
    /// that page's working draft, in autosave-reload. A leaf under `/_data` previews at its
    /// content type's preview target only, as the live page that answers there, with every layout
    /// leaf that is the token leaf built from its working draft. Preview props carry `seo.robots`
    /// "noindex" and the `preview` member, and extensions see the draft variant.
    async fn preview(
        &self,
        context: &SiteContext,
        path: &str,
        token: &str,
        query: Option<&str>,
    ) -> Result<Resolution, Error> {
        let site = &context.site;
        let Ok(claims) = self.tokens.verify(token, site.handle()) else {
            return Ok(Resolution::Forbidden);
        };
        let Some(draft) = self.builder.load(site, claims.leaf, Variant::Draft).await? else {
            return Ok(Resolution::NotFound);
        };
        let content_type = draft.summary.content_type.clone();
        let Some(def) = self.schema.content_type(&content_type) else {
            return Ok(Resolution::NotFound);
        };
        let mut mode = None;
        let table = self.delivery.route_table();
        let candidates = table.candidates(site, path);
        let mut route = None;
        let mut props = if def.routable {
            let own = draft.summary.path.as_deref();
            if own != Some(path) {
                // A route of the previewed page: its own path followed by a route's pattern.
                route = candidates.iter().find(|candidate| {
                    Some(candidate.owner_path.as_str()) == own
                        && candidate.content_type == content_type
                });
                if route.is_none() {
                    return Ok(Resolution::Forbidden);
                }
            }
            let build = PageBuild {
                leaf: claims.leaf,
                variant: Variant::Draft,
                extension_variant: Variant::Draft,
                draft_layout_leaf: Some(claims.leaf),
                preview: true,
            };
            let props = self.builder.build_loaded(site, draft, build).await?;
            match route {
                Some(candidate) => self.with_route(site, props, candidate),
                None => props,
            }
        } else if let Some(owner) =
            owner_page(&*self.storage, &self.schema, claims.leaf, site.handle()).await?
        {
            if owner.path.as_deref() != Some(path) {
                return Ok(Resolution::Forbidden);
            }
            let Some(page) = self.builder.load(site, owner.id, Variant::Draft).await? else {
                return Ok(Resolution::NotFound);
            };
            let build = PageBuild {
                leaf: owner.id,
                variant: Variant::Draft,
                extension_variant: Variant::Draft,
                draft_layout_leaf: Some(claims.leaf),
                preview: true,
            };
            mode = Some(PreviewMode::AutosaveReload);
            self.builder.build_loaded(site, page, build).await?
        } else {
            match &def.preview {
                PreviewTarget::Path(target) if target == path => {}
                _ => return Ok(Resolution::Forbidden),
            }
            let Some(answering) = self.answering(site, path).await? else {
                return Ok(Resolution::NotFound);
            };
            let build = PageBuild {
                leaf: answering.summary.id,
                variant: Variant::Live,
                extension_variant: Variant::Draft,
                draft_layout_leaf: Some(claims.leaf),
                preview: true,
            };
            self.builder.build_loaded(site, answering, build).await?
        };
        props.preview = Some(self.preview_info(claims.leaf, site, &content_type, mode));
        self.answer(
            site,
            props,
            route.map(|candidate| candidate.route),
            query,
            Variant::Draft,
        )
        .await
    }

    /// The `preview` member of a preview page: the token leaf, the site, the mode (`mode` when
    /// given, else the renderer's; an app without a renderer previews in autosave-reload), the
    /// admin origin, the token leaf's plan in client-merge, and whether the page must not announce
    /// that it is ready (a test-mode fault).
    fn preview_info(
        &self,
        leaf: crate::id::LeafId,
        site: &Site,
        content_type: &str,
        mode: Option<PreviewMode>,
    ) -> PreviewInfo {
        let mode = mode.unwrap_or_else(|| {
            self.delivery
                .renderer()
                .map_or(PreviewMode::AutosaveReload, |renderer| {
                    renderer.preview_mode()
                })
        });
        let client_merge = mode == PreviewMode::ClientMerge;
        PreviewInfo {
            leaf_id: leaf,
            site: site.handle().to_owned(),
            mode,
            admin_origin: self.sites.admin_origin().to_owned(),
            plan: if client_merge {
                self.builder.plan(content_type).cloned()
            } else {
                None
            },
            og_image_transform: self.delivery.og_transform().map(str::to_owned),
            suppress_ready: client_merge && handshake_fault(),
        }
    }

    /// What the site's redirects answer for a path: a location with a status, not found (a leaf
    /// target that cannot be reached, a loop, too many hops), or nothing.
    async fn redirect(&self, site: &Site, path: &str) -> Result<Lookup, Error> {
        lookup(
            &self.reader.exec(),
            self.storage.as_ref(),
            &self.schema,
            site,
            path,
        )
        .await
    }

    /// The HTTP answer to a request of the fallback route.
    async fn serve(&self, request: &Request, token: Option<&str>) -> laravel::Result<Response> {
        let method = request.method().clone();
        if method != Method::GET && method != Method::HEAD {
            // The framework hands a fallback only GET and HEAD; another method never gets here.
            return Err(laravel::abort(404));
        }
        let Some(context) = crate::site::current() else {
            return Err(laravel::abort(404));
        };
        let Some(renderer) = self.delivery.renderer() else {
            return Err(laravel::abort(404));
        };
        let site_request = SiteRequest {
            site: &context,
            path: &context.path,
            query: request.uri().query(),
            preview_token: token,
        };
        let resolution = self.resolve(site_request).await.map_err(|error| {
            if error.kind == ErrorKind::Unavailable {
                error.into_http()
            } else {
                internal(error)
            }
        })?;
        let cx = RenderContext {
            request,
            site: &context,
        };
        let response = match resolution {
            Resolution::Page(props) => {
                laravel::head::merge(props.seo.head(&props.alternates));
                let mut response = self.render(renderer.as_ref(), &cx, &props).await?;
                if props.preview.is_some() {
                    preview_headers(&mut response, self.sites.admin_origin());
                }
                response
            }
            Resolution::Redirect { location, status } => Response::new("")
                .with_status(status.code())
                .with_header(header::LOCATION, location),
            Resolution::NotFound => {
                self.not_found(renderer.as_ref(), &cx, token.is_some())
                    .await?
            }
            Resolution::Forbidden => return Err(laravel::abort(403)),
        };
        Ok(if method == Method::HEAD {
            without_body(response)
        } else {
            response
        })
    }

    /// A page through the renderer, with the page its route or page handler names, else the page
    /// of its content type.
    async fn render(
        &self,
        renderer: &dyn Renderer,
        cx: &RenderContext<'_>,
        props: &LeafProps,
    ) -> laravel::Result<Response> {
        let content_type = &props.leaf.content_type;
        let Some(def) = self.schema.content_type(content_type) else {
            return Err(internal(Error::new(
                ErrorKind::Internal,
                format!("the content type `{content_type}` of a page is not registered"),
                ErrorData::None,
            )));
        };
        // A route's or a page handler's page, else the content type's.
        let page = match &props.page {
            Some(page) => renderer.page_name(content_type, Some(page)),
            None => Delivery::page_of(renderer, def),
        };
        renderer.render(cx, &page, props).await.map_err(internal)
    }

    /// A published error leaf uses its normal renderer, without resolving another request
    /// or invoking a page handler that could redirect or return NotFound again.
    async fn not_found(
        &self,
        renderer: &dyn Renderer,
        cx: &RenderContext<'_>,
        preview: bool,
    ) -> laravel::Result<Response> {
        let site = &cx.site.site;
        if !preview
            && let Some(path) = self.delivery.not_found_path(site)
            && let Some(stored) = self.answering(site, path).await.map_err(internal)?
        {
            let mut props = self
                .builder
                .live_page(site, stored)
                .await
                .map_err(internal)?;
            props.seo.robots = Some(super::seo::NO_INDEX.to_owned());
            laravel::head::merge(props.seo.head(&props.alternates));
            let response = self.render(renderer, cx, &props).await?;
            return Ok(response
                .with_status(404)
                .with_header("x-robots-tag", "noindex"));
        }

        let Some(page) = self.delivery.not_found_page_name(renderer) else {
            return Err(laravel::abort(404));
        };
        let props = self
            .builder
            .not_found(&cx.site.site)
            .await
            .map_err(internal)?;
        match renderer.render_not_found(cx, &page, &props).await {
            Ok(response) => Ok(response.with_status(404)),
            Err(error) => {
                as_internal(error).report_cause();
                Err(laravel::abort(404))
            }
        }
    }
}

/// Whether a test-mode fault keeps a client-merge preview page from announcing that it is ready:
/// an armed fault for `preview.handshake` is used up by this page. Its status and delay are
/// ignored.
fn handshake_fault() -> bool {
    #[cfg(feature = "testing")]
    if crate::testing::faults::take(HANDSHAKE_FAULT).is_some() {
        return true;
    }
    false
}

/// The headers of a preview page, set after the renderer returned: a CSP whose one
/// `frame-ancestors` directive allows the site itself and the admin origin,
/// `X-Robots-Tag: noindex` and `Referrer-Policy: no-referrer`.
/// `X-Frame-Options` is left to the framework, which adds `SAMEORIGIN` to every response that has
/// none; browsers follow `frame-ancestors` over it.
fn preview_headers(response: &mut Response, admin_origin: &str) {
    let headers = response.headers_mut();
    let policies: Vec<String> = headers
        .get_all(header::CONTENT_SECURITY_POLICY)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .map(str::to_owned)
        .collect();
    let frame_ancestors = format!("{FRAME_ANCESTORS} 'self' {admin_origin}");
    let policies = with_frame_ancestors(&policies, &frame_ancestors);
    headers.remove(header::CONTENT_SECURITY_POLICY);
    for policy in policies {
        if let Ok(value) = header::HeaderValue::from_str(&policy) {
            headers.append(header::CONTENT_SECURITY_POLICY, value);
        }
    }
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::HeaderName::from_static("x-robots-tag"),
        header::HeaderValue::from_static("noindex"),
    );
}

/// The policies with exactly one `frame-ancestors` directive, `directive`: it replaces the first
/// existing directive of that name in place, every other one is dropped, and without one it is
/// appended to the first policy; no policy at all gives a policy of the directive alone.
fn with_frame_ancestors(policies: &[String], directive: &str) -> Vec<String> {
    if policies.is_empty() {
        return vec![directive.to_owned()];
    }
    let mut placed = false;
    let mut out = Vec::with_capacity(policies.len());
    for policy in policies {
        let mut directives: Vec<&str> = Vec::new();
        for part in policy
            .split(';')
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            let name = part.split_ascii_whitespace().next().unwrap_or("");
            if name.eq_ignore_ascii_case(FRAME_ANCESTORS) {
                if !placed {
                    directives.push(directive);
                    placed = true;
                }
            } else {
                directives.push(part);
            }
        }
        out.push(directives);
    }
    if !placed {
        out[0].push(directive);
    }
    out.into_iter()
        .filter(|directives| !directives.is_empty())
        .map(|directives| directives.join("; "))
        .collect()
}

/// The handler of the fallback route.
async fn site_fallback(request: Request) -> laravel::Result<Response> {
    let token = request.uri().query().and_then(preview_token);
    let result = async {
        let handler = laravel::resolve::<SiteHandler>().await?;
        handler.serve(&request, token.as_deref()).await
    }
    .await;
    match result {
        Ok(response) => {
            let policy = cache_control(response.status().as_u16(), token.is_some());
            Ok(response.with_header(header::CACHE_CONTROL, policy))
        }
        Err(error) => {
            let policy = cache_control(error.status().as_u16(), token.is_some());
            Err(error.with_header(header::CACHE_CONTROL, policy))
        }
    }
}

/// Whether a web request goes to the site handler's fallback route. The framework exposes a
/// fallback's handler name but does not match it with route_is.
pub(super) fn is_site_fallback(request: &Request) -> bool {
    request
        .current_route()
        .is_some_and(|route| route.handler() == std::any::type_name_of_val(&site_fallback))
}

/// A web middleware can replace a redirect with a new response, or answer a stale
/// client before the handler runs. Supply the missing policy on the way out.
#[middleware]
async fn ensure_page_cache(request: Request, next: Next) -> Response {
    if !is_site_fallback(&request) {
        return next.run(request).await;
    }
    let uri = request.uri().clone();
    let response = next.run(request).await;
    if response.headers().contains_key(header::CACHE_CONTROL) {
        return response;
    }
    let preview = uri.query().and_then(preview_token).is_some();
    let policy = cache_control(response.status().as_u16(), preview);
    response.with_header(header::CACHE_CONTROL, policy)
}

/// One URL can serve HTML and a JSON page object. Neither belongs in a shared cache.
fn cache_control(status: u16, preview: bool) -> &'static str {
    match status {
        403 => "no-store",
        404 if preview => "no-store",
        500.. => "private, no-store",
        _ if preview => "private, no-store",
        _ => "private, no-cache",
    }
}

/// Keep the app's other web middleware on the site fallbacks, without starting
/// a session or issuing a CSRF cookie on a public GET or HEAD. With an embed field in the
/// schema, a policy of the site also allows the providers' players.
pub(crate) fn register(app: &mut Registrar, sites: &SiteRegistry, schema: &SchemaDescription) {
    let mut domains: Vec<String> = sites
        .sites()
        .filter_map(|site| crate::site::route_domain(site.origin()))
        .collect();
    domains.sort();
    domains.dedup();
    app.middleware().web(|web| {
        web.prepend(ensure_page_cache);
        if can_embed(schema) {
            web.prepend(allow_players);
        }
    });
    app.routing().web(move |router: &mut Router| {
        router
            .without_middleware::<StartSession>()
            .without_middleware::<PreventRequestForgery>()
            .group(|router| {
                for domain in &domains {
                    router.domain(domain).group(|router| {
                        router.fallback(site_fallback);
                    });
                }
                router.fallback(site_fallback);
            });
    });
}

/// The value of the `token` parameter of a query string, percent-decoded; the first one when the
/// parameter repeats.
fn preview_token(query: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(name, _)| name == "token")
        .map(|(_, value)| value.into_owned())
}

/// A location with the request's query string, when it has one and the location has none.
fn with_query(location: &str, query: Option<&str>) -> String {
    match query {
        Some(query) if !query.is_empty() && !location.contains('?') => {
            match location.split_once('#') {
                Some((before, fragment)) => format!("{before}?{query}#{fragment}"),
                None => format!("{location}?{query}"),
            }
        }
        _ => location.to_owned(),
    }
}

/// An error of the props, an extension or the renderer: an `internal` error, status 500, whose
/// cause goes to the log.
fn internal(error: Error) -> laravel::Error {
    as_internal(error).into_http()
}

/// The error as an `internal` one, its message kept as the cause.
fn as_internal(error: Error) -> Error {
    if error.kind == ErrorKind::Internal {
        error
    } else {
        Error::new(
            ErrorKind::Internal,
            format!("the site handler failed: {}", error.message),
            ErrorData::None,
        )
    }
}

/// The response with its status and headers and an empty body: the answer to `HEAD`.
fn without_body(mut response: Response) -> Response {
    *response.body_mut() = Body::empty();
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_goes_before_a_fragment_and_never_twice() {
        assert_eq!(with_query("/about", Some("utm=1")), "/about?utm=1");
        assert_eq!(with_query("/about", Some("")), "/about");
        assert_eq!(with_query("/about", None), "/about");
        assert_eq!(with_query("/a#top", Some("x=1")), "/a?x=1#top");
        assert_eq!(with_query("/a?y=2", Some("x=1")), "/a?y=2");
    }

    #[test]
    fn a_preview_policy_has_exactly_one_frame_ancestors_directive() {
        let ours = "frame-ancestors 'self' https://admin.test";
        let cases: [(&[&str], &[&str]); 5] = [
            (&[], &[ours]),
            (
                &["default-src 'self'; frame-ancestors 'none'"],
                &["default-src 'self'; frame-ancestors 'self' https://admin.test"],
            ),
            (
                &["default-src 'self'"],
                &["default-src 'self'; frame-ancestors 'self' https://admin.test"],
            ),
            (
                &["Frame-Ancestors 'none'; img-src *; frame-ancestors x;"],
                &["frame-ancestors 'self' https://admin.test; img-src *"],
            ),
            (
                &["img-src *", "frame-ancestors 'none'"],
                &["img-src *", "frame-ancestors 'self' https://admin.test"],
            ),
        ];
        for (policies, expected) in cases {
            let policies: Vec<String> = policies.iter().map(|p| (*p).to_owned()).collect();
            assert_eq!(
                with_frame_ancestors(&policies, ours),
                expected,
                "{policies:?}"
            );
        }
    }

    #[test]
    fn the_token_is_the_decoded_value_of_its_parameter() {
        assert_eq!(preview_token("token=v1.a"), Some("v1.a".to_owned()));
        assert_eq!(preview_token("x=1&token="), Some(String::new()));
        assert_eq!(preview_token("x=1&token"), Some(String::new()));
        assert_eq!(preview_token("token=a%2Eb"), Some("a.b".to_owned()));
        assert_eq!(preview_token("tokens=1"), None);
        assert_eq!(preview_token(""), None);
    }
}
