//! HOST: host handling.
//!
//! Every criterion uses the schema `Hosts` with the environment `E-HOSTS` unless it states a
//! change. The tests whose names start with `ac_` are the checks of their ACs; the others test the
//! framework behaviour that host handling rests on and the kit's requests.

use oxleaf::site::{HostMatch, HostResolution, SiteContext, SiteRegistry};
use oxleaf::testing::{Fixture, TestApp, TestResponse};
use serde_json::{Value, json};

use crate::schemas::hosts::{Hosts, probe};

/// The `SiteContext` of a resolution that must be `Known` with a site.
fn site_context(resolution: HostResolution) -> SiteContext {
    match resolution {
        HostResolution::Known(HostMatch {
            site: Some(context),
            ..
        }) => context,
        other => panic!("no SiteContext: {other:?}"),
    }
}

/// The `HostMatch` of a resolution that must be `Known`.
fn known(resolution: HostResolution) -> HostMatch {
    match resolution {
        HostResolution::Known(host_match) => host_match,
        HostResolution::UnknownHost => panic!("the host is unknown"),
    }
}

/// `GET /probe` on a host.
async fn probe_on(app: &TestApp, host: &str) -> TestResponse {
    app.request("GET", "/probe").host(host).send().await
}

/// The JSON body of a response that must be 200.
fn json_of(response: &TestResponse) -> Value {
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

async fn registry() -> std::sync::Arc<SiteRegistry> {
    Hosts::new().registry().await
}

#[laravel::test]
async fn ac_host_19_the_ux_fixture_resolves_its_sites_by_host_and_prefix() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<SiteRegistry>();
    let host_of = |site: &str| registry.site(site).expect("a site").host_key().to_owned();
    let demo = host_of("demo-nl");
    let brand_b = host_of("brand-b-en");

    let dutch = site_context(registry.resolve(&demo, "/nl/over-ons"));
    assert_eq!(
        (
            dutch.site.handle(),
            dutch.site_group.handle(),
            dutch.locale.as_str(),
            dutch.path.as_str()
        ),
        ("demo-nl", "demo", "nl", "/over-ons")
    );
    let english = site_context(registry.resolve(&demo, "/about"));
    assert_eq!(
        (
            english.site.handle(),
            english.locale.as_str(),
            english.path.as_str()
        ),
        ("demo-en", "en", "/about")
    );
    let brand = site_context(registry.resolve(&brand_b, "/about"));
    assert_eq!(
        (brand.site.handle(), brand.site_group.handle()),
        ("brand-b-en", "brand-b")
    );
}

#[laravel::test]
async fn ac_host_01_a_host_and_path_resolve_to_the_root_site() {
    let registry = registry().await;

    let resolution = registry.resolve("alpha.test", "/about");

    let host_match = known(resolution);
    assert!(!host_match.admin_origin);
    let context = host_match.site.expect("a SiteContext");
    assert_eq!(context.site.handle(), "alpha-en");
    assert_eq!(context.site_group.handle(), "alpha");
    assert_eq!(context.locale, "en");
    assert_eq!(context.path, "/about");
}

#[laravel::test]
async fn ac_host_02_a_prefix_selects_its_site_and_is_removed_from_the_path() {
    let registry = registry().await;

    let context = site_context(registry.resolve("alpha.test", "/nl/over-ons"));

    assert_eq!(context.site.handle(), "alpha-nl");
    assert_eq!(context.locale, "nl");
    assert_eq!(context.path, "/over-ons");
}

#[laravel::test]
async fn ac_host_03_the_prefix_alone_is_the_root_of_its_site() {
    let registry = registry().await;

    for path in ["/nl", "/nl/"] {
        let context = site_context(registry.resolve("alpha.test", path));

        assert_eq!(context.site.handle(), "alpha-nl", "{path}");
        assert_eq!(context.path, "/", "{path}");
    }
}

#[laravel::test]
async fn ac_host_04_the_longest_matching_prefix_wins() {
    let registry = registry().await;

    let context = site_context(registry.resolve("alpha.test", "/nl/be/nieuws"));

    assert_eq!(context.site.handle(), "alpha-be");
    assert_eq!(context.locale, "nl-BE");
    assert_eq!(context.path, "/nieuws");
}

#[laravel::test]
async fn ac_host_05_a_prefix_matches_whole_segments_and_case() {
    let registry = registry().await;

    for path in ["/nlx", "/NL/x"] {
        let context = site_context(registry.resolve("alpha.test", path));

        assert_eq!(context.site.handle(), "alpha-en", "{path}");
        assert_eq!(context.path, path);
    }
}

