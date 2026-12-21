//! ROUTE: a request on a site's host to a leaf, through the site handler.
//!
//! Unless a test names the schema `DeliveryMini`, it builds the UX fixture, whose kit renderer
//! answers the leaf props as JSON. Every test runs on both databases.

use laravel::http::Response;
use oxleaf::delivery::{Resolution, SiteHandler, SiteRequest};
use oxleaf::site::{HostResolution, SiteRegistry};
use oxleaf::testing::{Fixture, PAGE_HEADER, TestApp, TestResponse};
use serde_json::{Value, json};

use crate::publish::{unpublish, version};
use crate::render::id;
use crate::schemas::{delivery_mini, owned, routing};

/// `GET path` on a site.
async fn get(app: &TestApp, site: &str, path: &str) -> TestResponse {
    app.request("GET", path).site(site).send().await
}

fn body(response: &TestResponse) -> Value {
    response.json()
}

#[laravel::test]
async fn ac_route_01_a_published_leaf_answers_its_path() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, "demo-en", "/about").await;

    assert_eq!(response.status, 200, "{}", response.text());
    let props = body(&response);
    assert_eq!(props["leaf"]["id"], json!(id("leaf.about")));
    assert_eq!(props["site"]["handle"], json!("demo-en"));
}

#[laravel::test]
async fn ac_route_02_the_root_of_each_site_answers_with_and_without_its_slash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for (site, path, leaf) in [
        ("demo-en", "/", "leaf.home"),
        ("brand-b-en", "/", "leaf.bHome"),
    ] {
        let response = get(&app, site, path).await;
        assert_eq!(response.status, 200, "{site} {path:?}: {}", response.text());
        assert_eq!(
            body(&response)["leaf"]["id"],
            json!(id(leaf)),
            "{site} {path:?}"
        );
    }
    // The Dutch root as the client sends it: `/nl` and `/nl/` on the shared host.
    for path in ["/nl", "/nl/"] {
        let response = app.request("GET", path).host("localhost:8000").send().await;
        assert_eq!(response.status, 200, "{path}: {}", response.text());
        let props = body(&response);
        assert_eq!(props["leaf"]["id"], json!(id("leaf.home")), "{path}");
        assert_eq!(props["site"]["handle"], json!("demo-nl"), "{path}");
    }
}

#[laravel::test]
async fn ac_route_03_a_changed_leaf_serves_its_live_version() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, "demo-en", "/news/hello-oxleaf").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        body(&response)["fields"]["summary"],
        json!("Our first article.")
    );
}

#[laravel::test]
async fn ac_route_04_a_leaf_without_a_live_version_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for path in ["/contact", "/spring-campaign", "/news/release-notes-0-1"] {
        let response = get(&app, "demo-en", path).await;
        assert_eq!(response.status, 404, "{path}: {}", response.text());
    }
}

#[laravel::test]
async fn ac_route_05_a_disabled_leaf_and_its_subtree_are_not_found_on_that_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.about"), "site": "demo-en" }),
        )
        .await
        .expect("paula disables about on demo-en");

    assert_eq!(get(&app, "demo-en", "/about").await.status, 404);
    assert_eq!(get(&app, "demo-en", "/about/team").await.status, 404);
    let dutch = get(&app, "demo-nl", "/over-ons").await;
    assert_eq!(dutch.status, 200, "{}", dutch.text());
    assert_eq!(body(&dutch)["leaf"]["id"], json!(id("leaf.about")));
}

#[laravel::test]
async fn ac_route_07_a_path_no_leaf_has_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, "demo-en", "/does-not-exist").await;

    assert_eq!(response.status, 404, "{}", response.text());
}

#[laravel::test]
async fn ac_route_08_paths_under_data_are_never_pages() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for path in ["/_data/settings", "/_data/main-menu"] {
        let response = get(&app, "demo-en", path).await;
        assert_eq!(response.status, 404, "{path}: {}", response.text());
    }
}

