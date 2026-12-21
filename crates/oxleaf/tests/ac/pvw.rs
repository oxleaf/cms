//! PVW: live preview on the site side: the preview token, the draft rendering of a request with a
//! token, its response headers, and the reads `preview_url` and `refs_resolve`.
//!
//! Unless a test names the schema `DeliveryMini` or `Owned`, it builds the UX fixture, whose kit renderer
//! answers the leaf props as JSON in client-merge mode. Every test runs on both databases.

use base64ct::{Base64UrlUnpadded, Encoding as _};
use laravel::time::Timestamp;
use oxleaf::action::{ActionRegistry, ReadRegistry};
use oxleaf::delivery::{PreviewTokenError, PreviewTokens};
use oxleaf::id::LeafId;
use oxleaf::site::SiteRegistry;
use oxleaf::testing::faults::Fault;
use oxleaf::testing::{Fixture, PropsJsonRenderer, TestApp, TestResponse};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::publish::{conflict_reason, get};
use crate::render::{id, leaf_id};
use crate::schemas::delivery_mini::{self, VariantExtension};
use crate::schemas::{faq, owned, routing};

/// The origin of `demo-en` and `demo-nl` in the kit, also the admin origin.
const ORIGIN: &str = "http://localhost:8000";

/// Two app keys in the framework's form.
const K1: &str = "base64:b3hsZWFmLXByZXZpZXctdGVzdC1rZXktb25lLTAwMDE=";
const K2: &str = "base64:b3hsZWFmLXByZXZpZXctdGVzdC1rZXktdHdvLTAwMDI=";

/// `preview_url` as `user` for a leaf on a site.
#[allow(
    clippy::result_large_err,
    reason = "it returns the read's oxleaf::Error"
)]
async fn preview_url(app: &TestApp, user: &str, leaf: LeafId, site: &str) -> Result<Value, Error> {
    app.as_user(user)
        .read_json(
            "preview_url",
            json!({ "leaf": leaf.to_string(), "site": site }),
        )
        .await
}

/// "The preview URL of X": the `url` that `ada` reads with `preview_url`.
async fn url_of(app: &TestApp, name: &str, site: &str) -> String {
    preview_url(app, "ada", leaf_id(name), site)
        .await
        .unwrap_or_else(|error| panic!("ada reads the preview URL of {name} on {site}: {error}"))
        ["url"]
        .as_str()
        .expect("a url")
        .to_owned()
}

/// The token of a preview URL.
fn token_of(url: &str) -> &str {
    url.split_once("?token=").expect("a token parameter").1
}

/// `GET` of an absolute URL: its host as the `Host` header, its path and query as the target.
async fn fetch(app: &TestApp, url: &str) -> TestResponse {
    let rest = url
        .strip_prefix("http://")
        .unwrap_or_else(|| panic!("an http URL: {url}"));
    let (host, target) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    app.request("GET", target).host(host).send().await
}

/// `GET path` on a site.
async fn get_on(app: &TestApp, site: &str, path: &str) -> TestResponse {
    app.request("GET", path).site(site).send().await
}

fn admin_origin(app: &TestApp) -> String {
    app.resolve::<SiteRegistry>().admin_origin().to_owned()
}

fn at(text: &str) -> Timestamp {
    text.parse().expect("a time")
}

#[laravel::test]
async fn ac_pvw_01_preview_url_gives_the_leaf_url_with_a_token() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let link = preview_url(&app, "ada", leaf_id("leaf.helloOxleaf"), "demo-en")
        .await
        .expect("ada may preview it");

    let url = link["url"].as_str().expect("a url");
    assert!(
        url.starts_with(&format!("{ORIGIN}/news/hello-oxleaf?token=v1.")),
        "{url}"
    );
    assert_eq!(link["mode"], "client-merge");
    assert_eq!(link["expires_at"], "2026-12-01T13:00:00Z");
    assert_eq!(link["target"], "leaf");
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

