//! The sitemap of every site: `GET {prefix}/sitemap.xml` and its numbered pages.
//!
//! The index is an exact route. The router cannot constrain a parameter to a positive integer
//! followed by ".xml". On a rendered site, recognize numbered pages before routing so legacy
//! names can still reach site redirects. Without a site fallback a system route serves the pages.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use laravel::container::Registrar;
use laravel::http::middleware::CacheHeaders;
use laravel::http::{Method, Next, Request, Response, header, middleware};
use laravel::routing::Router;
use laravel::time::{Timestamp, ToSpan as _};
use serde_json::Value;

use super::plan::seo_field;
use super::renderer::Delivery;
use super::routes::join_path;
use crate::action::Error;
use crate::id::LeafId;
use crate::query::{SystemKey, TreeSet};
use crate::schema::SchemaDescription;
use crate::site::{Site, SiteRegistry};
use crate::storage::{Reader, Storage};

/// The sitemap's path within a site.
const SITEMAP: &str = "/sitemap.xml";

/// What a page path within a site starts with: `/sitemap-` followed by `{n}.xml`.
const PAGE_PREFIX: &str = "/sitemap-";

/// The namespace of a sitemap and a sitemap index.
const NAMESPACE: &str = "http://www.sitemaps.org/schemas/sitemap/0.9";

/// The content type of every answer.
const CONTENT_TYPE: &str = "application/xml; charset=utf-8";

/// Builds the sitemaps from storage. A container service of every app.
pub(crate) struct Sitemaps {
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
    delivery: Arc<Delivery>,
    sites: Arc<SiteRegistry>,
    reader: Reader,
}

#[laravel::container::singleton]
async fn sitemaps(
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
    delivery: Arc<Delivery>,
    sites: Arc<SiteRegistry>,
    container: laravel::container::Container,
) -> laravel::Result<Sitemaps> {
    Ok(Sitemaps {
        storage,
        schema,
        delivery,
        sites,
        reader: crate::install::storage_reader(&container).await?,
    })
}

/// Which document a path within a site asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    /// `/sitemap.xml`.
    Root,
    /// `/sitemap-{n}.xml`.
    Page(u64),
}

/// One `<url>` of a sitemap.
struct Entry {
    loc: String,
    lastmod: Option<Timestamp>,
    alternates: Vec<(String, String)>,
}

/// One slot before the owner's no-index rule. Route name and parameter position
/// identify the same route across translated paths.
struct Slot<'a> {
    owner: LeafId,
    route: Option<(&'a str, usize)>,
    lastmod: Option<Timestamp>,
    has_seo: bool,
}

impl Sitemaps {
    /// The XML of a document of a site's sitemap, or `None` when the site has no such document.
    async fn document(&self, site: &Site, asked: Asked) -> Result<Option<String>, Error> {
        let routable: Vec<&str> = self
            .schema
            .content_types()
            .iter()
            .filter(|def| def.routable)
            .map(|def| def.handle.as_str())
            .collect();
        let size = self.delivery.sitemap_size() as u64;
        let routes = self
            .delivery
            .route_table()
            .types
            .iter()
            .flat_map(|ty| &ty.routes)
            .any(|route| {
                route.in_sitemap
                    && route.pattern(site).is_some_and(|pattern| {
                        pattern.is_literal() || !route.sitemap_params.is_empty()
                    })
            });
        let slots = if routes {
            Some(self.slots(site, &routable).await?)
        } else {
            None
        };
        let total = if let Some(paths) = &slots {
            paths.len() as u64
        } else if routable.is_empty() {
            0
        } else {
            self.query(site, &routable).count(&self.storage).await?
        };
        let pages = total.div_ceil(size);
        let range = match asked {
            Asked::Root if total > size => return Ok(Some(index(site, pages))),
            Asked::Root => None,
            Asked::Page(n) if total > size && n <= pages => Some((n - 1) * size),
            Asked::Page(_) => return Ok(None),
        };
        let entries = if let Some(paths) = slots {
            let page = paths
                .into_iter()
                .skip(range.unwrap_or(0) as usize)
                .take(size as usize)
                .collect();
            self.route_entries(site, &routable, page).await?
        } else if routable.is_empty() {
            Vec::new()
        } else {
            self.entries(site, &routable, range.map(|offset| (offset, size)))
                .await?
        };
        Ok(Some(urlset(&entries)))
    }