#[laravel::test]
async fn ac_route_09_a_trailing_slash_redirects_to_the_leaf_with_the_query() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, "demo-en", "/about/?utm=1").await;

    assert_eq!(response.status, 301, "{}", response.text());
    assert_eq!(response.header("location"), Some("/about?utm=1"));
    assert!(response.body.is_empty(), "{}", response.text());
}

#[laravel::test]
async fn ac_route_10_slashes_and_case_must_match_exactly() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for path in ["/does-not-exist/", "//about", "/About"] {
        let response = get(&app, "demo-en", path).await;
        assert_eq!(response.status, 404, "{path}: {}", response.text());
    }
}

#[laravel::test]
async fn ac_route_11_head_has_the_status_of_get_and_no_body() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = app.request("HEAD", "/about").site("demo-en").send().await;
    let page = get(&app, "demo-en", "/about").await;

    assert_eq!(response.status, 200);
    assert!(response.body.is_empty(), "{}", response.text());
    assert_eq!(response.header(PAGE_HEADER), page.header(PAGE_HEADER));
    assert_eq!(response.header("content-type"), Some("application/json"));
}

#[laravel::test]
async fn ac_route_12_another_method_gets_the_frameworks_not_found_without_a_session() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let request = |method: &'static str, fetch_site: &'static str| {
        app.request(method, "/about")
            .site("demo-en")
            .header("sec-fetch-site", fetch_site)
            .send()
    };

    let responses = [
        request("POST", "cross-site").await,
        request("POST", "same-origin").await,
        request("PUT", "same-origin").await,
        request("DELETE", "same-origin").await,
    ];

    for response in &responses {
        assert_eq!(response.status, 404, "{}", response.text());
        assert!(
            !response
                .headers
                .iter()
                .any(|(name, _)| name == "set-cookie"),
            "{:?}",
            response.headers
        );
    }
}

#[laravel::test]
async fn ac_route_13_an_unpublished_leaf_is_not_found_but_its_children_are() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = version(&app, "leaf.about", "demo-en").await;
    app.as_user("paula")
        .dispatch(unpublish("leaf.about", "demo-en", base))
        .await
        .expect("paula unpublishes about on demo-en");

    assert_eq!(get(&app, "demo-en", "/about").await.status, 404);
    let team = get(&app, "demo-en", "/about/team").await;
    assert_eq!(team.status, 200, "{}", team.text());
    assert_eq!(body(&team)["leaf"]["id"], json!(id("leaf.team")));
}

#[laravel::test]
async fn ac_route_14_the_query_string_plays_no_part_in_the_lookup() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, "demo-en", "/about?utm_source=x&page=2").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(body(&response)["leaf"]["id"], json!(id("leaf.about")));
}

#[laravel::test]
async fn ac_route_15_an_app_route_wins_over_a_leaf() {
    let app = delivery_mini::builder()
        .route("GET", "/hello", 200, "app")
        .build()
        .await;
    delivery_mini::content(&app).await;

    let response = get(&app, "mini-en", "/hello").await;

    assert_eq!(response.status, 200);
    assert_eq!(response.text(), "app");
    // Without the app's route the leaf answers there.
    let landing = get(&app, "mini-en", "/landing").await;
    assert_eq!(landing.status, 200, "{}", landing.text());
}

#[laravel::test]
async fn ac_route_16_resolve_works_without_a_renderer_which_serves_no_page() {
    let app = delivery_mini::without_renderer().build().await;
    delivery_mini::content(&app).await;
    let registry = app.resolve::<SiteRegistry>();
    let HostResolution::Known(host) = registry.resolve("mini.localhost", "/hello") else {
        panic!("mini.localhost is a known host");
    };
    let context = host.site.expect("mini-en has /hello");
    assert_eq!(context.site.handle(), "mini-en");
    let handler = app.resolve::<SiteHandler>();

    let resolution = app
        .scope(async move || {
            handler
                .resolve(SiteRequest {
                    site: &context,
                    path: &context.path,
                    query: None,
                    preview_token: None,
                })
                .await
        })
        .await
        .expect("resolve succeeds");

    let Resolution::Page(props) = resolution else {
        panic!("resolve returns a page, not {resolution:?}");
    };
    assert_eq!(props.leaf.id, delivery_mini::id("mini.hello"));
    let response = get(&app, "mini-en", "/hello").await;
    assert_eq!(response.status, 404, "{}", response.text());
    assert_eq!(response.header(PAGE_HEADER), None);
}