#[laravel::test]
async fn ac_pvw_02_the_token_has_the_specified_format() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let url = url_of(&app, "leaf.helloOxleaf", "demo-en").await;
    let token = token_of(&url);

    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3, "{token}");
    assert_eq!(parts[0], "v1", "{token}");
    let base64url = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    };
    assert!(base64url(parts[1]), "{token}");
    assert!(base64url(parts[2]) && parts[2].len() == 43, "{token}");
    let payload = Base64UrlUnpadded::decode_vec(parts[1]).expect("base64url without padding");
    assert_eq!(
        String::from_utf8(payload).expect("UTF-8"),
        format!(
            r#"{{"l":"{}","s":"demo-en","e":1796130000}}"#,
            id("leaf.helloOxleaf")
        )
    );
}

#[laravel::test]
async fn ac_pvw_03_a_preview_request_renders_the_working_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.helloOxleaf", "demo-en").await;

    let response = fetch(&app, &url).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.header("x-robots-tag"), Some("noindex, nofollow"));
    let props = response.json();
    assert_eq!(props["fields"]["summary"], "Updated by the content agent.");
    assert_eq!(props["seo"]["robots"], "noindex");
    let preview = &props["preview"];
    assert_eq!(preview["leaf_id"], id("leaf.helloOxleaf"));
    assert_eq!(preview["site"], "demo-en");
    assert_eq!(preview["mode"], "client-merge");
    assert_eq!(preview["admin_origin"], json!(admin_origin(&app)));
    assert_eq!(preview["plan"]["content_type"], "article");
    assert!(
        preview.get("suppress_ready").is_none(),
        "{}",
        serde_json::to_string_pretty(preview).unwrap_or_default()
    );
}

#[laravel::test]
async fn ac_pvw_04_only_a_preview_response_may_be_framed_by_the_admin() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_ENV", "production")
        .build()
        .await;
    let url = url_of(&app, "leaf.about", "demo-en").await;
    let admin = admin_origin(&app);

    let preview = fetch(&app, &url).await;
    let live = get_on(&app, "demo-en", "/about").await;

    assert_eq!(preview.status, 200, "{}", preview.text());
    let policy = preview
        .header("content-security-policy")
        .expect("a Content-Security-Policy");
    assert!(
        policy.contains(&format!("frame-ancestors 'self' {admin}")),
        "{policy}"
    );
    assert_eq!(preview.header("cache-control"), Some("private, no-store"));
    assert_eq!(preview.header("x-robots-tag"), Some("noindex"));
    assert_eq!(preview.header("referrer-policy"), Some("no-referrer"));
    assert!(
        matches!(preview.header("x-frame-options"), None | Some("SAMEORIGIN")),
        "{:?}",
        preview.header("x-frame-options")
    );

    assert_eq!(live.status, 200, "{}", live.text());
    assert_eq!(live.header("x-frame-options"), Some("SAMEORIGIN"));
    assert_eq!(live.header("x-robots-tag"), None);
    assert!(
        live.headers
            .iter()
            .all(|(name, value)| name != "content-security-policy"
                || !value.to_ascii_lowercase().contains("frame-ancestors")),
        "{:?}",
        live.headers
    );
    assert_eq!(live.json()["preview"], Value::Null);
}

#[laravel::test]
async fn ac_pvw_05_a_tampered_token_is_forbidden() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut url = url_of(&app, "leaf.helloOxleaf", "demo-en").await;
    let last = url.pop().expect("a last character");
    url.push(if last == 'A' { 'B' } else { 'A' });

    let response = fetch(&app, &url).await;

    assert_eq!(response.status, 403, "{}", response.text());
    assert_eq!(response.header("cache-control"), Some("no-store"));
    let body = response.text();
    assert!(!body.contains("Updated by the content agent."), "{body}");
    assert!(!body.contains("Our first article."), "{body}");
}

