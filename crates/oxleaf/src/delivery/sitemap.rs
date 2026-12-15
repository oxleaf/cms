//! The sitemap of every site: `GET {prefix}/sitemap.xml` and its numbered pages.
//!
//! The index is an exact route. The router cannot constrain a parameter to a positive integer
//! followed by ".xml". On a rendered site, recognize numbered pages before routing so legacy
//! names can still reach site redirects. Without a site fallback a system route serves the pages.

use std::collections::BTreeMap;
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
use crate::action::Error;
use crate::query::{SystemKey, TreeSet};
use crate::schema::SchemaDescription;
use crate::site::{Site, SiteRegistry};
use crate::storage::Storage;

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
}

#[laravel::container::singleton]
async fn sitemaps(
    storage: Arc<dyn Storage>,
    schema: Arc<SchemaDescription>,
    delivery: Arc<Delivery>,
) -> laravel::Result<Sitemaps> {
    Ok(Sitemaps {
        storage,
        schema,
        delivery,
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
        let total = if routable.is_empty() {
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
        let entries = if routable.is_empty() {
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
            })
            .collect())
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
    let mut xml =
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"{NAMESPACE}\">\n");
    for entry in entries {
        let _ = write!(
            xml,
            "<url><loc>{}</loc>",
            quick_xml::escape::escape(&entry.loc)
        );
        if let Some(at) = entry.lastmod {
            let _ = write!(xml, "<lastmod>{}</lastmod>", whole_seconds(at));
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
        }]);
        assert!(
            xml.contains("<loc>http://a.test/a&amp;b&lt;c&gt;</loc>"),
            "{xml}"
        );
    }
}
