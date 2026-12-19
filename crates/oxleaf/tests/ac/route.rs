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
use crate::schemas::{delivery_mini, owned};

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