    /// The published leaves of the site that answer their paths, in path order.
    fn query(
        &self,
        site: &Site,
        routable: &[&str],
    ) -> crate::query::LeafQuery<crate::schema::Fields> {
        crate::query::leaves()
            .site(site)
            .published()
            .in_tree(TreeSet::SiteTree)
            .content_types(routable)
    }

    /// The entries of the leaves at the positions of `range` (offset, count), or of every leaf,
    /// without those whose first `Seo` field hides them from search engines.
    async fn entries(
        &self,
        site: &Site,
        routable: &[&str],
        range: Option<(u64, u64)>,
    ) -> Result<Vec<Entry>, Error> {
        let mut query = self
            .query(site, routable)
            .order_by_system(SystemKey::Path, false);
        if let Some((offset, count)) = range {
            query = query
                .offset(u32::try_from(offset).unwrap_or(u32::MAX))
                .limit(u32::try_from(count).unwrap_or(u32::MAX));
        }
        let seo_fields: BTreeMap<&str, Option<&str>> = self
            .schema
            .content_types()
            .iter()
            .map(|def| (def.handle.as_str(), seo_field(def)))
            .collect();
        let leaves = query.get(&self.storage).await?;
        Ok(leaves
            .into_iter()
            .filter(|leaf| {
                let hidden = seo_fields
                    .get(leaf.content_type.as_str())
                    .copied()
                    .flatten()
                    .and_then(|handle| leaf.fields.get(handle))
                    .and_then(|seo| seo.get("no_index"));
                hidden != Some(&Value::Bool(true))
            })
            .map(|leaf| Entry {
                loc: site.url(&leaf.path),
                lastmod: leaf.published_at,
                alternates: Vec::new(),
            })
            .collect())
    }
    /// Count real paths and their concrete routes together, before cutting a page.
    /// Use the same candidate order as SiteHandler and never let a route hide a leaf.
    async fn slots<'a>(
        &'a self,
        site: &Site,
        routable: &[&str],
    ) -> Result<BTreeMap<String, Slot<'a>>, Error> {
        let table = self.delivery.route_table();
        let leaves = self.query(site, routable).summaries(&self.storage).await?;
        let owners: HashMap<_, _> = leaves
            .iter()
            .filter_map(|leaf| Some((leaf.path.as_deref()?, leaf.content_type.as_str())))
            .collect();
        let redirects: HashSet<_> =
            super::redirects::store::of_site(&self.reader.exec(), site.handle())
                .await?
                .into_iter()
                .map(|redirect| redirect.from)
                .collect();
        let mut paths = BTreeMap::new();
        for leaf in &leaves {
            let Some(path) = leaf.path.as_deref() else {
                continue;
            };
            let has_seo = self
                .schema
                .content_type(&leaf.content_type)
                .and_then(seo_field)
                .is_some();
            let slot = |route| Slot {
                owner: leaf.id,
                route,
                lastmod: leaf.published_at,
                has_seo,
            };
            paths.insert(path.to_owned(), slot(None));
            let Some(routes) = table.of(&leaf.content_type) else {
                continue;
            };
            for route in &routes.routes {
                let Some(pattern) = route.pattern(site).filter(|_| route.in_sitemap) else {
                    continue;
                };
                let literal = serde_json::Map::new();
                let params = if pattern.is_literal() {
                    std::slice::from_ref(&literal)
                } else {
                    &route.sitemap_params
                };
                for (index, values) in params.iter().enumerate() {
                    let Some(suffix) = pattern.format(values) else {
                        continue;
                    };
                    let url = join_path(path, &suffix);
                    if owners.contains_key(url.as_str()) || redirects.contains(&url) {
                        continue;
                    }
                    let candidates = table.candidates(site, &url);
                    let winner = candidates.iter().find(|candidate| {
                        owners.get(candidate.owner_path.as_str()) == Some(&candidate.content_type)
                    });
                    if winner.is_some_and(|candidate| {
                        candidate.owner_path == path && candidate.route.name == route.name
                    }) {
                        paths
                            .entry(url)
                            .or_insert_with(|| slot(Some((route.name.as_str(), index))));
                    }
                }
            }
        }
        Ok(paths)
    }

    /// Fetch documents only for owners on the requested page with a SEO field.
    async fn hidden(
        &self,
        site: &Site,
        paths: &BTreeMap<String, Slot<'_>>,
    ) -> Result<HashSet<LeafId>, Error> {
        let ids: HashSet<_> = paths
            .values()
            .filter(|slot| slot.has_seo)
            .map(|slot| slot.owner)
            .collect();
        let mut hidden = HashSet::new();
        for batch in ids.into_iter().collect::<Vec<_>>().chunks(1_000) {
            for leaf in crate::query::leaves()
                .site(site)
                .ids(batch)
                .get(&self.storage)
                .await?
            {
                let field = self
                    .schema
                    .content_type(&leaf.content_type)
                    .and_then(seo_field);
                if field
                    .and_then(|key| leaf.fields.get(key))
                    .and_then(|seo| seo.get("no_index"))
                    == Some(&Value::Bool(true))
                {
                    hidden.insert(leaf.id);
                }
            }
        }
        Ok(hidden)
    }

    async fn route_entries(
        &self,
        site: &Site,
        routable: &[&str],
        paths: BTreeMap<String, Slot<'_>>,
    ) -> Result<Vec<Entry>, Error> {
        let hidden = self.hidden(site, &paths).await?;
        let mut entries = Vec::new();
        let mut routes = HashMap::new();
        for (path, slot) in paths {
            if hidden.contains(&slot.owner) {
                continue;
            }
            if let Some(route) = slot.route {
                routes.insert((slot.owner, route), entries.len());
            }
            entries.push(Entry {
                loc: site.url(&path),
                lastmod: slot.lastmod,
                alternates: Vec::new(),
            });
        }
        if routes.is_empty() {
            return Ok(entries);
        }
        if let Some(group) = self.sites.group_of(site.handle()) {
            for other in group.sites() {
                if other == site {
                    for &index in routes.values() {
                        let entry = &mut entries[index];
                        entry
                            .alternates
                            .push((site.locale().to_owned(), entry.loc.clone()));
                    }
                    continue;
                }
                let mut candidates = self.slots(other, routable).await?;
                candidates.retain(|_, slot| {
                    slot.route
                        .is_some_and(|route| routes.contains_key(&(slot.owner, route)))
                });
                let hidden = self.hidden(other, &candidates).await?;
                for (path, slot) in candidates {
                    if !hidden.contains(&slot.owner)
                        && let Some(route) = slot.route
                        && let Some(&index) = routes.get(&(slot.owner, route))
                    {
                        entries[index]
                            .alternates
                            .push((other.locale().to_owned(), other.url(&path)));
                    }
                }
            }
        }
        Ok(entries)
    }
}