#[laravel::test]
async fn ac_host_06_case_a_trailing_dot_and_default_ports_do_not_change_the_host() {
    let registry = registry().await;

    for host in [
        "ALPHA.TEST",
        "alpha.test.",
        "alpha.test:443",
        "alpha.test:80",
    ] {
        let context = site_context(registry.resolve(host, "/"));

        assert_eq!(context.site.handle(), "alpha-en", "{host}");
        assert_eq!(context.site.origin(), "https://alpha.test", "{host}");
    }
}

#[laravel::test]
async fn ac_host_07_another_port_is_part_of_the_host_key() {
    let registry = registry().await;

    let shop = site_context(registry.resolve("beta.test:8443", "/shop/a"));
    assert_eq!(shop.site.handle(), "beta-en");
    assert_eq!(shop.path, "/a");

    let outside = known(registry.resolve("beta.test:8443", "/other"));
    assert_eq!(outside.site, None);

    assert_eq!(
        registry.resolve("beta.test", "/shop/a"),
        HostResolution::UnknownHost
    );
}

#[laravel::test]
async fn ac_host_08_the_path_keeps_its_percent_encoding_and_trailing_slash() {
    let registry = registry().await;

    let context = site_context(registry.resolve("alpha.test", "/nl/caf%C3%A9/"));

    assert_eq!(context.site.handle(), "alpha-nl");
    assert_eq!(context.path, "/caf%C3%A9/");
}

#[laravel::test]
async fn ac_host_09_a_request_carries_its_site_context_into_the_route() {
    let app = Hosts::new().boot().await;

    let response = app
        .request("GET", "/probe?x=/nl/y")
        .host("alpha.test")
        .send()
        .await;

    assert_eq!(
        json_of(&response),
        json!({
            "site": "alpha-en",
            "site_group": "alpha",
            "locale": "en",
            "path": "/probe",
            "admin_origin": false
        })
    );
}

#[laravel::test]
async fn ac_host_10_a_site_host_outside_app_url_is_served_in_production() {
    // E-HOSTS: APP_ENV=production, APP_URL=https://app.test. The framework's trusted-hosts check
    // would answer 400 for alpha.test.
    let app = Hosts::new().boot().await;

    let response = probe_on(&app, "alpha.test").await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["site"], json!("alpha-en"));
}

