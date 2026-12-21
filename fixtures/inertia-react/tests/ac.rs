//! The `inertia-react` app's registration with the `ux` seed, served through the Inertia adapter:
//! the page objects of its pages and the head tags of its responses.
//!
//! A test function that carries an AC ID is named `ac_<prefix>_<nn>_<words>`.

use laravel::testing::MakesHttpRequests as _;
use oxleaf::testing::{Fixture, TestApp};
use serde_json::Value;

/// The origin of `demo-en` and `demo-nl` in the kit.
const ORIGIN: &str = "http://localhost:8000";

/// The app's own registration with the `ux` seed loaded.
async fn ux() -> TestApp {
    TestApp::builder()
        .configure(fixture_inertia_react::oxleaf::configure)
        .seed(Fixture::Ux)
        .build()
        .await
}

/// An Inertia visit of a path on a site: the status and the page object.
async fn visit(app: &TestApp, site: &str, path: &str) -> (u16, Value) {
    let response = app.request("GET", path).site(site).inertia().send().await;
    let status = response.status;
    let page = serde_json::from_slice(&response.body).unwrap_or_else(|_| {
        panic!(
            "{path} answered {status} without a page object: {}",
            response.text()
        )
    });
    (status, page)
}

#[laravel::test]
async fn ac_fixt_25_the_about_page_renders_with_the_react_page_component() {
    let app = ux().await;

    let (status, page) = visit(&app, "demo-en", "/about").await;

    assert_eq!(status, 200, "{page}");
    assert_eq!(page["component"], "Page", "{page}");
    assert_eq!(
        page["props"]["oxleaf"]["leaf"]["id"],
        app.id("leaf.about").to_string(),
        "{page}"
    );
}

#[laravel::test]
async fn ac_inertia_18_the_page_object_carries_the_head_tags() {
    let app = TestApp::builder()
        .configure(fixture_inertia_react::oxleaf::configure)
        .seed(Fixture::Ux)
        .env("APP_ENV", "production")
        .build()
        .await;

    let response = app
        .app()
        .get("/news/hello-oxleaf")
        .header("X-Inertia", "true")
        .await;

    response.assert_status(200);
    let url = format!("{ORIGIN}/news/hello-oxleaf");
    response
        .assert_head()
        .title("Hello Oxleaf")
        .meta("og:title", "Hello Oxleaf")
        .meta("og:type", "website")
        .meta("twitter:card", "summary")
        .link("canonical", &url)
        .link("alternate", &url)
        .link("alternate", &format!("{ORIGIN}/nl/nieuws/hallo-oxleaf"))
        .has("alternate:en")
        .has("alternate:nl")
        .has("alternate:x-default")
        .missing("robots");
}

#[laravel::test]
async fn ac_inertia_19_the_root_view_carries_the_head_tags() {
    let app = ux().await;

    let response = app.app().get("/news/hello-oxleaf").await;

    response.assert_status(200);
    assert!(
        response
            .header("content-type")
            .is_some_and(|value| value.starts_with("text/html")),
        "{:?}",
        response.header("content-type")
    );
    assert_eq!(
        response.text().matches("<title").count(),
        1,
        "{}",
        response.text()
    );
    response
        .assert_head()
        .title("Hello Oxleaf")
        .meta("robots", "noindex")
        .missing("alternate")
        .link("canonical", &format!("{ORIGIN}/news/hello-oxleaf"));
}

#[laravel::test]
async fn ac_inertia_33_the_react_site_renders_its_local_error_leaf_or_the_static_component() {
    let app = TestApp::builder()
        .configure(fixture_inertia_react::oxleaf::configure)
        .seed(Fixture::Ux)
        .env("APP_ENV", "production")
        .delivery(|delivery| {
            delivery.not_found_leaf("demo-nl", "/over-ons");
        })
        .build()
        .await;
    let (status, page) = visit(&app, "demo-nl", "/missing").await;
    assert_eq!(status, 404, "{page}");
    assert_eq!(page["component"], "Page");
    let props = &page["props"]["oxleaf"];
    assert_eq!(props["leaf"]["title"], "Over ons");
    assert_eq!(props["seo"]["robots"], "noindex");
    assert!(props["layout"]["settings"].is_object());
    let (status, en) = visit(&app, "demo-en", "/missing").await;
    assert_eq!(status, 404);
    assert_eq!(en["component"], "NotFound");
    assert!(en["props"]["oxleaf"].get("leaf").is_none());
}