#[laravel::test]
async fn ac_pvw_06_a_token_expires_an_hour_after_it_was_issued() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.about", "demo-en").await;

    app.clock().set(at("2026-12-01T12:59:59Z"));
    let before = fetch(&app, &url).await;
    app.clock().set(at("2026-12-01T13:00:00Z"));
    let after = fetch(&app, &url).await;

    assert_eq!(before.status, 200, "{}", before.text());
    assert_eq!(after.status, 403, "{}", after.text());
}

#[laravel::test]
async fn ac_pvw_07_a_token_is_bound_to_its_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.about", "demo-en").await;
    let token = token_of(&url);

    let response = get_on(&app, "demo-nl", &format!("/over-ons?token={token}")).await;

    assert_eq!(response.status, 403, "{}", response.text());
}

#[laravel::test]
async fn ac_pvw_08_a_token_is_bound_to_its_leaf_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.helloOxleaf", "demo-en").await;
    let token = token_of(&url);

    for path in ["/about", "/does-not-exist"] {
        let response = get_on(&app, "demo-en", &format!("{path}?token={token}")).await;
        assert_eq!(response.status, 403, "{path}: {}", response.text());
    }
}

#[laravel::test]
async fn ac_pvw_09_a_bad_token_never_falls_back_to_the_live_page() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for target in [
        "/about?token=",
        "/about?token=abc",
        "/about?token=v2.e30.AAAA",
        "/about?token=v1.e30",
    ] {
        let response = get_on(&app, "demo-en", target).await;
        assert_eq!(response.status, 403, "{target}: {}", response.text());
        assert_eq!(
            response.header("cache-control"),
            Some("no-store"),
            "{target}"
        );
    }
}

#[laravel::test]
async fn ac_pvw_10_a_never_published_leaf_can_be_previewed() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.contact", "demo-en").await;

    let preview = fetch(&app, &url).await;
    let live = get_on(&app, "demo-en", "/contact").await;

    assert_eq!(preview.status, 200, "{}", preview.text());
    let props = preview.json();
    assert_eq!(props["leaf"]["id"], id("leaf.contact"));
    assert_eq!(props["leaf"]["published_at"], Value::Null);
    assert_eq!(props["alternates"], json!([]));
    assert_eq!(live.status, 404, "{}", live.text());
}

#[laravel::test]
async fn ac_pvw_11_a_leaf_that_cannot_be_previewed_is_a_conflict() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let not_enabled = preview_url(&app, "ada", leaf_id("leaf.team"), "demo-nl")
        .await
        .expect_err("team is not enabled on demo-nl");
    let no_target = preview_url(&app, "ada", leaf_id("leaf.settings"), "demo-en")
        .await
        .expect_err("settings has no preview target");

    assert_eq!(conflict_reason(&not_enabled), "not_enabled");
    assert_eq!(conflict_reason(&no_target), "no_preview_target");
}

#[laravel::test]
async fn ac_pvw_12_a_layout_leaf_previews_at_its_preview_target() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let menu = get(&app, "leaf.mainMenu", "demo-en").await;
    let mut items = menu["fields"]["items"].clone();
    items[2]["label"] = json!("Updates");
    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id("leaf.mainMenu"),
                "site": "demo-en",
                "base_version": menu["version"],
                "fields": { "items": items },
            }),
        )
        .await
        .expect("eddie updates the main menu");

    let link = preview_url(&app, "ada", leaf_id("leaf.mainMenu"), "demo-en")
        .await
        .expect("ada may preview the main menu");
    let url = link["url"].as_str().expect("a url");
    let preview = fetch(&app, url).await;
    let live = get_on(&app, "demo-en", "/").await;

    assert!(url.starts_with(&format!("{ORIGIN}/?token=")), "{url}");
    assert_eq!(link["target"], "preview-target");
    assert_eq!(preview.status, 200, "{}", preview.text());
    let props = preview.json();
    assert_eq!(props["leaf"]["id"], id("leaf.home"));
    assert_eq!(
        props["layout"]["main_menu"]["fields"]["items"][2]["label"],
        "Updates"
    );
    assert_eq!(props["preview"]["leaf_id"], id("leaf.mainMenu"));
    assert_eq!(props["preview"]["plan"]["content_type"], "menu");
    assert_eq!(live.status, 200, "{}", live.text());
    assert_eq!(
        live.json()["layout"]["main_menu"]["fields"]["items"][2]["label"],
        "News"
    );
}