#[laravel::test]
async fn ac_host_11_an_unknown_host_gets_the_plain_answer_without_cookies() {
    let app = Hosts::new().boot().await;

    let response = probe_on(&app, "evil.test").await;

    assert_eq!(response.status, 400);
    assert_eq!(
        response.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(response.header("cache-control"), Some("no-store"));
    assert_eq!(response.text(), "Unknown host");
    assert_eq!(
        response.header("set-cookie"),
        None,
        "{:?}",
        response.headers
    );
}

#[laravel::test]
async fn ac_host_12_outside_production_the_answer_lists_the_known_hosts() {
    let app = Hosts::new().except("APP_ENV", "local").boot().await;

    let response = probe_on(&app, "Evil.Test:8000").await;

    assert_eq!(response.status, 400);
    assert_eq!(
        response.text(),
        r#"Unknown host "evil.test:8000". Known hosts: admin.test, alpha.test, app.test, beta.test:8443"#
    );
}

#[laravel::test]
async fn ac_host_13_a_subdomain_of_a_known_host_is_unknown() {
    let app = Hosts::new().boot().await;

    for host in ["www.alpha.test", "sub.app.test"] {
        let response = probe_on(&app, host).await;

        assert_eq!(response.status, 400, "{host}: {}", response.text());
    }
}

#[laravel::test]
async fn ac_host_14_the_app_url_host_is_known_without_a_site() {
    let app = Hosts::new().boot().await;

    let body = json_of(&probe_on(&app, "app.test").await);

    assert_eq!(body["site"], Value::Null);
    assert_eq!(body["admin_origin"], json!(false));
}

#[laravel::test]
async fn ac_host_15_a_request_without_a_host_is_refused() {
    let app = Hosts::new().boot().await;

    let response = app
        .request("GET", "/probe")
        .http_version("1.0")
        .send()
        .await;

    assert_eq!(response.status, 400, "{}", response.text());
}

#[laravel::test]
async fn ac_host_16_the_health_route_answers_on_any_host() {
    let app = Hosts::new().boot().await;

    let response = app.request("GET", "/up").host("10.0.0.5:8080").send().await;

    assert_eq!(response.status, 200, "{}", response.text());
}

#[laravel::test]
async fn ac_host_20_an_app_route_reads_the_site_and_its_locale() {
    let app = Hosts::new()
        .builder()
        .json_route("GET", "/nl/probe", probe)
        .build()
        .await;

    let response = app
        .request("GET", "/nl/probe")
        .host("alpha.test")
        .send()
        .await;

    let body = json_of(&response);
    assert_eq!(body["site"], json!("alpha-nl"));
    assert_eq!(body["locale"], json!("nl"));
    assert_eq!(body["path"], json!("/probe"));
}

#[laravel::test]
async fn only_a_dedicated_admin_host_has_a_root_shortcut() {
    let app = Hosts::new().boot().await;
    for method in ["GET", "HEAD"] {
        let response = app.request(method, "/").host("admin.test").send().await;
        assert_eq!(response.status, 302);
        assert_eq!(response.header("location"), Some("/admin"));
        assert_eq!(response.header("cache-control"), Some("no-store"));
        assert!(response.header("set-cookie").is_none());
    }
    let shared = Hosts::new()
        .except("OXLEAF_ADMIN_URL", "https://alpha.test")
        .boot()
        .await;
    for (app, host) in [
        (&app, "alpha.test"),
        (&app, "app.test"),
        (&shared, "alpha.test"),
    ] {
        let response = app.request("GET", "/").host(host).send().await;
        assert_ne!(response.header("location"), Some("/admin"));
    }
    let post = app.request("POST", "/").host("admin.test").send().await;
    assert_ne!(post.status, 302);
}

#[laravel::test]
async fn ac_host_21_a_site_on_the_admin_origin_is_both() {
    let app = Hosts::new()
        .except("OXLEAF_ADMIN_URL", "https://alpha.test")
        .boot()
        .await;

    let body = json_of(&probe_on(&app, "alpha.test").await);

    assert_eq!(body["site"], json!("alpha-en"));
    assert_eq!(body["admin_origin"], json!(true));
}

#[laravel::test]
async fn ac_host_22_system_routes_sit_in_the_admin_hosts_route_domain() {
    let app = Hosts::new()
        .except("OXLEAF_ADMIN_URL", "https://beta.test")
        .boot()
        .await;
    let mcp = |host: &'static str| app.request("POST", "/mcp").host(host).send();
    let actions = |host: &'static str| {
        app.request("GET", "/__oxleaf/test/actions")
            .host(host)
            .send()
    };
    let sets_xsrf = |response: &TestResponse| {
        response
            .headers
            .iter()
            .any(|(name, value)| name == "set-cookie" && value.starts_with("XSRF-TOKEN="))
    };
    let sets_cookie = |response: &TestResponse| {
        response
            .headers
            .iter()
            .any(|(name, _)| name == "set-cookie")
    };

    // Another host name: an unrouted path of the site. The `GET` runs inside the `web` group; the
    // framework answers the `POST` before it, because a fallback route receives only `GET` and
    // `HEAD`.
    let post = mcp("alpha.test").await;
    let get = actions("alpha.test").await;
    assert_eq!(post.status, 404, "{}", post.text());
    assert_eq!(get.status, 404, "{}", get.text());
    assert!(!sets_cookie(&post), "{:?}", post.headers);
    assert!(sets_xsrf(&get), "{:?}", get.headers);

    // Another origin of the admin's host name: `AdminOrigin` answers, outside every group.
    let post = mcp("beta.test:8443").await;
    let get = actions("beta.test:8443").await;
    assert_eq!(post.status, 404, "{}", post.text());
    assert_eq!(get.status, 404, "{}", get.text());
    assert!(!sets_cookie(&post), "{:?}", post.headers);
    assert!(!sets_cookie(&get), "{:?}", get.headers);
    let page = app
        .request("GET", "/shop/xyzzy")
        .host("beta.test:8443")
        .send()
        .await;
    assert_eq!(page.status, 404, "{}", page.text());
    assert!(sets_xsrf(&page), "{:?}", page.headers);

    // The admin origin.
    let post = mcp("beta.test").await;
    let get = actions("beta.test").await;
    assert_eq!(post.status, 401, "{}", post.text());
    assert_eq!(get.status, 200, "{}", get.text());
}