#[laravel::test]
async fn ac_route_21_the_site_handler_of_a_site_host_wins_over_the_apps_root_fallback() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .routing(|routing| {
            routing.web(|route| {
                route.fallback(|| async { Response::new("app fallback").with_status(404) });
            });
        })
        .build()
        .await;

    let about = get(&app, "demo-en", "/about").await;
    assert_eq!(about.status, 200, "{}", about.text());
    assert_eq!(body(&about)["leaf"]["id"], json!(id("leaf.about")));

    let brand_b = get(&app, "brand-b-en", "/about").await;
    assert_eq!(brand_b.status, 200, "{}", brand_b.text());
    assert_eq!(body(&brand_b)["leaf"]["id"], json!(id("leaf.bAbout")));

    let missing = get(&app, "demo-en", "/does-not-exist").await;
    assert_eq!(missing.status, 404);
    assert_eq!(missing.header(PAGE_HEADER), Some("NotFound"));
    assert_ne!(missing.text(), "app fallback");

    // The app's root fallback took the place of Oxleaf's: a host that no route domain matches (a
    // trailing dot) gets the app's.
    let root = app
        .request("GET", "/about")
        .host("localhost.:8000")
        .send()
        .await;
    assert_eq!(root.status, 404);
    assert_eq!(root.text(), "app fallback");
}

#[laravel::test]
async fn ac_route_06_a_path_of_a_leaf_in_the_trash_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = get(&app, "demo-en", "/news/old-promo").await;

    assert_eq!(response.status, 404, "{}", response.text());
}

/// The starter app renders with the Inertia adapter, so the kit's app does too.
#[cfg(feature = "inertia")]
#[laravel::test]
async fn ac_route_20_no_anonymous_client_gets_leaf_props_as_data() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(oxleaf::render::inertia::renderer())
        .build()
        .await;
    let about = app.id("leaf.about").to_string();

    let read = app
        .request("POST", "/admin/api/reads/leaf_get")
        .json(json!({ "leaf": about, "site": "demo-en" }))
        .send()
        .await;
    let mcp = app
        .request("POST", "/mcp")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "leaf_get", "arguments": { "leaf": about, "site": "demo-en" } },
        }))
        .send()
        .await;
    let page = app
        .request("GET", "/about")
        .site("demo-en")
        .header("accept", "application/json")
        .send()
        .await;

    for response in [&read, &mcp] {
        assert_eq!(response.status, 401, "{}", response.text());
        assert!(!response.text().contains("About us"), "{}", response.text());
    }
    assert_eq!(page.status, 200, "{}", page.text());
    assert!(
        page.header("content-type")
            .is_some_and(|value| value.starts_with("text/html")),
        "{:?}",
        page.header("content-type")
    );
}

#[laravel::test]
async fn ac_route_22_a_due_scheduled_change_takes_effect_before_the_lookup() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .set("2026-12-31T23:00:01Z".parse().expect("a time"));

    let winter_sale = app
        .request("HEAD", "/news/winter-sale")
        .site("demo-en")
        .send()
        .await;
    let spring = get(&app, "demo-en", "/spring-campaign").await;

    // The scheduled unpublish ran before the lookup...
    assert_eq!(winter_sale.status, 404, "{}", winter_sale.text());
    // ...and the publish of 2026-12-08 ran on the first request.
    assert_eq!(spring.status, 200, "{}", spring.text());
    assert_eq!(body(&spring)["leaf"]["id"], json!(id("leaf.spring")));
}

#[laravel::test]
async fn ac_route_23_the_path_of_an_owned_child_leaf_answers_nothing() {
    let app = owned::build().await;

    let chair = get(&app, "shop-en", "/chair").await;
    let red = get(&app, "shop-en", "/chair/red").await;
    let matte = get(&app, "shop-en", "/chair/red/matte").await;

    assert_eq!(chair.status, 200, "{}", chair.text());
    assert_eq!(red.status, 404, "{}", red.text());
    assert_eq!(matte.status, 404, "{}", matte.text());
}

