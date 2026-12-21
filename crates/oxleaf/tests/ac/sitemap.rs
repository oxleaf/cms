//! SITEMAP: the sitemap of every site, its entries, its pages and its boot option.
//!
//! The answers are parsed as XML with namespaces. Every test runs on both databases.

use laravel::http::{Next, Request, Response, header, middleware};
use oxleaf::editorial::DisableLeaf;
use oxleaf::testing::{Fixture, TestApp, TestResponse};
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;
use serde_json::json;

use crate::publish::{handle, leaf, publish_now, unpublish_now, update, version};
use crate::schemas::{delivery_mini, owned};

/// The origin of `demo-en` and `demo-nl` in the kit.
const ORIGIN: &str = "http://localhost:8000";

/// The namespace of a sitemap.
const NAMESPACE: &str = "http://www.sitemaps.org/schemas/sitemap/0.9";

/// A parsed sitemap or sitemap index.
#[derive(Debug)]
struct Sitemap {
    /// The local name of the root element.
    root: String,
    /// The namespace of the root element.
    namespace: Option<String>,
    /// Every `loc`, in order.
    locs: Vec<String>,
    /// The `lastmod` of every `url`, by its `loc`.
    lastmods: Vec<(String, Option<String>)>,
}

impl Sitemap {
    /// The `loc` values with `origin` removed.
    fn paths(&self, origin: &str) -> Vec<String> {
        self.locs
            .iter()
            .map(|loc| {
                loc.strip_prefix(origin)
                    .unwrap_or_else(|| panic!("{loc} is not on {origin}"))
                    .to_owned()
            })
            .collect()
    }

    /// The `lastmod` of the entry whose `loc` ends in `path`.
    fn lastmod(&self, path: &str) -> Option<&str> {
        self.lastmods
            .iter()
            .find(|(loc, _)| loc.ends_with(path))
            .unwrap_or_else(|| panic!("no entry for {path}: {self:#?}"))
            .1
            .as_deref()
    }
}

/// Parses a sitemap answer.
fn parse(body: &str) -> Sitemap {
    let mut reader = NsReader::from_str(body);
    let mut stack: Vec<String> = Vec::new();
    let mut root = None;
    let mut text = String::new();
    let mut locs = Vec::new();
    let mut lastmods = Vec::new();
    let mut current: Option<(String, Option<String>)> = None;
    loop {
        let (namespace, event) = reader
            .read_resolved_event()
            .unwrap_or_else(|error| panic!("the sitemap is not XML: {error}\n{body}"));
        match event {
            Event::Start(element) => {
                let name = element.local_name().into_inner().to_owned();
                if stack.is_empty() {
                    let namespace = match namespace {
                        ResolveResult::Bound(namespace) => Some(namespace.into_inner().to_owned()),
                        _ => None,
                    };
                    root = Some((name.clone(), namespace));
                }
                if name == "url" {
                    current = Some((String::new(), None));
                }
                stack.push(name);
                text.clear();
            }
            Event::Text(chunk) => text.push_str(&chunk),
            Event::GeneralRef(reference) => text.push(match &*reference {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                other => panic!("an unexpected entity {other}"),
            }),
            Event::End(_) => {
                let name = stack.pop().expect("a balanced document");
                match name.as_str() {
                    "loc" => {
                        locs.push(text.clone());
                        if let Some(entry) = current.as_mut() {
                            entry.0 = text.clone();
                        }
                    }
                    "lastmod" => {
                        if let Some(entry) = current.as_mut() {
                            entry.1 = Some(text.clone());
                        }
                    }
                    "url" => lastmods.extend(current.take()),
                    _ => {}
                }
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let (root, namespace) = root.expect("a root element");
    Sitemap {
        root,
        namespace,
        locs,
        lastmods,
    }
}

/// `GET path` on a site: the path is the path within the site.
async fn get(app: &TestApp, site: &str, path: &str) -> TestResponse {
    app.request("GET", path).site(site).send().await
}

/// `GET /sitemap.xml` on a site, parsed, after checking for a 200 answer.
async fn sitemap(app: &TestApp, site: &str) -> Sitemap {
    let response = get(app, site, "/sitemap.xml").await;
    assert_eq!(response.status, 200, "{}", response.text());
    parse(&response.text())
}

/// The paths of `demo-en`'s sitemap in the UX fixture.
fn demo_en_paths() -> Vec<String> {
    let mut paths: Vec<String> = [
        "/",
        "/about",
        "/about/team",
        "/categories",
        "/categories/community",
        "/categories/engineering",
        "/categories/product",
        "/long-page",
        "/news",
    ]
    .map(str::to_owned)
    .to_vec();
    paths.extend((1..=22).map(|n| format!("/news/generated-article-{n:02}")));
    paths.extend(["/news/hello-oxleaf", "/news/winter-sale", "/services"].map(str::to_owned));
    paths
}

#[laravel::test]
async fn ac_sitemap_01_the_sitemap_of_demo_en() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, "demo-en", "/sitemap.xml").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.header("content-type"),
        Some("application/xml; charset=utf-8")
    );
    assert_eq!(
        response.header("cache-control"),
        Some("public, max-age=300")
    );
    let parsed = parse(&response.text());
    assert_eq!(parsed.root, "urlset");
    assert_eq!(parsed.namespace.as_deref(), Some(NAMESPACE));
    let paths = parsed.paths(ORIGIN);
    assert_eq!(paths, demo_en_paths());
    assert_eq!(paths.len(), 34);
}