#[laravel::test]
async fn ac_pvw_13_a_layout_leaf_token_works_only_at_its_preview_target() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.mainMenu", "demo-en").await;
    let token = token_of(&url);

    let response = get_on(&app, "demo-en", &format!("/about?token={token}")).await;

    assert_eq!(response.status, 403, "{}", response.text());
}

#[laravel::test]
async fn ac_pvw_15_preview_url_needs_view_on_the_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = preview_url(&app, "bob", leaf_id("leaf.about"), "demo-en")
        .await
        .expect_err("bob may not view about");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    let form = error.to_json();
    assert!(!json_has_key(&form, "url"), "{form:#}");
}

/// Whether a JSON value has a member `key` anywhere.
fn json_has_key(value: &Value, key: &str) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(name, value)| name == key || json_has_key(value, key)),
        Value::Array(items) => items.iter().any(|item| json_has_key(item, key)),
        _ => false,
    }
}

#[laravel::test]
async fn ac_pvw_16_without_a_renderer_nothing_can_be_previewed() {
    let app = delivery_mini::without_renderer().build().await;
    delivery_mini::content(&app).await;

    let error = app
        .as_user("root")
        .read_json(
            "preview_url",
            json!({ "leaf": delivery_mini::id("mini.hello").to_string(), "site": "mini-en" }),
        )
        .await
        .expect_err("no renderer");

    assert_eq!(conflict_reason(&error), "no_renderer");
}

#[laravel::test]
async fn ac_pvw_17_preview_url_takes_leaf_and_site_and_no_action_is_a_preview() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let reads = app.resolve::<ReadRegistry>();
    let actions = app.resolve::<ActionRegistry>();

    let schema = &reads.get("preview_url").expect("preview_url").input_schema;
    let mut properties: Vec<&str> = schema["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .map(String::as_str)
        .collect();
    properties.sort_unstable();

    assert_eq!(properties, ["leaf", "site"], "{schema:#}");
    let previews: Vec<&str> = actions
        .all()
        .iter()
        .map(|entry| entry.meta.wire_name)
        .filter(|name| name.starts_with("preview"))
        .collect();
    assert!(previews.is_empty(), "{previews:?}");
}

#[laravel::test]
async fn ac_pvw_18_autosave_reload_shows_each_saved_draft() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(PropsJsonRenderer::new().autosave_reload())
        .build()
        .await;
    let url = url_of(&app, "leaf.about", "demo-en").await;

    let first = fetch(&app, &url).await;
    let about = get(&app, "leaf.about", "demo-en").await;
    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id("leaf.about"),
                "site": "demo-en",
                "base_version": about["version"],
                "fields": { "title": "About us and more" },
            }),
        )
        .await
        .expect("eddie updates about");
    let second = fetch(&app, &url).await;
    let live = get_on(&app, "demo-en", "/about").await;

    for response in [&first, &second, &live] {
        assert_eq!(response.status, 200, "{}", response.text());
    }
    let first = first.json();
    assert_eq!(first["fields"]["title"], "About us");
    assert_eq!(second.json()["fields"]["title"], "About us and more");
    assert_eq!(live.json()["fields"]["title"], "About us");
    assert_eq!(first["preview"]["mode"], "autosave-reload");
    assert_eq!(first["preview"]["plan"], Value::Null);
}

#[laravel::test]
async fn ac_pvw_19_a_token_request_with_a_trailing_slash_is_a_preview_not_a_redirect() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.about", "demo-en").await;
    let token = token_of(&url);

    let response = get_on(&app, "demo-en", &format!("/about/?token={token}")).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.header("location"), None);
    let props = response.json();
    assert_eq!(props["leaf"]["id"], id("leaf.about"));
    assert_eq!(props["preview"]["leaf_id"], id("leaf.about"), "{props:#}");
}

