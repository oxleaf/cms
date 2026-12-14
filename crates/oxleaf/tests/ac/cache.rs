use laravel::http::Request;
use oxleaf::testing::{Fixture, PropsJsonRenderer, TestApp};
use serde_json::json;

use crate::schemas::delivery_mini;

#[laravel::test]
async fn ac_cache_03_explicit_web_routes_keep_the_session_and_csrf_cookies() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("SESSION_COOKIE", "app_session")
        .routing(|routing| {
            routing.web(|route| {
                route.get("/app-session", |request: Request| async move {
                    request.session().expect("a web session").put("seen", 1);
                    "ok"
                });
            });
        })
        .build()
        .await;
    let response = app
        .request("GET", "/app-session")
        .site("demo-en")
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.header("cache-control"), None);
    for name in ["app_session=", "XSRF-TOKEN="] {
        assert!(
            response
                .headers
                .iter()
                .any(|(key, value)| key == "set-cookie" && value.starts_with(name)),
            "{:?}",
            response.headers
        );
    }
}

#[laravel::test]
async fn ac_cache_07_public_pages_and_redirects_prevent_shared_caching() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch_json(
            "redirect_create",
            json!({
                "site": "demo-en", "from": "/old", "to": { "url": "/about" }, "type": 302,
            }),
        )
        .await
        .expect("paula creates a redirect");
    for (method, site, path, status) in [
        ("GET", "demo-en", "/about", 200),
        ("HEAD", "demo-en", "/about", 200),
        ("GET", "demo-en", "/does-not-exist", 404),
        ("GET", "demo-en", "/about/", 301),
        ("GET", "demo-en", "/old", 302),
        ("GET", "brand-b-en", "/", 200),
    ] {
        let response = app.request(method, path).site(site).send().await;
        assert_eq!(response.status, status, "{site} {method} {path}");
        assert_eq!(
            response.header("cache-control"),
            Some("private, no-cache"),
            "{site} {method} {path}"
        );
    }
}

#[laravel::test]
async fn ac_cache_09_render_failures_are_never_stored() {
    let app = delivery_mini::with_renderer(PropsJsonRenderer::new().failing_render())
        .build()
        .await;
    delivery_mini::content(&app).await;
    let response = app.request("GET", "/hello").site("mini-en").send().await;
    assert_eq!(response.status, 500);
    assert_eq!(response.header("cache-control"), Some("private, no-store"));
}