#[laravel::test]
async fn ac_sitemap_02_the_sitemaps_of_demo_nl_and_brand_b_en() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let nl = get(&app, "demo-nl", "/sitemap.xml").await;
    let brand = sitemap(&app, "brand-b-en").await;

    assert_eq!(nl.status, 200, "{}", nl.text());
    assert_eq!(
        parse(&nl.text()).paths(ORIGIN),
        [
            "/nl/",
            "/nl/categorieen",
            "/nl/categorieen/product",
            "/nl/categorieen/techniek",
            "/nl/diensten",
            "/nl/nieuws",
            "/nl/nieuws/hallo-oxleaf",
            "/nl/nieuws/winteractie",
            "/nl/over-ons",
        ]
    );
    let brand_origin = app
        .resolve::<oxleaf::site::SiteRegistry>()
        .site("brand-b-en")
        .expect("brand-b-en")
        .origin()
        .to_owned();
    assert_eq!(brand.paths(&brand_origin), ["/", "/about", "/news"]);
}

#[laravel::test]
async fn ac_sitemap_03_lastmod_is_the_live_publish_time() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let parsed = sitemap(&app, "demo-en").await;

    assert_eq!(parsed.lastmod("/services"), Some("2026-11-20T09:30:00Z"));
    assert_eq!(
        parsed.lastmod("/news/hello-oxleaf"),
        Some("2026-11-21T08:30:00Z")
    );
    assert_eq!(parsed.lastmod("/about"), Some("2026-11-10T09:05:00Z"));
}

#[laravel::test]
async fn ac_sitemap_04_unpublish_and_publish_change_the_entries() {
    let app = TestApp::fixture(Fixture::Ux).await;
    unpublish_now(&app, "paula", "leaf.winterSale", "demo-en")
        .await
        .expect("paula unpublishes the winter sale");
    publish_now(&app, "paula", "leaf.contact", "demo-en")
        .await
        .expect("paula publishes contact");

    let parsed = sitemap(&app, "demo-en").await;

    assert!(
        !parsed
            .locs
            .iter()
            .any(|loc| loc.ends_with("/news/winter-sale")),
        "{parsed:#?}"
    );
    assert_eq!(
        parsed
            .locs
            .iter()
            .filter(|loc| loc.ends_with("/contact"))
            .count(),
        1,
        "{parsed:#?}"
    );
    assert_eq!(parsed.lastmod("/contact"), Some("2026-12-01T12:00:00Z"));
}

#[laravel::test]
async fn ac_sitemap_05_a_hidden_leaf_is_left_out() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = version(&app, "leaf.about", "demo-en").await;
    app.as_user("ada")
        .dispatch(update(
            "leaf.about",
            "demo-en",
            base,
            json!({ "seo": { "meta_title": "", "meta_description": "", "og_image": null,
                             "no_index": true } }),
        ))
        .await
        .expect("ada hides about");
    publish_now(&app, "ada", "leaf.about", "demo-en")
        .await
        .expect("ada publishes about");

    let parsed = sitemap(&app, "demo-en").await;

    assert_eq!(parsed.locs.len(), 33, "{parsed:#?}");
    assert!(!parsed.locs.iter().any(|loc| loc.ends_with("/about")));
    assert_eq!(
        parsed
            .locs
            .iter()
            .filter(|loc| loc.ends_with("/about/team"))
            .count(),
        1
    );
}