#[laravel::test]
async fn ac_pvw_20_a_handshake_fault_suppresses_the_ready_message_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults()
        .set(
            "preview.handshake",
            Fault {
                status: Some(500),
                ..Fault::default()
            },
            1,
        )
        .expect("a valid fault");
    let url = url_of(&app, "leaf.about", "demo-en").await;

    let first = fetch(&app, &url).await;
    let second = fetch(&app, &url).await;

    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(second.status, 200, "{}", second.text());
    assert_eq!(first.json()["preview"]["suppress_ready"], json!(true));
    let preview = &second.json()["preview"];
    assert!(preview.is_object(), "{preview}");
    assert!(preview.get("suppress_ready").is_none(), "{preview}");
}

#[laravel::test]
async fn ac_pvw_22_refs_resolve_limits_and_reference_access() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let many: Vec<String> = (0..201).map(|_| LeafId::new().to_string()).collect();

    let too_many = app
        .as_user("eddie")
        .read_json("refs_resolve", json!({ "site": "demo-en", "leaves": many }))
        .await
        .expect_err("201 ids");
    let denied = app
        .as_user("tess")
        .read_json("refs_resolve", json!({ "site": "brand-b-en" }))
        .await
        .expect_err("tess holds nothing in brand-b");
    let nora = app
        .as_user("nora")
        .read_json(
            "refs_resolve",
            json!({ "site": "demo-en", "leaves": [id("leaf.catEngineering")] }),
        )
        .await
        .expect("nora may reference the leaves of demo");

    assert_eq!(too_many.kind, ErrorKind::InvalidInput, "{too_many}");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    let leaves = nora["leaves"].as_object().expect("leaves");
    assert!(leaves.contains_key(&id("leaf.catEngineering")), "{nora:#}");
}

#[laravel::test]
async fn ac_pvw_23_verify_fails_in_its_order() {
    let first = TestApp::fixture(Fixture::Ux).await;
    let second = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_KEY", K2)
        .build()
        .await;
    let tokens = first.resolve::<PreviewTokens>();
    let (token, _) = tokens.issue(leaf_id("leaf.about"), "demo-en");

    let other_key = second.resolve::<PreviewTokens>().verify(&token, "demo-en");
    let malformed = tokens.verify("x", "demo-en");
    let wrong_site = tokens.verify(&token, "demo-nl");
    first.clock().advance(std::time::Duration::from_secs(3600));
    let expired = tokens.verify(&token, "demo-en");

    assert_eq!(other_key, Err(PreviewTokenError::BadSignature));
    assert_eq!(malformed, Err(PreviewTokenError::Malformed));
    assert_eq!(wrong_site, Err(PreviewTokenError::WrongSite));
    assert_eq!(expired, Err(PreviewTokenError::Expired));
}

#[laravel::test]
async fn ac_pvw_41_a_previous_app_key_still_verifies() {
    let issuer = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_KEY", K1)
        .build()
        .await;
    let rotated = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_KEY", K2)
        .env("APP_PREVIOUS_KEYS", K1)
        .build()
        .await;
    let fresh = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_KEY", K2)
        .build()
        .await;
    let (token, _) = issuer
        .resolve::<PreviewTokens>()
        .issue(leaf_id("leaf.about"), "demo-en");

    let claims = rotated
        .resolve::<PreviewTokens>()
        .verify(&token, "demo-en")
        .expect("a previous key verifies");
    let refused = fresh.resolve::<PreviewTokens>().verify(&token, "demo-en");

    assert_eq!(claims.leaf, leaf_id("leaf.about"));
    assert_eq!(claims.site, "demo-en");
    assert_eq!(refused, Err(PreviewTokenError::BadSignature));
}