/// Which document a path within a site asks for, or `None` when it names none.
fn asked(path: &str) -> Option<Asked> {
    if path == SITEMAP {
        return Some(Asked::Root);
    }
    let number = path.strip_prefix(PAGE_PREFIX)?.strip_suffix(".xml")?;
    let mut digits = number.bytes();
    let first = digits.next()?;
    if !(b'1'..=b'9').contains(&first) || !digits.all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    number.parse().ok().map(Asked::Page)
}

/// A `urlset` of the entries.
fn urlset(entries: &[Entry]) -> String {
    let xhtml = if entries.iter().any(|entry| !entry.alternates.is_empty()) {
        r#" xmlns:xhtml="http://www.w3.org/1999/xhtml""#
    } else {
        ""
    };
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"{NAMESPACE}\"{xhtml}>\n"
    );
    for entry in entries {
        let _ = write!(
            xml,
            "<url><loc>{}</loc>",
            quick_xml::escape::escape(&entry.loc)
        );
        if let Some(at) = entry.lastmod {
            let _ = write!(xml, "<lastmod>{}</lastmod>", whole_seconds(at));
        }
        for (locale, href) in &entry.alternates {
            let _ = write!(
                xml,
                r#"<xhtml:link rel="alternate" hreflang="{}" href="{}"/>"#,
                quick_xml::escape::escape(locale),
                quick_xml::escape::escape(href)
            );
        }
        xml.push_str("</url>\n");
    }
    xml.push_str("</urlset>\n");
    xml
}

/// A `sitemapindex` of `pages` pages of the site.
fn index(site: &Site, pages: u64) -> String {
    let base = site.url("/");
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<sitemapindex xmlns=\"{NAMESPACE}\">\n"
    );
    for page in 1..=pages {
        let loc = format!("{base}sitemap-{page}.xml");
        let _ = writeln!(
            xml,
            "<sitemap><loc>{}</loc></sitemap>",
            quick_xml::escape::escape(&loc)
        );
    }
    xml.push_str("</sitemapindex>\n");
    xml
}