#[laravel::test]
async fn ac_sitemap_06_a_disabled_leaf_is_left_out() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch(DisableLeaf {
            leaf: leaf("leaf.services"),
            site: handle("demo-nl"),
        })
        .await
        .expect("paula disables services on demo-nl");

    let parsed = sitemap(&app, "demo-nl").await;

    assert_eq!(parsed.locs.len(), 8, "{parsed:#?}");
    assert!(!parsed.locs.iter().any(|loc| loc.ends_with("/nl/diensten")));
}

#[laravel::test]
async fn ac_sitemap_07_a_small_page_size_gives_an_index_and_pages() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .delivery(|delivery| {
            delivery.sitemap_page_size(10);
        })
        .build()
        .await;

    let root = get(&app, "demo-en", "/sitemap.xml").await;
    let first = get(&app, "demo-en", "/sitemap-1.xml").await;
    let fourth = get(&app, "demo-en", "/sitemap-4.xml").await;
    let fifth = get(&app, "demo-en", "/sitemap-5.xml").await;
    let zero = get(&app, "demo-en", "/sitemap-0.xml").await;
    let leading = get(&app, "demo-en", "/sitemap-01.xml").await;

    assert_eq!(root.status, 200, "{}", root.text());
    let index = parse(&root.text());
    assert_eq!(index.root, "sitemapindex");
    assert_eq!(index.namespace.as_deref(), Some(NAMESPACE));
    assert_eq!(
        index.locs,
        (1..=4)
            .map(|k| format!("{ORIGIN}/sitemap-{k}.xml"))
            .collect::<Vec<_>>()
    );
    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(first.header("cache-control"), Some("public, max-age=300"));
    assert_eq!(first.header("set-cookie"), None);
    let first = parse(&first.text());
    assert_eq!(first.root, "urlset");
    assert_eq!(first.paths(ORIGIN), demo_en_paths()[..10]);
    assert_eq!(
        first.paths(ORIGIN).last().map(String::as_str),
        Some("/news/generated-article-01")
    );
    assert_eq!(fourth.status, 200, "{}", fourth.text());
    let fourth = parse(&fourth.text());
    assert_eq!(fourth.root, "urlset");
    assert_eq!(
        fourth.paths(ORIGIN),
        [
            "/news/generated-article-22",
            "/news/hello-oxleaf",
            "/news/winter-sale",
            "/services",
        ]
    );
    assert_eq!(fifth.status, 404);
    assert_eq!(zero.status, 404);
    assert_eq!(leading.status, 404);
}

struct WebCookies;

impl laravel::foundation::ServiceProvider for WebCookies {
    fn register(&self, app: &mut laravel::container::Registrar) {
        app.middleware().web(|web| {
            web.append(set_locale_cookie);
        });
    }
}

#[middleware]
async fn set_locale_cookie(request: Request, next: Next) -> Response {
    next.run(request)
        .await
        .with_header(header::SET_COOKIE, "locale=en; Path=/")
}

#[laravel::test]
async fn numbered_sitemaps_bypass_the_apps_web_middleware() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .delivery(|delivery| {
            delivery.sitemap_page_size(5);
        })
        .provider(WebCookies)
        .route("POST", "/sitemap-1.xml", 202, "app route")
        .build()
        .await;

    let page = get(&app, "demo-en", "/about").await;
    assert_eq!(page.status, 200);
    assert!(page.header("set-cookie").is_some());

    for (method, site, path) in [
        ("GET", "demo-en", "/sitemap.xml"),
        ("GET", "demo-en", "/sitemap-1.xml?token=ignored"),
        ("GET", "demo-nl", "/sitemap-1.xml"),
        ("HEAD", "demo-en", "/sitemap-2.xml"),
    ] {
        let response = app.request(method, path).site(site).send().await;
        assert_eq!(response.status, 200, "{method} {site} {path}");
        assert_eq!(
            response.header("set-cookie"),
            None,
            "{method} {site} {path}"
        );
        assert_eq!(
            response.header("cache-control"),
            Some("public, max-age=300")
        );
        if method == "HEAD" {
            assert!(response.text().is_empty());
        }
    }
    let missing = get(&app, "demo-en", "/sitemap-99.xml").await;
    assert_eq!(missing.status, 404);
    assert_eq!(missing.header("set-cookie"), None);

    let post = app
        .request("POST", "/sitemap-1.xml")
        .site("demo-en")
        .send()
        .await;
    assert_eq!(post.status, 202);
    assert_eq!(post.text(), "app route");
}

