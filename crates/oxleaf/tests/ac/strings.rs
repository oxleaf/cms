//! Site strings across the application boundary: authorization, transports and renderers.

use oxleaf::Oxleaf;
use oxleaf::testing::{Fixture, TestApp, ux};
use serde_json::{Value, json};

use crate::schemas::delivery_mini;

const SOURCE: &str = r#"{
    "cta.read": {"text":"Read more","description":"An article link","editable":true},
    "nav.cart": {"text":"{who}: {n, plural, =0 {No items} one {# item} other {# items}}","description":"Basket"}
}"#;

fn register(ox: &mut Oxleaf) {
    ox.strings("en", SOURCE).locale(
        "nl",
        r#"{
        "nav.cart":"{who}: {n, plural, =0 {Geen artikelen} one {# artikel} other {# artikelen}}"
    }"#,
    );
}

#[laravel::test]
async fn strings_invalid_catalogues_fail_at_boot_with_the_key_and_locale() {
    let result = delivery_mini::configured(|ox| {
        ox.strings("en", SOURCE)
            .locale("nl", r#"{"cta.read":"{unknown}"}"#);
    })
    .try_build()
    .await;
    let failure = result.err().expect("invalid placeholder prevents boot");
    for expected in ["site.strings_invalid", "nl", "cta.read", "arguments"] {
        assert!(failure.message.contains(expected), "{}", failure.message);
    }
}

#[laravel::test]
async fn strings_missing_is_the_same_scoped_read_over_cli_and_mcp() {
    let app = TestApp::builder()
        .configure(|ox| {
            ux::configure(ox);
            register(ox);
        })
        .seed(Fixture::Ux)
        .build()
        .await;
    let input = json!({"site": "demo-nl"});
    let response = crate::mcp::call_tool(
        &app,
        ux::FIXTURE_AGENT_TOKEN,
        "strings_missing",
        input.clone(),
    )
    .await;
    assert_eq!(crate::mcp::result(&response)["isError"], false);
    let report = crate::mcp::structured(&response);
    assert_eq!(
        report,
        json!({
            "site":"demo-nl","locale":"nl","page":1,"per_page":50,"total":1,
            "items":[{"key":"cta.read","source":"Read more","description":"An article link",
                "editable":true,"fallback":"group","fallback_locale":"en"}]
        })
    );
    let cli = app
        .command(&[
            "oxleaf:strings:missing",
            "--as",
            "ada@oxleaf.test",
            "--site",
            "demo-nl",
            "--json",
        ])
        .await;
    assert_eq!(cli.exit_code, 0, "{cli:?}");
    assert_eq!(
        serde_json::from_str::<Value>(&cli.stdout).expect("CLI JSON"),
        report
    );

    for site in ["brand-b-en", "unknown"] {
        let response = crate::mcp::call_tool(
            &app,
            ux::FIXTURE_AGENT_TOKEN,
            "strings_missing",
            json!({"site":site}),
        )
        .await;
        assert_eq!(crate::mcp::result(&response)["isError"], true, "{site}");
        assert!(
            !response.message.to_string().contains("An article link"),
            "{site}"
        );
    }
    let empty = app
        .as_user("ada")
        .read_json("strings_missing", json!({"site":"demo-nl","page":2}))
        .await
        .expect("page 2");
    assert_eq!(empty["items"], json!([]));
    let invalid = app
        .as_user("ada")
        .read_json("strings_missing", json!({"site":"demo-nl","page":0}))
        .await
        .expect_err("bad page number");
    assert_eq!(invalid.kind, oxleaf::ErrorKind::InvalidInput);
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn strings_check_distinguishes_missing_unknown_and_unused_and_extract_never_writes() {
    let app = delivery_mini::configured(register)
        .views(&[(
            "test.jinja",
            r#"{{ oxleaf_t('cta.read') }} {{ oxleaf_t("typo.read") }}"#,
        )])
        .build()
        .await;
    let output = app.command(&["oxleaf:strings:extract", "--json"]).await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(
        serde_json::from_str::<Value>(&output.stdout).expect("keys"),
        json!({"keys":["cta.read", "typo.read"]})
    );
    let output = app.command(&["oxleaf:strings:check", "--json"]).await;
    assert_eq!(output.exit_code, 10, "{output:?}");
    let report = serde_json::from_str::<Value>(&output.stdout).expect("report");
    assert_eq!(report["missing"][0]["site"], "mini-nl");
    assert_eq!(report["missing"][0]["items"][0]["key"], "cta.read");
    assert_eq!(report["unused"], json!(["nav.cart"]));
    assert_eq!(report["unknown"], json!(["typo.read"]));
    assert!(app.write_log().is_empty());
}

#[cfg(feature = "minijinja")]
#[laravel::test]
async fn strings_minijinja_uses_the_request_locale_and_escapes_values_on_a_404() {
    let app = delivery_mini::configured(register)
        .renderer(oxleaf::render::minijinja::renderer())
        .delivery(|delivery| { delivery.not_found_page("not-found"); })
        .views(&crate::mj::MINI_TEMPLATES)
        .views(&[("not-found.html", r#"<h1>{{ oxleaf_t("nav.cart", n=2, who="<i>Ada</i>") }}</h1><p>{{ oxleaf_t("cta.read") }}</p>"#)])
        .build().await;
    for (site, text) in [("mini-en", "2 items"), ("mini-nl", "2 artikelen")] {
        let response = app.request("GET", "/missing").site(site).send().await;
        assert_eq!(response.status, 404, "{}", response.text());
        let html = response.text();
        assert!(!html.contains("<i>"), "{html}");
        assert!(html.contains("&lt;i&gt;Ada"), "{html}");
        assert!(html.contains(text), "{html}");
        assert!(html.contains("<p>Read more</p>"), "{html}");
    }
}

#[cfg(feature = "inertia")]
#[laravel::test]
async fn strings_inertia_sends_only_current_messages_once_per_site_including_404() {
    let app = delivery_mini::configured(register)
        .renderer(oxleaf::render::inertia::renderer())
        .delivery(|delivery| {
            delivery.not_found_page("NotFound");
        })
        .build()
        .await;
    delivery_mini::content(&app).await;
    let response = app
        .request("GET", "/hello")
        .site("mini-en")
        .inertia()
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let page: Value = serde_json::from_slice(&response.body).expect("Inertia page");
    assert_eq!(page["props"]["oxleafStrings"]["cta.read"], "Read more");
    assert_eq!(page["props"]["oxleafStrings"]["nav.cart"]["locale"], "en");
    assert!(!response.text().contains("An article link"));
    assert!(!response.text().contains("artikelen"));
    let key = page["onceProps"]
        .as_object()
        .expect("once")
        .keys()
        .find(|key| key.starts_with("oxleaf-strings-mini-en-"))
        .expect("site-specific version");
    for (site, expected) in [("mini-en", Value::Null), ("mini-nl", json!("nl"))] {
        let response = app
            .request("GET", "/missing")
            .site(site)
            .inertia()
            .header("X-Inertia-Except-Once-Props", key)
            .send()
            .await;
        assert_eq!(response.status, 404, "{}", response.text());
        let page: Value = serde_json::from_slice(&response.body).expect("404 page");
        assert_eq!(
            page["props"]["oxleafStrings"]["nav.cart"]["locale"], expected,
            "{page}"
        );
        assert_eq!(
            page["props"].get("oxleafStrings").is_some(),
            site == "mini-nl"
        );
    }
}