/// A time in UTC with whole seconds: `2026-11-10T09:05:00Z`.
fn whole_seconds(at: Timestamp) -> String {
    let second = Timestamp::from_second(at.as_second()).unwrap_or(at);
    format!("{second:.0}")
}

/// Publicly cacheable XML must bypass the app's web middleware, including the renderer's and the
/// session's, so it sets no cookie.
#[middleware]
pub(crate) async fn numbered_sitemap(request: Request, next: Next) -> laravel::Result<Response> {
    if matches!(*request.method(), Method::GET | Method::HEAD)
        && request.path().contains(PAGE_PREFIX)
        && let Some(context) = crate::site::current()
        && let Some(page @ Asked::Page(_)) = asked(&context.path)
    {
        let xml = response(&request, &context.site, page).await?;
        return Ok(xml.with_header(header::CACHE_CONTROL, "public, max-age=300"));
    }
    Ok(next.run(request).await)
}

async fn sitemap(request: Request) -> laravel::Result<Response> {
    let context = crate::site::current().ok_or_else(|| laravel::abort(404))?;
    let asked = asked(&context.path).ok_or_else(|| laravel::abort(404))?;
    response(&request, &context.site, asked).await
}

async fn response(request: &Request, site: &Site, asked: Asked) -> laravel::Result<Response> {
    let sitemaps = laravel::resolve::<Sitemaps>().await?;
    let document = sitemaps
        .document(site, asked)
        .await
        .map_err(|error| error.concealed().into_http())?;
    let Some(document) = document else {
        return Err(laravel::abort(404));
    };
    let body = if request.method() == Method::HEAD {
        String::new()
    } else {
        document
    };
    Ok(Response::new(body).with_header(header::CONTENT_TYPE, CONTENT_TYPE))
}

/// Register the exact route for every prefix, with or without a renderer.
pub(crate) fn register(app: &mut Registrar, sites: &SiteRegistry, has_renderer: bool) {
    let mut domains: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut prefixes: Vec<String> = Vec::new();
    for site in sites.sites() {
        let prefix = site.prefix().to_owned();
        if let Some(domain) = crate::site::route_domain(site.origin()) {
            let of_domain = domains.entry(domain).or_default();
            if !of_domain.contains(&prefix) {
                of_domain.push(prefix.clone());
            }
        }
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    app.routing().routes(move |router: &mut Router| {
        for (domain, prefixes) in &domains {
            router.domain(domain).group(|router| {
                for prefix in prefixes {
                    routes(router, prefix);
                }
            });
        }
        for prefix in &prefixes {
            routes(router, prefix);
            if !has_renderer {
                router
                    .get(&format!("{prefix}{PAGE_PREFIX}{{page}}"), sitemap)
                    .middleware(CacheHeaders::new().public().max_age(5.minutes()));
            }
        }
    });
}

fn routes(router: &mut Router, prefix: &str) {
    router
        .get(&format!("{prefix}{SITEMAP}"), sitemap)
        .middleware(CacheHeaders::new().public().max_age(5.minutes()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sitemap_and_numbered_pages_are_asked_for() {
        assert_eq!(asked("/sitemap.xml"), Some(Asked::Root));
        assert_eq!(asked("/sitemap-1.xml"), Some(Asked::Page(1)));
        assert_eq!(asked("/sitemap-120.xml"), Some(Asked::Page(120)));
        for path in [
            "/sitemap-0.xml",
            "/sitemap-01.xml",
            "/sitemap-.xml",
            "/sitemap-1",
            "/sitemap-1.xml.gz",
            "/sitemap-a.xml",
            "/sitemap-+1.xml",
            "/sitemap-99999999999999999999999.xml",
            "/sitemap.xml/",
            "/other.xml",
        ] {
            assert_eq!(asked(path), None, "{path}");
        }
    }

    #[test]
    fn a_lastmod_has_whole_seconds_in_utc() {
        let at: Timestamp = "2026-11-10T09:05:00.789Z".parse().expect("a time");
        assert_eq!(whole_seconds(at), "2026-11-10T09:05:00Z");
    }

    #[test]
    fn a_loc_is_escaped() {
        let xml = urlset(&[Entry {
            loc: "http://a.test/a&b<c>".to_owned(),
            lastmod: None,
            alternates: Vec::new(),
        }]);
        assert!(
            xml.contains("<loc>http://a.test/a&amp;b&lt;c&gt;</loc>"),
            "{xml}"
        );
    }
}