/// The JSON body of a page answer, after checking for a 200.
fn page_of(response: &TestResponse) -> Value {
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

#[laravel::test]
async fn ac_route_24_a_route_answers_below_its_page_on_every_site() {
    let app = routing::build().await;

    let quote = get(&app, "shop-en", "/chair/quote").await;
    let offerte = get(&app, "shop-nl", "/stoel/offerte").await;
    let wrong = get(&app, "shop-en", "/chair/offerte").await;

    assert_eq!(quote.header(PAGE_HEADER), Some("ProductQuote"));
    let props = page_of(&quote);
    assert_eq!(props["leaf"]["id"], json!(routing::id("routing.chair")));
    assert_eq!(
        props["route"],
        json!({
            "name": "quote", "params": {}, "path": "/chair/quote", "href": "/chair/quote",
            "url": "http://routes.test/chair/quote",
        })
    );
    assert_eq!(props["seo"]["canonical"], "http://routes.test/chair/quote");
    let alternates: Vec<&str> = props["alternates"]
        .as_array()
        .expect("alternates")
        .iter()
        .filter_map(|alternate| alternate["url"].as_str())
        .collect();
    assert_eq!(
        alternates,
        [
            "http://routes.test/chair/quote",
            "http://routes.test/nl/stoel/offerte"
        ]
    );
    assert_eq!(page_of(&offerte)["route"]["href"], "/nl/stoel/offerte");
    assert_eq!(wrong.status, 404);
}

#[laravel::test]
async fn ac_route_25_captures_take_only_their_kind_of_value() {
    let app = routing::build().await;

    let second = get(&app, "shop-en", "/chair/photos/2").await;
    let padded = get(&app, "shop-en", "/chair/photos/02").await;
    let word = get(&app, "shop-en", "/chair/photos/two").await;
    let head = app
        .request("HEAD", "/chair/photos/2")
        .site("shop-en")
        .send()
        .await;
    let slash = get(&app, "shop-en", "/chair/quote/").await;

    let props = page_of(&second);
    assert_eq!(props["route"]["name"], "gallery");
    assert_eq!(props["route"]["params"], json!({ "number": 2 }));
    assert_eq!(second.header(PAGE_HEADER), Some("product"));
    assert_eq!((padded.status, word.status), (404, 404));
    assert_eq!(head.status, 200);
    assert!(head.text().is_empty());
    assert_eq!(slash.status, 301);
    assert_eq!(slash.header("location"), Some("/chair/quote"));
}

#[laravel::test]
async fn ac_route_26_a_leaf_and_a_redirect_at_the_full_path_come_before_a_route() {
    let app = routing::build().await;
    app.as_user("root")
        .dispatch_json(
            "redirect_create",
            json!({ "site": "shop-en", "from": "/chair/photos/1", "to": { "url": "/chair" } }),
        )
        .await
        .expect("root creates the redirect");

    let child = get(&app, "shop-en", "/table/quote").await;
    let redirected = get(&app, "shop-en", "/chair/photos/1").await;

    let props = page_of(&child);
    assert_eq!(
        props["leaf"]["id"],
        json!(routing::id("routing.tableQuote"))
    );
    assert!(props.get("route").is_none(), "{props:#}");
    assert_eq!(redirected.status, 301);
    assert_eq!(redirected.header("location"), Some("/chair"));
}

#[laravel::test]
async fn ac_route_27_page_handlers_render_redirect_or_answer_not_found() {
    let app = routing::build().await;

    let chair = get(&app, "shop-en", "/chair").await;
    let second = get(&app, "shop-en", "/news/p2").await;
    let first = get(&app, "shop-en", "/news/p1?sort=new").await;
    let fourth = get(&app, "shop-en", "/news/p4").await;

    let props = page_of(&chair);
    assert_eq!(props["data"]["handled"], true);
    assert!(props.get("route").is_none(), "{props:#}");
    assert_eq!(page_of(&second)["data"]["page"], 2);
    assert_eq!(first.status, 302);
    assert_eq!(first.header("location"), Some("/news"));
    assert_eq!(fourth.status, 404);
}

#[laravel::test]
async fn ac_route_28_links_to_routes_come_from_the_leaf_and_the_route_name() {
    let app = routing::build().await;
    let delivery = app.resolve::<oxleaf::delivery::Delivery>();
    let english = crate::render::site(&app, "shop-en");
    let dutch = crate::render::site(&app, "shop-nl");

    let en = page_of(&get(&app, "shop-en", "/chair").await);
    let nl = page_of(&get(&app, "shop-nl", "/stoel").await);

    assert_eq!(en["leaf"]["routes"], json!({ "quote": "/chair/quote" }));
    assert_eq!(
        nl["leaf"]["routes"],
        json!({ "quote": "/nl/stoel/offerte" })
    );
    let params = |value: Value| value.as_object().cloned().expect("an object");
    assert_eq!(
        delivery
            .route_href(
                &english,
                "product",
                "/chair",
                "gallery",
                &params(json!({ "number": 3 }))
            )
            .as_deref(),
        Some("/chair/photos/3")
    );
    assert_eq!(
        delivery
            .route_href(&dutch, "product", "/nl/stoel", "quote", &params(json!({})))
            .as_deref(),
        Some("/nl/stoel/offerte")
    );
    assert_eq!(
        delivery.route_href(
            &english,
            "product",
            "/chair",
            "gallery",
            &params(json!({ "number": "x" }))
        ),
        None
    );
    assert_eq!(
        delivery.route_href(&english, "listing", "/news", "quote", &params(json!({}))),
        None
    );
    let news = page_of(&get(&app, "shop-en", "/news").await);
    assert!(news["leaf"].get("routes").is_none(), "{news:#}");
}

#[laravel::test]
async fn ac_route_29_after_a_move_the_old_route_path_redirects_with_its_route() {
    let app = routing::build().await;
    app.as_user("root")
        .dispatch_json(
            "leaf_move",
            json!({
                "leaf": routing::id("routing.chair").to_string(),
                "parent": routing::id("routing.shop").to_string(),
            }),
        )
        .await
        .expect("root moves the chair into the shop");

    let old = get(&app, "shop-en", "/chair/photos/2?zoom=1").await;
    let new = get(&app, "shop-en", "/shop/chair/photos/2").await;

    assert_eq!(old.status, 301);
    assert_eq!(old.header("location"), Some("/shop/chair/photos/2?zoom=1"));
    assert_eq!(page_of(&new)["route"]["href"], "/shop/chair/photos/2");
}

/// A registration of routes on the delivery.
type Define = fn(&mut oxleaf::delivery::Delivery);

/// Builds `Routing` with `define` as its only routes and returns the boot error.
async fn boot_error(define: Define) -> String {
    routing::without_routes()
        .delivery(define)
        .try_build()
        .await
        .err()
        .expect("the app does not boot")
        .message
}

#[laravel::test]
async fn ac_route_30_routes_that_cannot_answer_stop_the_boot() {
    let cases: [(Define, &str); 6] = [
        (
            |d| {
                d.routes("nothing", |r| {
                    let _ = r.route("x", "x");
                });
            },
            "not a registered routable content type",
        ),
        (
            |d| {
                d.routes("product", |r| {
                    let _ = r.route("x", "Quote");
                });
            },
            "is not allowed in a route pattern",
        ),
        (
            |d| {
                d.routes("product", |r| {
                    let _ = r.route("x", "x");
                    let _ = r.route("x", "y");
                });
            },
            "is registered twice",
        ),
        (
            |d| {
                d.routes("product", |r| {
                    let _ = r.route("a", "{one}");
                    let _ = r.route("b", "{two}");
                });
            },
            "match the same paths",
        ),
        (
            |d| {
                d.routes("product", |r| {
                    let _ = r.route("g", "photos/{n:int}").locale("nl", "fotos/{m:int}");
                });
            },
            "capture different parameters",
        ),
        (
            |d| {
                d.routes("product", |r| {
                    let _ = r.route("g", "x").site("nope", "y");
                });
            },
            "which is not registered",
        ),
    ];
    for (define, expected) in cases {
        let message = boot_error(define).await;
        assert!(message.contains(expected), "{expected}: {message}");
    }
}

#[laravel::test]
async fn ac_route_31_a_page_without_routes_reads_no_more_with_routes_registered() {
    let mut counts = Vec::new();
    for app in [
        routing::builder().build().await,
        routing::without_routes().build().await,
    ] {
        routing::content(&app).await;
        let storage = app.storage();
        let before = storage.statements_executed();
        let page = get(&app, "shop-en", "/news").await;
        assert_eq!(page.status, 200, "{}", page.text());
        counts.push(storage.statements_executed() - before);
    }

    assert_eq!(counts[0], counts[1], "{counts:?}");
}

#[laravel::test]
async fn ac_route_32_a_child_warns_about_the_literal_route_it_shadows() {
    let app = routing::build().await;
    let root = app.as_user("root");
    let reads = app.resolve::<oxleaf::action::ReadRegistry>();
    let child = reads
        .run_json(
            root.principal(),
            "leaf_get",
            json!({
                "site": "shop-en", "leaf": routing::id("routing.tableQuote")
            }),
        )
        .await
        .unwrap();
    assert_eq!(child["route_clash"], "quote");
    assert_eq!(child["problems"], json!([]));
    let parent = root
        .read_json(
            "leaf_get",
            json!({
                "site": "shop-en", "leaf": routing::id("routing.table")
            }),
        )
        .await
        .unwrap();
    assert!(parent.get("route_clash").is_none());
    let response = get(&app, "shop-en", "/table/quote").await;
    assert_eq!(page_of(&response)["leaf"]["id"], child["leaf"]);
}

#[laravel::test]
async fn ac_route_33_links_to_captured_routes_match_the_shared_vectors() {
    let app = routing::builder()
        .delivery(|d| {
            d.routes("product", |r| {
                let _ = r
                    .route("colour", "colour/{tone}")
                    .locale("nl", "kleur/{tone:slug}");
            });
        })
        .build()
        .await;
    routing::content(&app).await;
    let props = page_of(&get(&app, "shop-nl", "/stoel").await);
    assert_eq!(
        props["leaf"]["route_patterns"],
        json!({
            "gallery": "photos/{number:int}", "colour": "kleur/{tone:slug}"
        })
    );
    assert_eq!(
        props["leaf"]["routes"],
        json!({"quote":"/nl/stoel/offerte"})
    );
    let site = crate::render::site(&app, "shop-nl");
    let cases = crate::render::read_vectors("routes.json");
    assert!(!cases.is_empty());
    for case in cases {
        let mut delivery = oxleaf::delivery::Delivery::default();
        delivery.routes("product", |r| {
            let _ = r.route("detail", case["pattern"].as_str().unwrap());
        });
        let href = delivery.route_href(
            &site,
            "product",
            case["href"].as_str().unwrap(),
            "detail",
            case["params"].as_object().unwrap(),
        );
        assert_eq!(json!(href), case["expected"], "{case}");
    }
}

#[laravel::test]
async fn ac_route_34_invalid_sitemap_parameters_stop_the_boot() {
    let cases: [Define; 4] = [
        |d| {
            d.routes("product", |r| {
                let _ = r
                    .route("photos", "p{n:int}")
                    .sitemap_params(json!({"n": "03"}));
            });
        },
        |d| {
            d.routes("product", |r| {
                let _ = r
                    .route("photos", "p{n:int}")
                    .sitemap_params(json!({"wrong": 2}));
            });
        },
        |d| {
            d.routes("product", |r| {
                let _ = r.route("photos", "p{n:int}").sitemap_params(json!([2]));
            });
        },
        |d| {
            d.routes("product", |r| {
                let _ = r.route("photos", "photos").sitemap_params(json!({"n": 2}));
            });
        },
    ];
    for define in cases {
        let message = boot_error(define).await;
        assert!(
            message.contains("sitemap parameters") && message.contains("photos"),
            "{message}"
        );
    }
}