#[laravel::test]
async fn ac_sitemap_08_no_pages_head_and_the_query_ignored() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = get(&app, "demo-en", "/sitemap-1.xml").await;
    let head = app
        .request("HEAD", "/sitemap.xml")
        .site("demo-en")
        .send()
        .await;
    let with_token = get(&app, "demo-en", "/sitemap.xml?token=abc").await;

    assert_eq!(page.status, 404, "{}", page.text());
    assert_eq!(head.status, 200);
    assert_eq!(head.text(), "");
    assert_eq!(with_token.status, 200, "{}", with_token.text());
    assert_eq!(parse(&with_token.text()).paths(ORIGIN), demo_en_paths());
}

fn page_size_zero(ox: &mut oxleaf::Oxleaf) {
    ox.renderer(oxleaf::testing::PropsJsonRenderer::new())
        .sitemap_page_size(0);
}

fn page_size_too_large(ox: &mut oxleaf::Oxleaf) {
    ox.renderer(oxleaf::testing::PropsJsonRenderer::new())
        .sitemap_page_size(50_001);
}

#[laravel::test]
async fn ac_sitemap_09_a_page_size_out_of_range_stops_the_boot() {
    for (extra, n) in [
        (page_size_zero as fn(&mut oxleaf::Oxleaf), 0),
        (page_size_too_large, 50_001),
    ] {
        let failure = delivery_mini::configured(extra)
            .try_build()
            .await
            .err()
            .unwrap_or_else(|| panic!("an app with the page size {n} boots"));

        assert!(
            failure.message.contains("sitemap_page_size"),
            "{}",
            failure.message
        );
    }
}

#[laravel::test]
async fn ac_sitemap_10_the_sitemap_needs_no_renderer() {
    let app = delivery_mini::without_renderer().build().await;
    delivery_mini::content(&app).await;

    let response = get(&app, "mini-en", "/sitemap.xml").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        parse(&response.text()).paths(delivery_mini::ORIGIN),
        ["/", "/hello", "/landing"]
    );
}

#[laravel::test]
async fn the_sitemap_sets_no_cookie_and_an_unknown_page_name_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let root = get(&app, "demo-en", "/sitemap.xml").await;
    let other = get(&app, "demo-en", "/sitemap-abc").await;
    let suffix = get(&app, "demo-en", "/sitemap-1.xml.gz").await;

    assert_eq!(root.status, 200);
    assert_eq!(root.header("set-cookie"), None);
    assert_eq!(other.status, 404);
    assert_eq!(suffix.status, 404);
}

#[laravel::test]
async fn ac_sitemap_11_owned_child_leaves_are_left_out() {
    let app = owned::build().await;

    let sitemap = sitemap(&app, "shop-en").await;

    assert_eq!(sitemap.paths(owned::ORIGIN), ["/", "/chair", "/table"]);
}