#[laravel::test]
async fn ac_pvw_24_an_existing_frame_ancestors_directive_is_replaced() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(PropsJsonRenderer::new().header(
            "Content-Security-Policy",
            "default-src 'self'; frame-ancestors 'none'",
        ))
        .build()
        .await;
    let url = url_of(&app, "leaf.about", "demo-en").await;

    let response = fetch(&app, &url).await;

    assert_eq!(response.status, 200, "{}", response.text());
    let policies: Vec<&str> = response
        .headers
        .iter()
        .filter(|(name, _)| name == "content-security-policy")
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(
        policies,
        [format!(
            "default-src 'self'; frame-ancestors 'self' {}",
            admin_origin(&app)
        )
        .as_str()]
    );
}

#[laravel::test]
async fn ac_pvw_25_extensions_see_the_draft_variant_in_preview() {
    let app = delivery_mini::builder()
        .delivery(|delivery| {
            delivery.extend("page", VariantExtension);
        })
        .build()
        .await;
    delivery_mini::content(&app).await;
    let link = app
        .as_user("root")
        .read_json(
            "preview_url",
            json!({ "leaf": delivery_mini::id("mini.hello").to_string(), "site": "mini-en" }),
        )
        .await
        .expect("root may preview hello");

    let preview = fetch(&app, link["url"].as_str().expect("a url")).await;
    let live = get_on(&app, "mini-en", "/hello").await;

    assert_eq!(preview.status, 200, "{}", preview.text());
    assert_eq!(live.status, 200, "{}", live.text());
    assert_eq!(preview.json()["data"]["variant"], "draft");
    assert_eq!(live.json()["data"]["variant"], "live");
}

#[laravel::test]
async fn ac_pvw_26_a_disabled_leaf_is_not_found_in_preview() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.services", "demo-nl").await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables services on demo-nl");

    let response = fetch(&app, &url).await;

    assert_eq!(response.status, 404, "{}", response.text());
    assert_eq!(response.header("cache-control"), Some("no-store"));
}

// What the ACs above stand on (no AC ID).

#[laravel::test]
async fn preview_url_answers_not_found_for_an_unknown_leaf_or_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let unknown_leaf = preview_url(&app, "ada", LeafId::new(), "demo-en")
        .await
        .expect_err("no such leaf");
    let unknown_site = preview_url(&app, "ada", leaf_id("leaf.about"), "nowhere")
        .await
        .expect_err("no such site");

    assert_eq!(unknown_leaf.kind, ErrorKind::NotFound, "{unknown_leaf}");
    assert_eq!(unknown_site.kind, ErrorKind::NotFound, "{unknown_site}");
}

#[laravel::test]
async fn refs_resolve_leaves_out_what_the_site_would_not_show_and_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refs = app
        .as_user("eddie")
        .read_json(
            "refs_resolve",
            json!({
                "site": "demo-en",
                "leaves": [id("leaf.catEngineering"), id("leaf.contact")],
                "assets": [id("asset.teamAda")],
            }),
        )
        .await
        .expect("eddie may reference the leaves of demo");
    let unknown = app
        .as_user("eddie")
        .read_json("refs_resolve", json!({ "site": "nowhere" }))
        .await
        .expect_err("no such site");

    let leaves = refs["leaves"].as_object().expect("leaves");
    assert_eq!(
        leaves.keys().collect::<Vec<_>>(),
        [&id("leaf.catEngineering")],
        "{refs:#}"
    );
    let engineering = &leaves[&id("leaf.catEngineering")];
    assert_eq!(engineering["title"], "Engineering");
    assert_eq!(engineering["href"], "/categories/engineering");
    assert!(engineering["fields"].is_object(), "{engineering:#}");
    let assets = refs["assets"].as_object().expect("assets");
    assert_eq!(assets[&id("asset.teamAda")]["alt"], "Portrait of Ada");
    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

