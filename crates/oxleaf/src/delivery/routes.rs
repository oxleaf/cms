//! Leaf routes and page handlers: the paths a page serves beyond its own URL, and the request-aware
//! logic that answers a page and its routes (delivery.md 2.9).
//!
//! A content type registers its routes on the value `Oxleaf::renderer` returns:
//!
//! ```ignore
//! ox.renderer(renderer).routes("product", |routes| {
//!     routes.route("quote", "quote").locale("nl", "offerte").page("ProductQuote");
//!     routes.route("gallery", "photos/{number:int}");
//!     routes.handler(|cx, props| Box::pin(async move { Ok(PageOutcome::render(props)) }));
//! });
//! ```
//!
//! A pattern is one or more segments separated by `/`. A segment holds literal text (lowercase
//! letters, digits, `-`, `.`, `_`, `~`) and captures: `{name}` and `{name:slug}` take a slug,
//! `{name:int}` a non-negative integer without leading zeros. Two captures in one segment need
//! literal text between them. A route answers a path that is its owner page's path followed by
//! the route's pattern for the site; a page's own URL is answered by the content type's page
//! handler.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Serialize;
use serde_json::{Map, Value};

use super::BoxFuture;
use super::builder::PropsBuilder;
use super::handler::RedirectStatus;
use super::props::{AssetRef, LeafProps, LeafRef};
use crate::action::Error;
use crate::id::{AssetId, LeafId};
use crate::site::Site;
use crate::storage::Variant;

/// The most digits of an `int` capture: every such value fits in a `u64`.
const MAX_INT_DIGITS: usize = 18;

/// What a page handler answers.
pub trait PageHandler: Send + Sync + 'static {
    /// The answer for a page (`cx.route()` is `None`) or one of its routes, from the props of
    /// the owner page as the site handler built them.
    fn handle<'a>(
        &'a self,
        cx: &'a PageContext<'a>,
        props: LeafProps,
    ) -> BoxFuture<'a, Result<PageOutcome, Error>>;
}

/// A closure that returns its future boxed is a page handler:
/// `.handler(|cx, props| Box::pin(async move { Ok(PageOutcome::render(props)) }))`.
impl<F> PageHandler for F
where
    F: for<'a> Fn(&'a PageContext<'a>, LeafProps) -> BoxFuture<'a, Result<PageOutcome, Error>>
        + Send
        + Sync
        + 'static,
{
    fn handle<'a>(
        &'a self,
        cx: &'a PageContext<'a>,
        props: LeafProps,
    ) -> BoxFuture<'a, Result<PageOutcome, Error>> {
        self(cx, props)
    }
}

/// The answer of a page handler.
#[derive(Debug)]
pub enum PageOutcome {
    /// Render these props, with `page` instead of the route's or the content type's page.
    Render {
        /// The props to render.
        props: Box<LeafProps>,
        /// The page to render them with; `None` keeps the route's or the content type's.
        page: Option<String>,
    },
    /// Redirect to `location`, a path on the same site or an absolute URL.
    Redirect {
        /// Where the redirect points.
        location: String,
        /// 301 or 302.
        status: RedirectStatus,
    },
    /// Answer with the site's not-found page.
    NotFound,
}

impl PageOutcome {
    /// Render the props with the route's or the content type's page.
    #[must_use]
    pub fn render(props: LeafProps) -> PageOutcome {
        PageOutcome::Render {
            props: Box::new(props),
            page: None,
        }
    }

    /// Render the props with another page.
    #[must_use]
    pub fn render_page(page: &str, props: LeafProps) -> PageOutcome {
        PageOutcome::Render {
            props: Box::new(props),
            page: Some(page.to_owned()),
        }
    }

    /// A temporary redirect (302).
    #[must_use]
    pub fn redirect(location: &str) -> PageOutcome {
        PageOutcome::Redirect {
            location: location.to_owned(),
            status: RedirectStatus::Temporary,
        }
    }
}