/// A route behind `AdminOrigin` runs on the admin origin only; on any other known host the client
/// gets what an unrouted path of that host gets: on another host name the path is unrouted, and on
/// another origin of the admin's host name `AdminOrigin` answers the framework's 404.
#[laravel::test]
async fn a_route_behind_admin_origin_runs_on_the_admin_origin_only() {
    let app = Hosts::new()
        .builder()
        .admin_route("GET", "/admin/probe", 200, "admin-route")
        .build()
        .await;

    let admin = app
        .request("GET", "/admin/probe")
        .host("admin.test")
        .send()
        .await;
    assert_eq!(admin.status, 200);
    assert_eq!(admin.text(), "admin-route");

    for host in ["alpha.test", "app.test", "beta.test:8443"] {
        let routed = app.request("GET", "/admin/probe").host(host).send().await;
        let unrouted = app.request("GET", "/admin/xyzzy").host(host).send().await;

        assert_eq!(routed.status, 404, "{host}: {}", routed.text());
        assert_eq!(routed.status, unrouted.status, "{host}");
        assert_eq!(
            routed.header("content-type"),
            unrouted.header("content-type"),
            "{host}"
        );
        assert_eq!(routed.text(), unrouted.text(), "{host}");
        assert_ne!(routed.text(), "admin-route", "{host}");
    }

    // A route without `AdminOrigin` runs on every known host.
    for host in ["admin.test", "alpha.test", "app.test"] {
        assert_eq!(probe_on(&app, host).await.status, 200, "{host}");
    }
}

/// Behind a trusted proxy the host is the client-facing one from `X-Forwarded-Host`;
/// without a trusted proxy that header is ignored. On Laravel Cloud (`LARAVEL_CLOUD=1`) an app
/// that names no proxies trusts every proxy, and the kit's requests come from 127.0.0.1.
#[laravel::test]
async fn behind_a_trusted_proxy_the_forwarded_host_resolves() {
    let trusted = Hosts::new().except("LARAVEL_CLOUD", "1").boot().await;
    let untrusted = Hosts::new().boot().await;

    async fn forwarded(app: &TestApp) -> TestResponse {
        app.request("GET", "/probe")
            .host("internal:8080")
            .header("x-forwarded-host", "alpha.test")
            .send()
            .await
    }

    let through_proxy = forwarded(&trusted).await;
    assert_eq!(json_of(&through_proxy)["site"], json!("alpha-en"));

    let direct = forwarded(&untrusted).await;
    assert_eq!(direct.status, 400, "{}", direct.text());
    assert_eq!(direct.text(), "Unknown host");

    // The forwarded host keeps its port.
    let with_port = trusted
        .request("GET", "/shop/probe")
        .host("internal:8080")
        .header("x-forwarded-host", "beta.test:8443")
        .send()
        .await;
    assert_eq!(with_port.status, 404, "{}", with_port.text());
    let wrong_port = trusted
        .request("GET", "/probe")
        .host("internal:8080")
        .header("x-forwarded-host", "beta.test")
        .send()
        .await;
    assert_eq!(wrong_port.status, 400, "{}", wrong_port.text());
}

/// A request goes to the admin origin unless the test names a host or a site; `site` sends the
/// site's host and puts its prefix before the path.
#[laravel::test]
async fn the_kit_sends_requests_to_the_admin_origin_or_a_site() {
    let app = Hosts::new()
        .builder()
        .json_route("GET", "/nl/probe", probe)
        .json_route("GET", "/shop/probe", probe)
        .build()
        .await;

    let default = app.request("GET", "/probe").send().await;
    assert_eq!(
        default.header("oxleaf-test-url"),
        Some("https://admin.test/probe")
    );
    assert_eq!(
        json_of(&default),
        json!({ "site": null, "site_group": null, "locale": null, "path": null, "admin_origin": true })
    );

    let admin = app.request("GET", "/probe").admin_origin().send().await;
    assert_eq!(
        admin.header("oxleaf-test-url"),
        Some("https://admin.test/probe")
    );

    let nl = app.request("GET", "/probe").site("alpha-nl").send().await;
    assert_eq!(
        nl.header("oxleaf-test-url"),
        Some("https://alpha.test/nl/probe")
    );
    let body = json_of(&nl);
    assert_eq!(body["site"], json!("alpha-nl"));
    assert_eq!(body["path"], json!("/probe"));

    // beta-en has a port and a prefix.
    let shop = app.request("GET", "/probe").site("beta-en").send().await;
    assert_eq!(
        shop.header("oxleaf-test-url"),
        Some("https://beta.test:8443/shop/probe")
    );
    let body = json_of(&shop);
    assert_eq!(body["site"], json!("beta-en"));
    assert_eq!(body["path"], json!("/probe"));
}

