use laravel::testing::MakesHttpRequests as _;

use crate::support::ux;

// The test kit substitutes its own Inertia middleware. Use the starter's application here.
#[laravel::test]
async fn the_starter_shares_props_without_a_session_on_site_pages(app: laravel::Application) {
    let response = app
        .get("/does-not-exist")
        .header("Host", "localhost:8000")
        .await;
    response
        .assert_status(404)
        .assert_header_missing("set-cookie");
    response
        .assert_inertia()
        .component("NotFound")
        .equals("status", serde_json::Value::Null);
}

#[laravel::test]
async fn ac_cache_01_site_responses_set_no_cookies() {
    let app = ux().await;
    for (method, path, inertia, status) in [
        ("GET", "/about", false, 200),
        ("GET", "/does-not-exist", false, 404),
        ("GET", "/about/", false, 301),
        ("HEAD", "/about", false, 200),
        ("GET", "/about", true, 200),
        ("GET", "/about?token=abc", false, 403),
    ] {
        let mut request = app.request(method, path).site("demo-en");
        if inertia {
            request = request.header("X-Inertia", "true");
        }
        let response = request.send().await;
        assert_eq!(
            response.status,
            status,
            "{method} {path}: {}",
            response.text()
        );
        assert_eq!(response.header("set-cookie"), None, "{method} {path}");
    }
}

#[laravel::test]
async fn ac_cache_08_html_and_page_objects_are_private_and_vary_on_inertia() {
    let app = ux().await;
    for (path, inertia, status) in [
        ("/about", true, 200),
        ("/does-not-exist", true, 404),
        ("/about", false, 200),
    ] {
        let mut request = app.request("GET", path).site("demo-en");
        if inertia {
            request = request.header("X-Inertia", "true");
        }
        let response = request.send().await;
        assert_eq!(response.status, status, "{}", response.text());
        assert_eq!(response.header("cache-control"), Some("private, no-cache"));
        assert!(
            response.headers.iter().any(|(key, value)| key == "vary"
                && value
                    .split(',')
                    .any(|item| item.trim().eq_ignore_ascii_case("x-inertia"))),
            "{:?}",
            response.headers
        );
    }
}

#[laravel::test]
async fn a_fragment_redirect_keeps_its_cache_policy_after_the_page_protocol_rewrites_it() {
    let app = ux().await;
    app.as_user("paula")
        .dispatch_json(
            "redirect_create",
            serde_json::json!({
                "site": "demo-en", "from": "/old", "to": { "url": "/about#team" }, "type": 302,
            }),
        )
        .await
        .expect("paula creates a redirect");
    let response = app
        .request("GET", "/old")
        .site("demo-en")
        .header("X-Inertia", "true")
        .send()
        .await;
    assert_eq!(response.status, 409, "{}", response.text());
    assert_eq!(response.header("x-inertia-redirect"), Some("/about#team"));
    assert_eq!(response.header("cache-control"), Some("private, no-cache"));
    assert_eq!(response.header("set-cookie"), None);
}