/// What a page handler can read while it runs. It sees the site, the route and its parameters and
/// the query string, never cookies or other request headers: an answer that a cache may keep
/// depends on the origin, the path and the query alone (2.7).
pub struct PageContext<'a> {
    pub(crate) site: &'a Site,
    pub(crate) variant: Variant,
    pub(crate) route: Option<&'a RouteProps>,
    pub(crate) query: Option<&'a str>,
    pub(crate) builder: &'a PropsBuilder,
    pub(crate) routes: &'a RouteTable,
}

impl PageContext<'_> {
    /// The site of the request.
    #[must_use]
    pub fn site(&self) -> &Site {
        self.site
    }

    /// `Live`, or `Draft` in preview.
    #[must_use]
    pub fn variant(&self) -> Variant {
        self.variant
    }

    /// The route that answers; `None` for the page's own URL.
    #[must_use]
    pub fn route(&self) -> Option<&RouteProps> {
        self.route
    }

    /// A parameter of the route: a number for an `int` capture, a string for a slug.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&Value> {
        self.route.and_then(|route| route.params.get(name))
    }

    /// The raw query string of the request, without `?`.
    #[must_use]
    pub fn query(&self) -> Option<&str> {
        self.query
    }

    /// The first value of a query parameter, decoded.
    #[must_use]
    pub fn query_value(&self, name: &str) -> Option<String> {
        url::form_urlencoded::parse(self.query?.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }

    /// The leaves with their fields, as references resolve; unresolvable ids are left out and the
    /// input order is kept.
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub async fn leaf_refs(&self, ids: &[LeafId]) -> Result<Vec<LeafRef>, Error> {
        self.builder.leaf_refs(self.site, ids).await
    }

    /// The assets for the site; unresolvable ids are left out and the input order is kept.
    ///
    /// # Errors
    ///
    /// When storage fails.
    pub async fn asset_refs(&self, ids: &[AssetId]) -> Result<Vec<AssetRef>, Error> {
        self.builder.asset_refs(self.site, ids).await
    }

    /// The link to a route of a leaf on the current site: `href` is the leaf's own link as props
    /// carry it (`leaf.href`, a reference's `href`). `None` when the content type has no such
    /// route on the site or a parameter is missing or does not fit its capture.
    #[must_use]
    pub fn route_href(
        &self,
        content_type: &str,
        href: &str,
        name: &str,
        params: &Map<String, Value>,
    ) -> Option<String> {
        self.routes
            .route_href(self.site, content_type, href, name, params)
    }
}

/// The route that answers a request, as props carry it under `route`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RouteProps {
    /// The route's name.
    pub name: String,
    /// The captured parameters: numbers for `int` captures, strings for slugs.
    pub params: Map<String, Value>,
    /// The path within the site.
    pub path: String,
    /// The link to the route as the page carries it: the site's prefix and the path.
    pub href: String,
    /// The absolute URL.
    pub url: String,
}

/// The kind of value a capture takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Capture {
    Int,
    Slug,
}

impl Capture {
    /// The value of a matched piece of a path, or `None` when it does not fit.
    fn read(self, text: &str) -> Option<Value> {
        match self {
            Capture::Int => {
                let canonical = text == "0" || !text.starts_with('0');
                (canonical
                    && !text.is_empty()
                    && text.len() <= MAX_INT_DIGITS
                    && text.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| text.parse::<u64>().ok().map(Value::from))
                .flatten()
            }
            Capture::Slug => is_slug(text).then(|| Value::from(text)),
        }
    }

    /// The text of a parameter value, or `None` when it does not fit.
    fn write(self, value: &Value) -> Option<String> {
        let text = match value {
            Value::Number(number) => number.as_u64()?.to_string(),
            Value::String(text) => text.clone(),
            _ => return None,
        };
        self.read(&text).map(|_| text)
    }

    fn wire(self) -> &'static str {
        match self {
            Capture::Int => "int",
            Capture::Slug => "slug",
        }
    }
}