/// An HTTP/2 request carries its host as the URI's authority; an HTTP/1.0 request carries the
/// host the test names.
#[laravel::test]
async fn the_kit_sends_the_host_the_way_each_http_version_does() {
    let app = Hosts::new().boot().await;

    let http2 = app
        .request("GET", "/probe")
        .host("alpha.test")
        .http_version("2")
        .send()
        .await;
    assert_eq!(json_of(&http2)["site"], json!("alpha-en"));

    let named = app
        .request("GET", "/probe")
        .host("alpha.test")
        .http_version("1.0")
        .send()
        .await;
    assert_eq!(json_of(&named)["site"], json!("alpha-en"));

    let default = app
        .request("GET", "/probe")
        .http_version("1.1")
        .send()
        .await;
    assert_eq!(json_of(&default)["admin_origin"], json!(true));
}

/// The unknown-host answer outside production names an empty key for a request without a host,
/// and a host key with a port other than 80 and 443.
#[laravel::test]
async fn outside_production_a_request_without_a_host_has_the_empty_key() {
    let app = Hosts::new().except("APP_ENV", "testing").boot().await;

    let response = app
        .request("GET", "/probe")
        .http_version("1.0")
        .send()
        .await;
    assert_eq!(response.status, 400);
    assert_eq!(
        response.text(),
        r#"Unknown host "". Known hosts: admin.test, alpha.test, app.test, beta.test:8443"#
    );

    // Every known host is served in this environment too.
    for host in ["admin.test", "alpha.test", "app.test", "beta.test:8443"] {
        assert_eq!(probe_on(&app, host).await.status, 200, "{host}");
    }
}

/// The resolution of the registry is what the request sees: the same site, group, locale and
/// path, read from `current()` inside the route.
#[laravel::test]
async fn a_request_sees_what_resolve_returns() {
    let app = Hosts::new()
        .builder()
        .json_route("GET", "/nl/be/probe", probe)
        .build()
        .await;
    let registry = app.resolve::<SiteRegistry>();

    let resolved = site_context(registry.resolve("alpha.test", "/nl/be/probe"));
    let body = json_of(
        &app.request("GET", "/nl/be/probe")
            .host("alpha.test")
            .send()
            .await,
    );

    assert_eq!(body["site"], json!(resolved.site.handle()));
    assert_eq!(body["site_group"], json!(resolved.site_group.handle()));
    assert_eq!(body["locale"], json!("nl-BE"));
    assert_eq!(body["path"], json!(resolved.path));
}

#[laravel::test]
async fn ac_host_17_the_admin_is_served_on_the_admin_origin_only() {
    let app = Hosts::new()
        .builder()
        .env("OXLEAF_TEST_MODE", "1")
        .build()
        .await;
    let has = |response: &TestResponse, name: &str| response.header(name).is_some();

    let login = app
        .request("GET", "/admin/login")
        .host("alpha.test")
        .send()
        .await;
    let mcp = app.request("POST", "/mcp").host("alpha.test").send().await;
    let actions = app
        .request("GET", "/__oxleaf/test/actions")
        .host("alpha.test")
        .send()
        .await;
    let same_origin = app
        .request("POST", "/mcp")
        .host("alpha.test")
        .header("sec-fetch-site", "same-origin")
        .send()
        .await;
    assert_eq!(login.status, 404, "{}", login.text());
    assert_eq!(mcp.status, 404, "{}", mcp.text());
    assert_eq!(actions.status, 404, "{}", actions.text());
    assert_eq!(same_origin.status, 404, "{}", same_origin.text());
    for response in [&mcp, &same_origin] {
        assert!(
            !has(response, "set-cookie") && !has(response, "www-authenticate"),
            "{:?}",
            response.headers
        );
    }

    let login = app
        .request("GET", "/admin/login")
        .host("admin.test")
        .send()
        .await;
    let mcp = app.request("POST", "/mcp").host("admin.test").send().await;
    let actions = app
        .request("GET", "/__oxleaf/test/actions")
        .host("admin.test")
        .send()
        .await;
    assert_eq!(login.status, 200, "{}", login.text());
    assert_eq!(mcp.status, 401, "{}", mcp.text());
    assert_eq!(actions.status, 200, "{}", actions.text());
}

#[laravel::test]
async fn ac_host_18_a_site_on_another_host_answers_its_own_not_found_for_the_admin_path() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let other = app
        .request("GET", "/admin/login")
        .site("brand-b-en")
        .send()
        .await;
    let admin = app
        .request("GET", "/admin/login")
        .site("demo-en")
        .send()
        .await;

    assert_eq!(other.status, 404, "{}", other.text());
    assert_eq!(other.header("x-test-page"), Some("NotFound"));
    assert_eq!(admin.status, 200, "{}", admin.text());
}
