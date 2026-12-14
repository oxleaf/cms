//! Crawler rules are shared by all sites on a host. Environment policy covers every route.

use laravel::testing::MakesHttpRequests as _;
use oxleaf::prelude::*;
use oxleaf::testing::{Fixture, PropsJsonRenderer, TestApp};

use crate::schemas::delivery_mini;

#[laravel::test]
async fn robots_production_has_only_the_host_sitemaps_and_shared_system_paths() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_ENV", "production")
        .without_renderer()
        .build()
        .await;
    let get = app
        .request("GET", "/robots.txt?ignored=yes")
        .host("localhost:8000")
        .send()
        .await;
    assert_eq!(get.status, 200, "{}", get.text());
    assert_eq!(
        get.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(get.header("x-robots-tag"), None);
    assert_eq!(get.header("set-cookie"), None);
    assert_eq!(
        get.text(),
        "User-agent: *\nDisallow: /admin\nDisallow: /mcp\n\nSitemap: http://localhost:8000/sitemap.xml\nSitemap: http://localhost:8000/nl/sitemap.xml\n"
    );
    let head = app
        .request("HEAD", "/robots.txt")
        .host("localhost:8000")
        .send()
        .await;
    assert_eq!(head.status, 200);
    assert_eq!(head.text(), "");
    assert_eq!(head.header("content-type"), get.header("content-type"));
    let other = app
        .request("GET", "/robots.txt")
        .host("brand-b.localhost:8000")
        .send()
        .await;
    assert_eq!(other.status, 200, "{}", other.text());
    assert_eq!(
        other.text(),
        "User-agent: *\nAllow: /\n\nSitemap: http://brand-b.localhost:8000/sitemap.xml\n"
    );
    let wrong = app
        .request("GET", "/nl/robots.txt")
        .host("localhost:8000")
        .send()
        .await;
    assert_eq!(wrong.status, 404);
}

#[laravel::test]
async fn robots_scopes_agent_rules_to_the_site_prefix_and_inherits_shared_rules() {
    let app = delivery_mini::configured(|ox| {
        ox.site_group("shop", |group| {
            group.site("shop-de", |site| {
                site.locale("de").prefix("/de").robots(
                    RobotsRules::new()
                        .disallow("/*?p=*")
                        .disallow_for("CatalogBot", "/archive/")
                        .disallow_for("catalogbot", "/archive/")
                        .block_ai_training(),
                )
            });
            group.site("shop-es", |site| site.locale("es").prefix("/es"));
        });
    })
    .env("APP_ENV", "production")
    .env("OXLEAF_SITE_SHOP_DE_URL", "https://shop.example.test")
    .env("OXLEAF_SITE_SHOP_ES_URL", "https://shop.example.test")
    .build()
    .await;
    let response = app
        .request("GET", "/robots.txt")
        .host("shop.example.test")
        .send()
        .await;
    let text = response.text();
    assert_eq!(response.status, 200, "{text}");
    assert!(
        text.starts_with("User-agent: *\nDisallow: /de/*?p=*\n\n"),
        "{text}"
    );
    assert!(
        text.contains("User-agent: CatalogBot\nDisallow: /de/*?p=*\nDisallow: /de/archive/\n"),
        "{text}"
    );
    assert_eq!(text.matches("/de/archive/").count(), 1);
    for agent in ["GPTBot", "Google-Extended", "CCBot", "ClaudeBot"] {
        assert!(
            text.contains(&format!(
                "User-agent: {agent}\nDisallow: /de$\nDisallow: /de/\nDisallow: /de/*?p=*\n"
            )),
            "{text}"
        );
    }
    for untouched in [
        "OAI-SearchBot",
        "Claude-SearchBot",
        "Googlebot",
        "Disallow: /es",
        "Disallow: /admin",
        "Disallow: /mcp",
    ] {
        assert!(!text.contains(untouched), "{text}");
    }
    assert!(text.ends_with("Sitemap: https://shop.example.test/de/sitemap.xml\nSitemap: https://shop.example.test/es/sitemap.xml\n"), "{text}");
}

#[laravel::test]
async fn robots_rejects_malformed_agents_and_rules_at_boot() {
    for (agent, path) in [
        ("", "/"),
        ("Foo\nDisallow: /", "/"),
        ("*", "relative"),
        ("*", "/a\r\nAllow: /"),
        ("*", "/a#comment"),
    ] {
        let result = TestApp::builder()
            .configure(move |ox| {
                delivery_mini::configure(ox);
                ox.site_group("shop", |group| {
                    group.site("shop-en", |site| {
                        site.locale("en")
                            .robots(RobotsRules::new().disallow_for(agent, path))
                    });
                });
            })
            .try_build()
            .await;
        let failure = result.err().expect("invalid crawler rule prevents boot");
        assert!(
            failure.message.contains("site.robots_invalid") && failure.message.contains("shop-en"),
            "{}",
            failure.message
        );
    }
}

#[laravel::test]
async fn robots_staging_sends_noindex_for_pages_system_routes_errors_and_unknown_hosts() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_ENV", "staging")
        .route("GET", "/status", 200, "ok")
        .build()
        .await;
    for (method, path, status) in [
        ("GET", "/about", 200),
        ("HEAD", "/about", 200),
        ("GET", "/sitemap.xml", 200),
        ("GET", "/robots.txt", 200),
        ("GET", "/status", 200),
        ("GET", "/admin/login", 200),
        ("GET", "/missing", 404),
    ] {
        let response = app.request(method, path).site("demo-en").send().await;
        assert_eq!(
            response.status,
            status,
            "{method} {path}: {}",
            response.text()
        );
        assert_eq!(
            response.header("x-robots-tag"),
            Some("noindex, nofollow"),
            "{method} {path}"
        );
        if path == "/robots.txt" {
            assert_eq!(response.text(), "User-agent: *\nDisallow:\n");
        }
        if path == "/about" && method == "GET" {
            assert_eq!(response.json()["seo"]["robots"], "noindex");
        }
    }
    let unknown = app
        .request("GET", "/robots.txt")
        .host("unlisted.test")
        .send()
        .await;
    assert_eq!(unknown.status, 400);
    assert_eq!(unknown.header("x-robots-tag"), Some("noindex, nofollow"));
}

#[laravel::test]
async fn robots_test_environment_also_marks_the_head_and_omits_alternates() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(PropsJsonRenderer::new().head_page())
        .build()
        .await;
    let response = app.app().get("/about").await;
    response.assert_status(200);
    response
        .assert_head()
        .meta("robots", "noindex")
        .missing("alternate");
}