/// A slug as a route takes it: lowercase letters and digits in groups joined by single hyphens.
fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text.split('-').all(|group| {
            !group.is_empty()
                && group
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Literal(String),
    Capture(String, Capture),
}

/// A compiled route pattern.
#[derive(Clone, Debug)]
pub(crate) struct Pattern {
    source: String,
    segments: Vec<Vec<Part>>,
}

impl Pattern {
    /// Compiles a pattern, or says what is wrong with it.
    pub(crate) fn parse(text: &str) -> Result<Pattern, String> {
        if text.is_empty() {
            return Err("a route pattern is not empty".to_owned());
        }
        let mut names: Vec<String> = Vec::new();
        let mut segments = Vec::new();
        for segment in text.split('/') {
            if segment.is_empty() {
                return Err(format!(
                    "the pattern `{text}` has an empty segment, or starts or ends with /"
                ));
            }
            let parts = parse_segment(segment)
                .map_err(|problem| format!("the pattern `{text}`: {problem}"))?;
            for part in &parts {
                if let Part::Capture(name, _) = part {
                    if names.contains(name) {
                        return Err(format!("the pattern `{text}` captures `{name}` twice"));
                    }
                    names.push(name.clone());
                }
            }
            segments.push(parts);
        }
        Ok(Pattern {
            source: text.to_owned(),
            segments,
        })
    }

    /// The number of path segments the pattern takes.
    pub(crate) fn len(&self) -> usize {
        self.segments.len()
    }

    /// The captures, in order: name and kind.
    pub(crate) fn captures(&self) -> Vec<(String, &'static str)> {
        let mut captures: Vec<(String, &'static str)> = self
            .segments
            .iter()
            .flatten()
            .filter_map(|part| match part {
                Part::Capture(name, kind) => Some((name.clone(), kind.wire())),
                Part::Literal(_) => None,
            })
            .collect();
        captures.sort();
        captures
    }

    /// Whether the pattern has no capture.
    pub(crate) fn is_literal(&self) -> bool {
        self.segments
            .iter()
            .flatten()
            .all(|part| matches!(part, Part::Literal(_)))
    }

    /// The shape two patterns that would match the same paths share: literal text as written,
    /// a capture as its kind.
    pub(crate) fn shape(&self) -> String {
        self.segments
            .iter()
            .map(|parts| {
                parts
                    .iter()
                    .map(|part| match part {
                        Part::Literal(text) => text.clone(),
                        Part::Capture(_, kind) => format!("{{{}}}", kind.wire()),
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    /// How specific the pattern is, compared segment by segment: a literal segment ranks above
    /// a segment with literal text and a capture, which ranks above a bare capture.
    fn rank(&self) -> Vec<u8> {
        self.segments
            .iter()
            .map(|parts| {
                let literal = parts.iter().all(|part| matches!(part, Part::Literal(_)));
                let mixed = parts.iter().any(|part| matches!(part, Part::Literal(_)));
                u8::from(literal) * 2 + u8::from(mixed && !literal)
            })
            .collect()
    }

    /// The parameters when the segments match, `None` otherwise.
    pub(crate) fn matches(&self, segments: &[&str]) -> Option<Map<String, Value>> {
        if segments.len() != self.segments.len() {
            return None;
        }
        let mut found = Vec::new();
        for (parts, text) in self.segments.iter().zip(segments) {
            if !match_parts(parts, text, &mut found) {
                return None;
            }
        }
        Some(found.into_iter().collect())
    }

    /// The path suffix for these parameters (`quote`, `photos/2`), or `None` when one is missing
    /// or does not fit its capture.
    pub(crate) fn format(&self, params: &Map<String, Value>) -> Option<String> {
        let mut segments = Vec::with_capacity(self.segments.len());
        for parts in &self.segments {
            let mut segment = String::new();
            for part in parts {
                match part {
                    Part::Literal(text) => segment.push_str(text),
                    Part::Capture(name, kind) => segment.push_str(&kind.write(params.get(name)?)?),
                }
            }
            segments.push(segment);
        }
        Some(segments.join("/"))
    }
}

fn is_literal_char(character: char) -> bool {
    character.is_ascii_lowercase()
        || character.is_ascii_digit()
        || matches!(character, '-' | '.' | '_' | '~')
}

/// The parts of one segment of a pattern.
fn parse_segment(segment: &str) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut rest = segment;
    while !rest.is_empty() {
        if let Some(inner) = rest.strip_prefix('{') {
            let Some(end) = inner.find('}') else {
                return Err(format!("the capture in `{segment}` has no closing }}"));
            };
            let body = &inner[..end];
            let (name, kind) = match body.split_once(':') {
                None => (body, Capture::Slug),
                Some((name, "slug")) => (name, Capture::Slug),
                Some((name, "int")) => (name, Capture::Int),
                Some((_, kind)) => {
                    return Err(format!("`{kind}` is no capture kind; use int or slug"));
                }
            };
            if !name_is_valid(name) {
                return Err(format!(
                    "the capture name `{name}` must match ^[a-z][a-z0-9_]*$"
                ));
            }
            if matches!(parts.last(), Some(Part::Capture(..))) {
                return Err(format!(
                    "`{segment}` has two captures without literal text between them"
                ));
            }
            parts.push(Part::Capture(name.to_owned(), kind));
            rest = &inner[end + 1..];
        } else {
            let end = rest.find('{').unwrap_or(rest.len());
            let literal = &rest[..end];
            if let Some(bad) = literal
                .chars()
                .find(|character| !is_literal_char(*character))
            {
                return Err(format!("`{bad}` is not allowed in a route pattern"));
            }
            parts.push(Part::Literal(literal.to_owned()));
            rest = &rest[end..];
        }
    }
    Ok(parts)
}

fn name_is_valid(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Matches the parts of one segment against its text, trying the shortest capture first.
fn match_parts(parts: &[Part], text: &str, found: &mut Vec<(String, Value)>) -> bool {
    match parts.split_first() {
        None => text.is_empty(),
        Some((Part::Literal(literal), rest)) => text
            .strip_prefix(literal.as_str())
            .is_some_and(|tail| match_parts(rest, tail, found)),
        Some((Part::Capture(name, kind), rest)) => {
            for end in 1..=text.len() {
                if !text.is_char_boundary(end) {
                    continue;
                }
                let (head, tail) = text.split_at(end);
                let Some(value) = kind.read(head) else {
                    continue;
                };
                let mark = found.len();
                found.push((name.clone(), value));
                if match_parts(rest, tail, found) {
                    return true;
                }
                found.truncate(mark);
            }
            false
        }
    }
}

/// One named route of a content type.
#[derive(Clone)]
pub(crate) struct RouteDef {
    pub(crate) name: String,
    pub(crate) default: Option<Pattern>,
    pub(crate) in_sitemap: bool,
    pub(crate) sitemap_params: Vec<Map<String, Value>>,
    pub(crate) locales: Vec<(String, Pattern)>,
    pub(crate) sites: Vec<(String, Pattern)>,
    pub(crate) page: Option<String>,
    pub(crate) handler: Option<Arc<dyn PageHandler>>,
}

impl RouteDef {
    /// The pattern of the route on a site: the site's own, else the one of its exact locale, else
    /// the one of its base language, else the default. `None` when the route has none there.
    pub(crate) fn pattern(&self, site: &Site) -> Option<&Pattern> {
        let locale = site.locale();
        let base = locale.split('-').next().unwrap_or(locale);
        self.sites
            .iter()
            .find(|(handle, _)| handle == site.handle())
            .or_else(|| {
                self.locales
                    .iter()
                    .find(|(known, _)| known.eq_ignore_ascii_case(locale))
            })
            .or_else(|| {
                self.locales
                    .iter()
                    .find(|(known, _)| known.eq_ignore_ascii_case(base))
            })
            .map(|(_, pattern)| pattern)
            .or(self.default.as_ref())
    }

    /// A single literal segment can coincide with a real child's slug.
    pub(crate) fn matches_slug(&self, site: &Site, slug: &str) -> bool {
        self.pattern(site)
            .is_some_and(|pattern| pattern.source == slug)
    }

    /// Every pattern of the route.
    pub(crate) fn patterns(&self) -> impl Iterator<Item = &Pattern> {
        self.default
            .iter()
            .chain(self.locales.iter().map(|(_, pattern)| pattern))
            .chain(self.sites.iter().map(|(_, pattern)| pattern))
    }
}

/// The routes of one content type, as `Delivery::routes` collects them.
#[derive(Clone)]
pub struct LeafRoutes {
    pub(crate) content_type: String,
    pub(crate) handler: Option<Arc<dyn PageHandler>>,
    pub(crate) routes: Vec<RouteDef>,
    pub(crate) errors: Vec<String>,
}

impl LeafRoutes {
    pub(crate) fn new(content_type: &str) -> LeafRoutes {
        LeafRoutes {
            content_type: content_type.to_owned(),
            handler: None,
            routes: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// The page handler: it answers the page's own URL.
    pub fn handler(&mut self, handler: impl PageHandler) -> &mut Self {
        if self.handler.is_some() {
            self.errors.push(format!(
                "the content type `{}` has two page handlers",
                self.content_type
            ));
        }
        self.handler = Some(Arc::new(handler));
        self
    }

    /// A named route whose default pattern is `pattern`; an empty pattern gives the route no
    /// default, so it answers only on the sites and locales that name one.
    pub fn route(&mut self, name: &str, pattern: &str) -> RouteBuilder<'_> {
        if !name_is_valid(name) {
            self.errors.push(format!(
                "the route name `{name}` of `{}` must match ^[a-z][a-z0-9_]*$",
                self.content_type
            ));
        } else if self.routes.iter().any(|route| route.name == name) {
            self.errors.push(format!(
                "the route `{name}` of `{}` is registered twice",
                self.content_type
            ));
        }
        let default = if pattern.is_empty() {
            None
        } else {
            self.compile(name, pattern)
        };
        self.routes.push(RouteDef {
            name: name.to_owned(),
            default,
            in_sitemap: true,
            sitemap_params: Vec::new(),
            locales: Vec::new(),
            sites: Vec::new(),
            page: None,
            handler: None,
        });
        let index = self.routes.len() - 1;
        RouteBuilder {
            routes: self,
            index,
        }
    }

    fn compile(&mut self, name: &str, pattern: &str) -> Option<Pattern> {
        match Pattern::parse(pattern) {
            Ok(pattern) => Some(pattern),
            Err(problem) => {
                self.errors.push(format!(
                    "the route `{name}` of `{}`: {problem}",
                    self.content_type
                ));
                None
            }
        }
    }

    /// The route of a name.
    pub(crate) fn route_named(&self, name: &str) -> Option<&RouteDef> {
        self.routes.iter().find(|route| route.name == name)
    }
}

/// The options of one route.
pub struct RouteBuilder<'a> {
    routes: &'a mut LeafRoutes,
    index: usize,
}

impl RouteBuilder<'_> {
    /// The pattern on the sites of a locale: an exact locale (`nl-BE`) or a language (`nl`, which
    /// also serves `nl-BE` unless that has its own).
    #[must_use]
    pub fn locale(self, locale: &str, pattern: &str) -> Self {
        let name = self.routes.routes[self.index].name.clone();
        if let Some(pattern) = self.routes.compile(&name, pattern) {
            self.routes.routes[self.index]
                .locales
                .push((locale.to_owned(), pattern));
        }
        self
    }

    /// The pattern on one site, before its locale's.
    #[must_use]
    pub fn site(self, site: &str, pattern: &str) -> Self {
        let name = self.routes.routes[self.index].name.clone();
        if let Some(pattern) = self.routes.compile(&name, pattern) {
            self.routes.routes[self.index]
                .sites
                .push((site.to_owned(), pattern));
        }
        self
    }

    /// List this combination of captures in the sitemap for every published owner.
    /// Repeat for each combination, for example `.sitemap_params(json!({"page": 2}))`.
    #[must_use]
    pub fn sitemap_params(self, params: Value) -> Self {
        let route = &mut self.routes.routes[self.index];
        match params {
            Value::Object(params) => route.sitemap_params.push(params),
            _ => self.routes.errors.push(format!(
                "sitemap parameters of route `{}` must be an object",
                route.name
            )),
        }
        self
    }

    /// Keep a route out of the sitemap without disabling its links or handler.
    #[must_use]
    pub fn exclude_from_sitemap(self) -> Self {
        self.routes.routes[self.index].in_sitemap = false;
        self
    }

    /// The page the route renders with, instead of the content type's.
    #[must_use]
    pub fn page(self, page: &str) -> Self {
        self.routes.routes[self.index].page = Some(page.to_owned());
        self
    }

    /// The handler that answers the route.
    #[must_use]
    pub fn handler(self, handler: impl PageHandler) -> Self {
        self.routes.routes[self.index].handler = Some(Arc::new(handler));
        self
    }
}

/// A route that may answer a path: its owner page's path, the route and its parameters.
pub(crate) struct Candidate<'a> {
    pub(crate) owner_path: String,
    pub(crate) content_type: &'a str,
    pub(crate) route: &'a RouteDef,
    pub(crate) params: Map<String, Value>,
    /// The part of the request's path after the owner's path, without the leading `/`.
    pub(crate) suffix: String,
    rank: Vec<u8>,
}

/// Every content type's routes.
#[derive(Clone, Default)]
pub(crate) struct RouteTable {
    pub(crate) types: Vec<LeafRoutes>,
}

impl RouteTable {
    /// The routes of a content type.
    pub(crate) fn of(&self, content_type: &str) -> Option<&LeafRoutes> {
        self.types
            .iter()
            .find(|routes| routes.content_type == content_type)
    }

    /// The routes of a content type, created when it has none yet.
    pub(crate) fn entry(&mut self, content_type: &str) -> &mut LeafRoutes {
        if let Some(index) = self
            .types
            .iter()
            .position(|routes| routes.content_type == content_type)
        {
            return &mut self.types[index];
        }
        self.types.push(LeafRoutes::new(content_type));
        self.types
            .last_mut()
            .unwrap_or_else(|| unreachable!("just pushed"))
    }

    /// The routes that match the end of a path on a site, with their owner paths: for each
    /// content type and route whose pattern on the site matches the last segments of the path,
    /// one candidate; the owner path keeps at least the root. Ordered by the owner path, deepest
    /// first, then by how specific the pattern is.
    pub(crate) fn candidates<'a>(&'a self, site: &Site, path: &str) -> Vec<Candidate<'a>> {
        let segments: Vec<&str> = path.split('/').skip(1).filter(|s| !s.is_empty()).collect();
        let mut found = Vec::new();
        for routes in &self.types {
            for route in &routes.routes {
                let Some(pattern) = route.pattern(site) else {
                    continue;
                };
                let take = pattern.len();
                if take > segments.len() {
                    continue;
                }
                let split = segments.len() - take;
                let Some(params) = pattern.matches(&segments[split..]) else {
                    continue;
                };
                found.push(Candidate {
                    owner_path: format!("/{}", segments[..split].join("/")),
                    content_type: &routes.content_type,
                    route,
                    params,
                    suffix: segments[split..].join("/"),
                    rank: pattern.rank(),
                });
            }
        }
        found.sort_by(|a, b| {
            b.owner_path
                .len()
                .cmp(&a.owner_path.len())
                .then_with(|| b.rank.cmp(&a.rank))
        });
        found
    }

    /// The link to a route of a leaf whose own link is `href`.
    pub(crate) fn route_href(
        &self,
        site: &Site,
        content_type: &str,
        href: &str,
        name: &str,
        params: &Map<String, Value>,
    ) -> Option<String> {
        let suffix = self.suffix(site, content_type, name, params)?;
        Some(join_link(href, &suffix))
    }

    /// The suffix of a route on a site for these parameters.
    pub(crate) fn suffix(
        &self,
        site: &Site,
        content_type: &str,
        name: &str,
        params: &Map<String, Value>,
    ) -> Option<String> {
        self.of(content_type)?
            .route_named(name)?
            .pattern(site)?
            .format(params)
    }

    /// The selected patterns with captures, for generating links in the browser.
    pub(crate) fn captured_routes(
        &self,
        site: &Site,
        content_type: &str,
    ) -> BTreeMap<String, String> {
        self.of(content_type)
            .into_iter()
            .flat_map(|routes| &routes.routes)
            .filter_map(|route| {
                let pattern = route.pattern(site)?;
                (!pattern.is_literal()).then(|| (route.name.clone(), pattern.source.clone()))
            })
            .collect()
    }

    /// The links to the routes without captures of a page at `owner_path`, by route name.
    pub(crate) fn literal_routes(
        &self,
        site: &Site,
        content_type: &str,
        owner_path: &str,
    ) -> BTreeMap<String, String> {
        let Some(routes) = self.of(content_type) else {
            return BTreeMap::new();
        };
        routes
            .routes
            .iter()
            .filter_map(|route| {
                let pattern = route.pattern(site)?;
                if !pattern.is_literal() {
                    return None;
                }
                let suffix = pattern.format(&Map::new())?;
                Some((
                    route.name.clone(),
                    site.url_path(&join_path(owner_path, &suffix)),
                ))
            })
            .collect()
    }
}

/// A route's path: the owner's path, `/`, the suffix; below the root, `/` and the suffix.
pub(crate) fn join_path(owner_path: &str, suffix: &str) -> String {
    if owner_path == "/" {
        format!("/{suffix}")
    } else {
        format!("{owner_path}/{suffix}")
    }
}

/// A route's link or URL from the owner's: a link that ends with `/` (a site's root) takes the
/// suffix directly, another one after a `/`.
pub(crate) fn join_link(owner: &str, suffix: &str) -> String {
    if owner.ends_with('/') {
        format!("{owner}{suffix}")
    } else {
        format!("{owner}/{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(text: &str) -> Pattern {
        Pattern::parse(text).unwrap_or_else(|problem| panic!("{text}: {problem}"))
    }

    #[test]
    fn literals_and_captures_match_and_format_both_ways() {
        let page = pattern("p{page:int}");
        let params = page.matches(&["p12"]).expect("p12 matches");
        assert_eq!(params["page"], 12);
        assert_eq!(page.format(&params).as_deref(), Some("p12"));
        assert!(page.matches(&["p012"]).is_none());
        assert!(page.matches(&["p"]).is_none());

        let archive = pattern("archive/{year:int}/{month:int}");
        let params = archive
            .matches(&["archive", "2026", "12"])
            .expect("matches");
        assert_eq!(archive.format(&params).as_deref(), Some("archive/2026/12"));

        let named = pattern("{color}-{size}");
        let params = named.matches(&["dark-blue-xl"]).expect("matches");
        assert_eq!(params["color"], "dark");
        assert_eq!(params["size"], "blue-xl");
    }

    #[test]
    fn invalid_patterns_say_why() {
        for text in [
            "",
            "/quote",
            "quote/",
            "a//b",
            "Quote",
            "{a}{b}",
            "{a}/{a}",
            "{a:float}",
            "{A}",
            "{open",
            "a?b",
        ] {
            assert!(Pattern::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_literal_segment_ranks_above_a_capture() {
        assert!(pattern("new").rank() > pattern("{slug}").rank());
        assert!(pattern("p{page:int}").rank() > pattern("{slug}").rank());
    }

    #[test]
    fn links_join_at_the_root_and_below() {
        assert_eq!(join_path("/", "quote"), "/quote");
        assert_eq!(join_path("/chair", "quote"), "/chair/quote");
        assert_eq!(join_link("/nl/", "offerte"), "/nl/offerte");
        assert_eq!(
            join_link("https://x.test/chair", "quote"),
            "https://x.test/chair/quote"
        );
    }
}