#[laravel::test]
async fn a_head_request_with_a_token_gets_the_preview_headers_without_a_body() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.about", "demo-en").await;
    let target = url.strip_prefix(ORIGIN).expect("on the kit's origin");

    let response = app
        .request("HEAD", target)
        .host("localhost:8000")
        .send()
        .await;

    assert_eq!(response.status, 200);
    assert!(response.body.is_empty());
    assert_eq!(response.header("cache-control"), Some("private, no-store"));
}

#[laravel::test]
async fn ac_pvw_14_a_preview_of_a_leaf_in_the_trash_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let url = url_of(&app, "leaf.spring", "demo-en").await;
    crate::bin::delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("deleted");

    let response = fetch(&app, &url).await;

    assert_eq!(response.status, 404, "{}", response.text());
    assert_eq!(response.header("cache-control"), Some("no-store"));
}

#[laravel::test]
async fn ac_pvw_21_refs_resolve_leaves_out_drafts_and_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let resolved = app
        .as_user("eddie")
        .read_json(
            "refs_resolve",
            json!({
                "site": "demo-en",
                "leaves": [id("leaf.catEngineering"), id("leaf.contact"), id("leaf.oldPromo")],
                "assets": [id("asset.teamAda"), id("asset.oldBanner")],
            }),
        )
        .await
        .expect("eddie resolves");

    let leaves = resolved["leaves"].as_object().expect("leaves");
    let keys: Vec<&String> = leaves.keys().collect();
    assert_eq!(keys, [&id("leaf.catEngineering")], "{resolved:#}");
    let engineering = &leaves[&id("leaf.catEngineering")];
    assert_eq!(engineering["title"], "Engineering");
    assert_eq!(engineering["href"], "/categories/engineering");
    assert!(!engineering["fields"].is_null(), "{engineering:#}");
    let assets = resolved["assets"].as_object().expect("assets");
    let keys: Vec<&String> = assets.keys().collect();
    assert_eq!(keys, [&id("asset.teamAda")], "{resolved:#}");
    assert_eq!(assets[&id("asset.teamAda")]["alt"], "Portrait of Ada");
}

#[laravel::test]
async fn ac_pvw_42_an_owned_child_leaf_previews_at_its_owner_page() {
    let app = owned::build().await;

    let mut links = Vec::new();
    for name in ["owned.red", "owned.matte"] {
        links.push(
            preview_url(&app, "root", owned::id(name), "shop-en")
                .await
                .unwrap_or_else(|error| panic!("root previews {name}: {error}")),
        );
    }
    let spare = preview_url(&app, "root", owned::id("owned.spare"), "shop-en")
        .await
        .expect_err("a variant under /_data has no preview target");

    for link in &links {
        let url = link["url"].as_str().expect("a url");
        assert!(url.starts_with("http://shop.test/chair?token=v1."), "{url}");
        assert_eq!(link["target"], "owner");
        assert_eq!(link["mode"], "autosave-reload");
    }
    assert_eq!(conflict_reason(&spare), "no_preview_target");
}

#[laravel::test]
async fn ac_pvw_43_the_preview_of_an_owned_child_is_its_owner_pages_working_draft() {
    let app = owned::build().await;
    let root = app.as_user("root");
    let chair = owned::id("owned.chair").to_string();
    let detail = root
        .read_json("leaf_get", json!({ "leaf": chair, "site": "shop-en" }))
        .await
        .expect("root reads the chair");
    root.dispatch_json(
        "leaf_update",
        json!({
            "leaf": chair, "site": "shop-en", "base_version": detail["version"],
            "fields": { "title": "Chair draft" },
        }),
    )
    .await
    .expect("root saves the chair");
    let url = preview_url(&app, "root", owned::id("owned.red"), "shop-en")
        .await
        .expect("root previews red")["url"]
        .as_str()
        .expect("a url")
        .to_owned();

    let response = fetch(&app, &url).await;
    let own_path = fetch(
        &app,
        &format!("http://shop.test/chair/red?token={}", token_of(&url)),
    )
    .await;

    assert_eq!(response.status, 200, "{}", response.text());
    let props = response.json();
    assert_eq!(props["leaf"]["id"], json!(chair));
    assert_eq!(props["leaf"]["title"], "Chair draft");
    assert_eq!(props["seo"]["robots"], "noindex");
    let preview = &props["preview"];
    assert_eq!(
        preview["leaf_id"],
        json!(owned::id("owned.red").to_string())
    );
    assert_eq!(preview["mode"], "autosave-reload");
    assert_eq!(preview["plan"], Value::Null);
    assert_eq!(own_path.status, 403, "{}", own_path.text());
}

