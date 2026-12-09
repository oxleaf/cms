//! INERTIA: the Inertia adapter.
//!
//! The checks that render pages through the `starter` app live with that app; this module checks
//! the adapter's own contract.

use oxleaf::delivery::{PreviewMode, Renderer};
use oxleaf::render::inertia::{PROP_KEY, renderer};
use oxleaf::testing::{Fixture, TestApp};

#[test]
fn ac_inertia_03_page_names_are_pascal_case_handles_or_the_declared_name() {
    let renderer = renderer();

    assert_eq!(renderer.page_name("article", None), "Article");
    assert_eq!(renderer.page_name("landing-page", None), "LandingPage");
    assert_eq!(renderer.page_name("faq2", None), "Faq2");
    assert_eq!(
        renderer.page_name("article", Some("Blog/Post")),
        "Blog/Post"
    );
    assert_eq!(renderer.name(), "inertia");
    assert_eq!(renderer.preview_mode(), PreviewMode::ClientMerge);
    assert_eq!(PROP_KEY, "oxleaf");
}

// The kit's Inertia support: an app with the Inertia renderer runs the framework's Inertia
// middleware, an Inertia visit gets the page object, and `ssr_stub` gives each app its own stub
// sidecar.

#[laravel::test]
async fn an_inertia_visit_of_the_kit_answers_the_page_object_of_the_adapter() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(renderer())
        .build()
        .await;

    let visit = app
        .request("GET", "/about")
        .site("demo-en")
        .inertia()
        .send()
        .await;
    let missing = app
        .request("GET", "/does-not-exist")
        .site("demo-en")
        .inertia()
        .send()
        .await;

    assert_eq!(visit.status, 200, "{}", visit.text());
    assert_eq!(visit.header("x-inertia"), Some("true"));
    let page = visit.json();
    assert_eq!(page["component"], "Page");
    assert_eq!(
        page["props"][PROP_KEY]["leaf"]["id"],
        app.id("leaf.about").to_string()
    );
    assert_eq!(missing.status, 404, "{}", missing.text());
    let page = missing.json();
    assert_eq!(page["component"], "NotFound");
    let mut keys: Vec<&str> = page["props"][PROP_KEY]
        .as_object()
        .expect("the not-found props")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["layout", "site"]);
}

#[laravel::test]
async fn the_ssr_stub_of_each_app_renders_its_pages_and_records_their_components() {
    let first = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(renderer())
        .ssr_stub()
        .build()
        .await;
    let second = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(renderer())
        .ssr_stub()
        .build()
        .await;

    let about = first.request("GET", "/about").site("demo-en").send().await;
    let article = second
        .request("GET", "/news/hello-oxleaf")
        .site("demo-en")
        .send()
        .await;
    let visit = first
        .request("GET", "/about")
        .site("demo-en")
        .inertia()
        .send()
        .await;

    assert_eq!(about.status, 200, "{}", about.text());
    assert!(
        about
            .header("content-type")
            .is_some_and(|value| value.starts_with("text/html")),
        "{:?}",
        about.headers
    );
    assert!(
        about.text().contains(r#"data-ssr-stub="Page""#),
        "{}",
        about.text()
    );
    assert!(
        about.text().contains(&first.id("leaf.about").to_string()),
        "{}",
        about.text()
    );
    assert_eq!(article.status, 200, "{}", article.text());
    assert!(
        article.text().contains(r#"data-ssr-stub="Article""#),
        "{}",
        article.text()
    );
    assert_eq!(visit.status, 200);
    assert_eq!(first.ssr_requests(), ["Page"]);
    assert_eq!(second.ssr_requests(), ["Article"]);
}
