//! INERTIA: the UX fixture served by the starter kit through the Inertia adapter.

use laravel::testing::MakesHttpRequests as _;
use oxleaf::delivery::{PropsBuilder, Variant};
use oxleaf::site::SiteRegistry;
use oxleaf::testing::TestApp;
use serde_json::Value;

use crate::support::{ux, visit};

/// The origin of `demo-en` and `demo-nl` in the kit.
const ORIGIN: &str = "http://localhost:8000";

/// The JSON form of the live leaf props of a leaf on a site, built outside a request.
async fn live_props(app: &TestApp, name: &str, site: &str) -> Value {
    let builder = app.resolve::<PropsBuilder>();
    let site = app
        .resolve::<SiteRegistry>()
        .site(site)
        .cloned()
        .unwrap_or_else(|| panic!("no site {site}"));
    let leaf = oxleaf::id::LeafId::from_uuid(app.id(name)).expect("a leaf id");
    let props = app
        .scope(async move || builder.page(&site, leaf, Variant::Live).await)
        .await
        .expect("the props build")
        .unwrap_or_else(|| panic!("{name} is live"));
    serde_json::to_value(&props).expect("props serialize")
}

#[laravel::test]
async fn ac_inertia_01_an_article_renders_with_its_leaf_props() {
    let app = ux().await;

    let (status, page) = visit(&app, "demo-en", "/news/hello-oxleaf").await;

    assert_eq!(status, 200, "{page}");
    assert_eq!(page["component"], "Article");
    assert_eq!(
        page["props"]["oxleaf"],
        live_props(&app, "leaf.helloOxleaf", "demo-en").await
    );
}

#[laravel::test]
async fn ac_inertia_02_pages_and_categories_render_with_their_components() {
    let app = ux().await;

    let (about_status, about) = visit(&app, "demo-en", "/about").await;
    let (category_status, category) = visit(&app, "demo-en", "/categories/product").await;

    assert_eq!(about_status, 200, "{about}");
    assert_eq!(about["component"], "Page");
    assert_eq!(category_status, 200, "{category}");
    assert_eq!(category["component"], "Category");
}

#[laravel::test]
async fn ac_inertia_04_an_unknown_path_renders_the_not_found_page() {
    let app = ux().await;

    let (status, page) = visit(&app, "demo-en", "/does-not-exist").await;

    assert_eq!(status, 404, "{page}");
    assert_eq!(page["component"], "NotFound");
    let mut keys: Vec<&str> = page["props"]["oxleaf"]
        .as_object()
        .expect("the not-found props")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["layout", "site"]);
}

#[laravel::test]
async fn ac_inertia_05_a_first_visit_gets_the_root_view_with_the_page_object() {
    let app = ux().await;

    let response = app.request("GET", "/about").site("demo-en").send().await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert!(
        response
            .header("content-type")
            .is_some_and(|value| value.starts_with("text/html")),
        "{:?}",
        response.headers
    );
    assert!(
        response.text().contains(&app.id("leaf.about").to_string()),
        "{}",
        response.text()
    );
}

#[laravel::test]
async fn ac_inertia_11_the_page_object_carries_the_head_tags() {
    let app = TestApp::builder()
        .configure(app::oxleaf::configure)
        .env("OXLEAF_FIXTURE", "ux")
        .seed(oxleaf::testing::Fixture::Ux)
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
async fn ac_inertia_12_the_root_view_carries_the_head_tags() {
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

/// A site's own error metadata, applied on both a first visit and an Inertia navigation.
struct ErrorHead;

impl laravel::foundation::ServiceProvider for ErrorHead {
    fn register(&self, app: &mut laravel::container::Registrar) {
        app.head().error(
            404,
            laravel::head::Head::new()
                .exact_title("Missing page · Example")
                .description("We could not find this page."),
        );
    }
}

#[laravel::test]
async fn the_not_found_component_uses_the_sites_error_head() {
    let app = TestApp::builder()
        .configure(app::oxleaf::configure)
        .env("OXLEAF_FIXTURE", "ux")
        .seed(oxleaf::testing::Fixture::Ux)
        .provider(ErrorHead)
        .build()
        .await;
    for inertia in [false, true] {
        let request = app.app().get("/does-not-exist");
        let response = if inertia {
            request.header("X-Inertia", "true")
        } else {
            request
        }
        .await;
        response.assert_status(404);
        response
            .assert_head()
            .title("Missing page · Example")
            .meta("description", "We could not find this page.");
    }
}

#[laravel::test]
async fn ac_inertia_32_the_vue_starter_renders_the_live_error_leaf_and_its_head() {
    let app = TestApp::builder()
        .configure(app::oxleaf::configure)
        .env("OXLEAF_FIXTURE", "ux")
        .env("APP_ENV", "production")
        .seed(oxleaf::testing::Fixture::Ux)
        .delivery(|delivery| {
            delivery.not_found_leaf("demo-en", "/news/hello-oxleaf");
        })
        .build()
        .await;
    let (status, page) = visit(&app, "demo-en", "/missing").await;
    assert_eq!(status, 404, "{page}");
    assert_eq!(page["component"], "Article");
    let props = &page["props"]["oxleaf"];
    assert_eq!(props["fields"]["summary"], "Our first article.");
    assert_eq!(props["seo"]["robots"], "noindex");
    assert!(props["layout"]["main_menu"].is_object());
    assert!(props["preview"].is_null());
    for inertia in [false, true] {
        let request = app.app().get("/missing");
        let response = if inertia {
            request.header("X-Inertia", "true")
        } else {
            request
        }
        .await;
        response.assert_status(404);
        response
            .assert_head()
            .title("Hello Oxleaf")
            .meta("robots", "noindex");
    }
}