#[laravel::test]
async fn ac_pvw_44_refs_resolve_gives_the_full_form_of_full() {
    let app = faq::build().await;
    let shipping = faq::id("faq.shipping").to_string();

    let shallow = app
        .as_user("root")
        .read_json(
            "refs_resolve",
            json!({ "site": "help-en", "leaves": [shipping] }),
        )
        .await
        .expect("root resolves the first-level form");
    let full = app
        .as_user("root")
        .read_json(
            "refs_resolve",
            json!({ "site": "help-en", "full": [shipping] }),
        )
        .await
        .expect("root resolves the full form");

    assert!(shallow.get("full").is_none(), "{shallow:#}");
    let fields = shallow["leaves"][&shipping]["fields"]
        .as_object()
        .expect("fields");
    assert!(!fields.contains_key("answer"), "{fields:?}");
    assert_eq!(full["leaves"], json!({}));
    assert_eq!(
        full["full"][&shipping]["fields"]["answer"]["content"][0]["content"][1]["marks"][0]["attrs"]
            ["href"],
        "/"
    );
    assert_eq!(
        full["full"][&shipping]["fields"]["follow_up"]["fields"],
        Value::Null
    );
}

#[laravel::test]
async fn ac_pvw_45_a_preview_token_reaches_the_routes_of_its_page() {
    let app = routing::build().await;
    let chair = routing::id("routing.chair");
    let url = preview_url(&app, "root", chair, "shop-en")
        .await
        .expect("root previews the chair")["url"]
        .as_str()
        .expect("a url")
        .to_owned();
    let token = token_of(&url);

    let quote = fetch(
        &app,
        &format!("http://routes.test/chair/quote?token={token}"),
    )
    .await;
    let other = fetch(
        &app,
        &format!("http://routes.test/chair/nothing?token={token}"),
    )
    .await;
    let table = fetch(
        &app,
        &format!("http://routes.test/table/quote?token={token}"),
    )
    .await;

    assert_eq!(quote.status, 200, "{}", quote.text());
    let props = quote.json();
    assert_eq!(props["route"]["name"], "quote");
    assert_eq!(props["preview"]["leaf_id"], json!(chair.to_string()));
    assert_eq!(props["seo"]["robots"], "noindex");
    assert_eq!((other.status, table.status), (403, 403));
}

#[laravel::test]
async fn ac_pvw_46_an_editable_not_found_leaf_stays_out_of_preview_errors() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .delivery(|d| {
            d.not_found_leaf("demo-nl", "/over-ons");
        })
        .build()
        .await;
    let url = url_of(&app, "leaf.services", "demo-nl").await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({
                "leaf": id("leaf.services"), "site": "demo-nl"
            }),
        )
        .await
        .unwrap();
    let preview = fetch(&app, &url).await;
    assert_eq!(preview.status, 404);
    assert_eq!(preview.header("cache-control"), Some("no-store"));
    assert!(preview.json().get("leaf").is_none());
    let live = get_on(&app, "demo-nl", "/missing").await;
    assert_eq!(live.status, 404);
    assert_eq!(live.json()["leaf"]["id"], id("leaf.about"));
    let invalid = get_on(&app, "demo-nl", "/missing?token=invalid").await;
    assert_eq!(invalid.status, 403);
    assert!(!invalid.text().contains(&id("leaf.about")));
}