#[laravel::test]
async fn ac_sitemap_12_routes_follow_their_live_owner_and_localized_alternates() {
    use crate::schemas::routing;

    let app = routing::build().await;
    let en = get(&app, "shop-en", "/sitemap.xml").await;
    let nl = get(&app, "shop-nl", "/sitemap.xml").await;
    let paths = parse(&en.text());
    assert_eq!(
        paths.paths(routing::ORIGIN),
        [
            "/",
            "/chair",
            "/chair/quote",
            "/news",
            "/shop",
            "/table",
            "/table/quote"
        ]
    );
    assert_eq!(paths.lastmod("/chair/quote"), paths.lastmod("/chair"));
    assert_eq!(
        parse(&nl.text()).paths(routing::ORIGIN),
        [
            "/nl/",
            "/nl/nieuws",
            "/nl/stoel",
            "/nl/stoel/offerte",
            "/nl/winkel"
        ]
    );
    for response in [en, nl] {
        let body = response.text();
        assert!(body.contains(r#"xmlns:xhtml="http://www.w3.org/1999/xhtml""#));
        for (locale, path) in [("en", "/chair/quote"), ("nl", "/nl/stoel/offerte")] {
            let link = format!(
                r#"<xhtml:link rel="alternate" hreflang="{locale}" href="{}{path}"/>"#,
                routing::ORIGIN
            );
            assert_eq!(body.matches(&link).count(), 1, "{body}");
        }
        assert!(!body.contains("photos/"));
    }
}

#[laravel::test]
async fn ac_sitemap_13_only_configured_captures_are_listed_and_routes_can_opt_out() {
    use crate::schemas::routing;

    let app = routing::without_routes()
        .delivery(|d| {
            d.routes("listing", |r| {
                let _ = r
                    .route("page", "p{page:int}")
                    .locale("nl", "pagina/{page:int}")
                    .sitemap_params(json!({"page": 2}))
                    .sitemap_params(json!({"page": 3}))
                    .sitemap_params(json!({"page": 2}));
                let _ = r.route("feed", "feed").exclude_from_sitemap();
                let _ = r.route("print", "").site("shop-en", "print");
            });
        })
        .build()
        .await;
    routing::content(&app).await;
    let en = get(&app, "shop-en", "/sitemap.xml").await.text();
    let nl = get(&app, "shop-nl", "/sitemap.xml").await.text();
    let news: Vec<_> = parse(&en)
        .paths(routing::ORIGIN)
        .into_iter()
        .filter(|path| path.starts_with("/news/"))
        .collect();
    assert_eq!(news, ["/news/p2", "/news/p3", "/news/print"]);
    assert!(en.contains(r#"hreflang="nl" href="http://routes.test/nl/nieuws/pagina/2""#));
    assert!(nl.contains(r#"hreflang="en" href="http://routes.test/news/p3""#));
    assert!(!nl.contains("print"));
    assert!(!nl.contains("feed"));
    assert_eq!(get(&app, "shop-en", "/news/feed").await.status, 200);
}

#[laravel::test]
async fn ac_sitemap_14_pagination_counts_each_winning_path_once_and_excludes_redirects() {
    use crate::schemas::routing;

    let app = routing::builder()
        .delivery(|d| {
            d.sitemap_page_size(3);
            d.routes("product", |r| {
                let _ = r.route("details", "details");
            });
        })
        .build()
        .await;
    routing::content(&app).await;
    app.as_user("root")
        .dispatch_json(
            "redirect_create",
            json!({
                "site": "shop-en", "from": "/chair/details", "to": { "url": "/chair" }
            }),
        )
        .await
        .unwrap();
    let index = sitemap(&app, "shop-en").await;
    assert_eq!(index.root, "sitemapindex");
    assert_eq!(index.locs.len(), 3);
    let mut paths = Vec::new();
    for n in 1..=3 {
        let page = get(&app, "shop-en", &format!("/sitemap-{n}.xml")).await;
        let entries = parse(&page.text());
        assert!(entries.locs.len() <= 3);
        paths.extend(entries.paths(routing::ORIGIN));
    }
    assert_eq!(
        paths,
        [
            "/",
            "/chair",
            "/chair/quote",
            "/news",
            "/shop",
            "/table",
            "/table/details",
            "/table/quote"
        ]
    );
    assert_eq!(get(&app, "shop-en", "/sitemap-4.xml").await.status, 404);
}

#[laravel::test]
async fn ac_sitemap_15_no_index_also_hides_the_owners_routes_and_alternate() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .delivery(|d| {
            d.routes("page", |routes| {
                let _ = routes.route("details", "details");
            });
        })
        .build()
        .await;
    let base = version(&app, "leaf.about", "demo-en").await;
    app.as_user("ada")
        .dispatch(update(
            "leaf.about",
            "demo-en",
            base,
            json!({
                "seo": {"meta_title":"","meta_description":"","og_image":null,"no_index":true}
            }),
        ))
        .await
        .unwrap();
    publish_now(&app, "ada", "leaf.about", "demo-en")
        .await
        .unwrap();
    let en = get(&app, "demo-en", "/sitemap.xml").await.text();
    let nl = get(&app, "demo-nl", "/sitemap.xml").await.text();
    assert!(!en.contains("/about/details"));
    assert!(!nl.contains("/about/details"));
    assert!(nl.contains("/nl/over-ons/details"));
    assert!(en.contains("/details</loc>"));
}
