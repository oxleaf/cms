//! REDIRECT: the redirects of a site: how a site answers them, the manual redirects through the
//! actions, the CLI and MCP, and `redirect_list`.
//!
//! Unless a test names the schema `Owned`, it builds the UX fixture, whose two redirects are `/about-us` to `leaf.about` (301,
//! automatic) and `/old-contact` to the URL `/contact` (301, manual) on `demo-en`. Its kit renderer
//! answers the leaf props as JSON. The `cli` checks run the `starter` binary, which the gate
//! `build` builds. Every test runs on both databases.

use oxleaf::action::{ActionRegistry, ContentEvent as _, ErrorData};
use oxleaf::auth::CreateToken;
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{Fixture, TestApp, TestResponse};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::cli::{newest_audit, one_json_line, starter};
use crate::mcp::{call_tool, names, result, structured};
use crate::schemas::owned;

/// The identifier of a symbolic name of the UX seed, as a JSON string.
fn uid(app: &TestApp, name: &str) -> Value {
    json!(app.id(name).to_string())
}

/// `GET path` on a site.
async fn get(app: &TestApp, site: &str, path: &str) -> TestResponse {
    app.request("GET", path).site(site).send().await
}

/// Asserts a redirect answer: the status, the `Location` and an empty body.
#[track_caller]
fn assert_redirect(response: &TestResponse, status: u16, location: &str) {
    assert_eq!(response.status, status, "{}", response.text());
    assert_eq!(
        response.header("location"),
        Some(location),
        "{:?}",
        response.header("location")
    );
    assert!(response.body.is_empty(), "{}", response.text());
}

/// `CreateRedirect` as `user` with this input.
#[allow(
    clippy::result_large_err,
    reason = "it returns the dispatch's oxleaf::Error"
)]
async fn create(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json("redirect_create", input)
        .await
}

/// `CreateRedirect` as `ada` on `demo-en` from `from` to the URL `url`, which must succeed.
async fn create_url(app: &TestApp, site: &str, from: &str, url: &str) -> Value {
    create(
        app,
        "ada",
        json!({ "site": site, "from": from, "to": { "url": url } }),
    )
    .await
    .unwrap_or_else(|error| panic!("ada redirects {from} to {url} on {site}: {error}"))
}

/// `redirect_list` as `user` with this input.
#[allow(
    clippy::result_large_err,
    reason = "it returns the read's oxleaf::Error"
)]
async fn list(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user).read_json("redirect_list", input).await
}

/// The `from` values of the items of `eddie`'s `redirect_list` with this input, in order.
async fn froms(app: &TestApp, input: Value) -> Vec<String> {
    list(app, "eddie", input)
        .await
        .expect("eddie lists the redirects")["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["from"].as_str().expect("a from").to_owned())
        .collect()
}

/// The item of `ada`'s `redirect_list` for a site with this `from`, if any.
async fn item_from(app: &TestApp, site: &str, from: &str) -> Option<Value> {
    list(app, "ada", json!({ "site": site }))
        .await
        .expect("ada lists the redirects")["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["from"] == from)
        .cloned()
}

/// The number of stored redirects.
async fn stored(app: &TestApp) -> u64 {
    app.database().count("oxleaf_redirects").await
}

/// The problems of a `ValidationFailed` error, as (path, key).
#[track_caller]
fn problems(error: &Error) -> Vec<(String, String)> {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    error.to_json()["error"]["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|problem| {
            (
                problem["path"].as_str().expect("a path").to_owned(),
                problem["key"].as_str().expect("a key").to_owned(),
            )
        })
        .collect()
}

/// The JSON forms of the emitted events with this name, oldest first.
fn events_named(app: &TestApp, name: &str) -> Vec<Value> {
    app.events()
        .iter()
        .filter(|event| event.name() == name)
        .map(|event| event.to_json())
        .collect()
}

#[laravel::test]
async fn ac_redirect_01_the_fixture_redirects_answer_with_301_and_an_empty_body() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let about_us = get(&app, "demo-en", "/about-us").await;
    let old_contact = get(&app, "demo-en", "/old-contact").await;

    assert_redirect(&about_us, 301, "/about");
    assert_redirect(&old_contact, 301, "/contact");
}

#[laravel::test]
async fn ac_redirect_09_a_manual_redirect_to_an_unpublished_leaf_answers_302() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = create(
        &app,
        "ada",
        json!({
            "site": "demo-en", "from": "/promo",
            "to": { "leaf": uid(&app, "leaf.spring") }, "type": 302,
        }),
    )
    .await
    .expect("ada creates the redirect");

    assert_eq!(output["origin"], "manual", "{output:#}");
    assert_eq!(output["type"], 302, "{output:#}");
    assert_eq!(output["from"], "/promo", "{output:#}");
    assert_eq!(output["to"], json!({ "leaf": uid(&app, "leaf.spring") }));
    assert_redirect(
        &get(&app, "demo-en", "/promo").await,
        302,
        "/spring-campaign",
    );
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "redirect_created", "{entry:#}");
    assert_eq!(entry["target"]["kind"], "redirect", "{entry:#}");
    assert_eq!(entry["target"]["id"], output["id"], "{entry:#}");
    assert_eq!(entry["target"]["label"], "/promo", "{entry:#}");
    assert_eq!(entry["site"], "demo-en", "{entry:#}");
    let created = events_named(&app, "RedirectCreated");
    assert_eq!(created.len(), 1, "{created:#?}");
    assert_eq!(created[0]["redirect"], output["id"]);
    assert_eq!(created[0]["from"], "/promo");
    assert_eq!(created[0]["origin"], "manual");
    assert_eq!(created[0]["site"], "demo-en");
}

#[laravel::test]
async fn ac_redirect_10_each_rule_of_from_has_its_key_and_stores_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = stored(&app).await;

    for (from, key) in [
        ("promo", "redirect.fromFormat"),
        ("/a b", "redirect.fromInvalid"),
        ("/a?x=1", "redirect.fromInvalid"),
        ("/_data/x", "redirect.fromInvalid"),
        ("/about", "redirect.pathInUse"),
        ("/old-contact", "redirect.duplicate"),
    ] {
        let error = create(
            &app,
            "ada",
            json!({ "site": "demo-en", "from": from, "to": { "url": "/services" } }),
        )
        .await
        .expect_err("refused");
        assert_eq!(
            problems(&error),
            [("from".to_owned(), key.to_owned())],
            "{from}"
        );
    }
    assert_eq!(stored(&app).await, before);
}

#[laravel::test]
async fn ac_redirect_12_a_target_that_leads_back_to_from_is_redirect_self() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = stored(&app).await;

    for (from, url) in [("/x", "/x"), ("/x", "/x?a=1"), ("/contact", "/old-contact")] {
        let error = create(
            &app,
            "ada",
            json!({ "site": "demo-en", "from": from, "to": { "url": url } }),
        )
        .await
        .expect_err("refused");
        assert_eq!(
            problems(&error),
            [("to".to_owned(), "redirect.self".to_owned())],
            "{from} to {url}"
        );
    }
    assert_eq!(stored(&app).await, before);
}

#[laravel::test]
async fn ac_redirect_13_type_307_and_a_target_with_both_members_are_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = stored(&app).await;

    let status = create(
        &app,
        "ada",
        json!({ "site": "demo-en", "from": "/x", "to": { "url": "/services" }, "type": 307 }),
    )
    .await
    .expect_err("refused");
    let both = create(
        &app,
        "ada",
        json!({
            "site": "demo-en", "from": "/x",
            "to": { "leaf": uid(&app, "leaf.about"), "url": "/services" },
        }),
    )
    .await
    .expect_err("refused");
    let neither = create(
        &app,
        "ada",
        json!({ "site": "demo-en", "from": "/x", "to": {} }),
    )
    .await
    .expect_err("refused");

    for error in [status, both, neither] {
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    }
    assert_eq!(stored(&app).await, before);
}

#[laravel::test]
async fn ac_redirect_14_creating_needs_redirects_manage_on_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = stored(&app).await;
    let input = json!({ "site": "demo-en", "from": "/old", "to": { "url": "/about" } });

    let eddie = create(&app, "eddie", input.clone())
        .await
        .expect_err("eddie holds redirects.view only");
    let bob = create(&app, "bob", input)
        .await
        .expect_err("bob holds nothing on demo-en");

    for error in [eddie, bob] {
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    }
    assert_eq!(stored(&app).await, before);
    let brand_b = create(
        &app,
        "bob",
        json!({ "site": "brand-b-en", "from": "/old", "to": { "url": "/about" } }),
    )
    .await
    .expect("bob redirects on brand-b-en");
    assert_eq!(brand_b["site"], "brand-b-en", "{brand_b:#}");
    assert_eq!(stored(&app).await, before + 1);
}

#[laravel::test]
async fn ac_redirect_16_redirect_list_filters_by_origin_and_by_text_without_case() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let manual = froms(&app, json!({ "site": "demo-en", "origin": "manual" })).await;
    let old = froms(&app, json!({ "site": "demo-en", "q": "old" })).await;
    let about_us = froms(&app, json!({ "site": "demo-en", "q": "ABOUT US" })).await;
    let none = froms(&app, json!({ "site": "demo-en", "q": "zzz" })).await;

    assert_eq!(manual, ["/old-contact"]);
    assert_eq!(old, ["/old-contact"]);
    assert_eq!(about_us, ["/about-us"]);
    assert!(none.is_empty(), "{none:?}");
}

#[laravel::test]
async fn ac_redirect_17_redirect_list_needs_redirects_view_on_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let tess = list(&app, "tess", json!({ "site": "demo-nl" }))
        .await
        .expect_err("tess holds no redirects.view on demo-nl");
    let bob = list(&app, "bob", json!({ "site": "demo-en" }))
        .await
        .expect_err("bob holds nothing on demo-en");
    let ada = list(&app, "ada", json!({ "site": "demo-nl" }))
        .await
        .expect("ada lists demo-nl");

    for error in [tess, bob] {
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    }
    assert_eq!(ada["total"], 0, "{ada:#}");
    assert_eq!(ada["items"], json!([]), "{ada:#}");
}

#[laravel::test]
async fn ac_redirect_18_updating_a_manual_redirect_keeps_its_creation_time() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let redirect = uid(&app, "redirect.oldContact");

    let output = app
        .as_user("ada")
        .dispatch_json(
            "redirect_update",
            json!({
                "redirect": redirect, "type": 302,
                "to": { "url": "https://example.com/c?x=1" },
            }),
        )
        .await
        .expect("ada updates the redirect");

    let response = get(&app, "demo-en", "/old-contact?y=2").await;
    assert_redirect(&response, 302, "https://example.com/c?x=1");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "redirect_updated", "{entry:#}");
    assert_eq!(
        entry["details"]["changed"],
        json!(["to", "type"]),
        "{entry:#}"
    );
    assert_eq!(output["created_at"], "2026-11-16T10:00:00Z", "{output:#}");
    let item = item_from(&app, "demo-en", "/old-contact")
        .await
        .expect("still listed");
    assert_eq!(item["created_at"], "2026-11-16T10:00:00Z", "{item:#}");
    assert_eq!(item["type"], 302, "{item:#}");
}

#[laravel::test]
async fn ac_redirect_19_an_automatic_redirect_cannot_be_updated_but_can_be_deleted() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let redirect = uid(&app, "redirect.aboutUs");
    let ada = app.as_user("ada");

    let update = ada
        .dispatch_json(
            "redirect_update",
            json!({ "redirect": redirect, "type": 302 }),
        )
        .await
        .expect_err("refused");
    assert_eq!(update.kind, ErrorKind::Conflict, "{update}");
    assert!(
        matches!(&update.data, ErrorData::Conflict { reason, .. } if reason == "automatic_redirect"),
        "{update}"
    );
    assert_redirect(&get(&app, "demo-en", "/about-us").await, 301, "/about");

    ada.dispatch_json("redirect_delete", json!({ "redirect": redirect }))
        .await
        .expect("ada deletes the automatic redirect");

    assert_eq!(get(&app, "demo-en", "/about-us").await.status, 404);
}

#[laravel::test]
async fn ac_redirect_20_deleting_the_manual_redirect_is_audited_and_emitted() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let redirect = uid(&app, "redirect.oldContact");

    let output = app
        .as_user("ada")
        .dispatch_json("redirect_delete", json!({ "redirect": redirect }))
        .await
        .expect("ada deletes the redirect");

    assert_eq!(output, json!({}));
    assert_eq!(get(&app, "demo-en", "/old-contact").await.status, 404);
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "redirect_deleted", "{entry:#}");
    assert_eq!(entry["target"]["label"], "/old-contact", "{entry:#}");
    assert_eq!(entry["target"]["id"], redirect, "{entry:#}");
    assert_eq!(entry["site"], "demo-en", "{entry:#}");
    assert_eq!(
        entry["details"],
        json!({ "from": "/old-contact", "origin": "manual" }),
        "{entry:#}"
    );
    let deleted = events_named(&app, "RedirectDeleted");
    assert_eq!(deleted.len(), 1, "{deleted:#?}");
    assert_eq!(deleted[0]["redirect"], redirect);
    assert_eq!(deleted[0]["from"], "/old-contact");
}

#[laravel::test]
async fn ac_redirect_21_unknown_targets_are_not_found_and_another_site_is_denied() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let unknown = "00000000-0000-4000-8000-00000000dead";
    let ada = app.as_user("ada");

    let update = ada
        .dispatch_json(
            "redirect_update",
            json!({ "redirect": unknown, "type": 302 }),
        )
        .await
        .expect_err("no such redirect");
    let delete = ada
        .dispatch_json("redirect_delete", json!({ "redirect": unknown }))
        .await
        .expect_err("no such redirect");
    let site = create(
        &app,
        "ada",
        json!({ "site": "no-such-site", "from": "/x", "to": { "url": "/services" } }),
    )
    .await
    .expect_err("no such site");
    let bob = app
        .as_user("bob")
        .dispatch_json(
            "redirect_delete",
            json!({ "redirect": uid(&app, "redirect.oldContact") }),
        )
        .await
        .expect_err("bob holds nothing on demo-en");

    for (error, resource) in [(update, "redirect"), (delete, "redirect"), (site, "site")] {
        assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
        assert!(
            matches!(&error.data, ErrorData::NotFound { resource: named, .. } if named == resource),
            "{error}"
        );
    }
    assert_eq!(bob.kind, ErrorKind::PermissionDenied, "{bob}");
    let listed = list(&app, "eddie", json!({ "site": "demo-en" }))
        .await
        .expect("eddie lists the redirects");
    let item = listed["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["from"] == "/old-contact")
        .cloned()
        .expect("the manual redirect is still there");
    assert_eq!(item["type"], 301, "{item:#}");
}

#[laravel::test]
async fn ac_redirect_22_a_chain_of_url_redirects_is_one_temporary_answer() {
    let app = TestApp::fixture(Fixture::Ux).await;
    create_url(&app, "demo-en", "/a", "/b").await;
    create(
        &app,
        "ada",
        json!({ "site": "demo-en", "from": "/b", "to": { "url": "/c" }, "type": 302 }),
    )
    .await
    .expect("ada redirects /b to /c");

    let response = get(&app, "demo-en", "/a").await;

    assert_redirect(&response, 302, "/c");
}

#[laravel::test]
async fn ac_redirect_23_the_query_is_added_and_a_trailing_slash_finds_the_redirect() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let query = get(&app, "demo-en", "/about-us?x=1").await;
    let slash = get(&app, "demo-en", "/about-us/").await;

    assert_redirect(&query, 301, "/about?x=1");
    assert_redirect(&slash, 301, "/about");
}

#[laravel::test]
async fn ac_redirect_24_a_prefixed_site_answers_with_its_prefix_and_only_its_own_redirects() {
    let app = TestApp::fixture(Fixture::Ux).await;
    create(
        &app,
        "ada",
        json!({ "site": "demo-nl", "from": "/oud", "to": { "leaf": uid(&app, "leaf.about") } }),
    )
    .await
    .expect("ada redirects /oud on demo-nl");
    create_url(&app, "demo-nl", "/start", "/diensten#top").await;

    let oud = get(&app, "demo-nl", "/oud").await;
    let start = get(&app, "demo-nl", "/start?a=1").await;
    let english = get(&app, "demo-en", "/oud").await;

    assert_redirect(&oud, 301, "/nl/over-ons");
    assert_redirect(&start, 301, "/nl/diensten?a=1#top");
    assert_eq!(english.status, 404, "{}", english.text());
}

#[laravel::test]
async fn ac_redirect_27_a_leaf_target_disabled_on_the_site_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;
    create(
        &app,
        "ada",
        json!({ "site": "demo-nl", "from": "/d", "to": { "leaf": uid(&app, "leaf.services") } }),
    )
    .await
    .expect("ada redirects /d on demo-nl");
    assert_redirect(&get(&app, "demo-nl", "/d").await, 301, "/nl/diensten");

    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": uid(&app, "leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables services on demo-nl");
    let response = get(&app, "demo-nl", "/d").await;

    assert_eq!(response.status, 404, "{}", response.text());
}

#[laravel::test]
async fn ac_redirect_28_the_stored_from_loses_its_trailing_slash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = create_url(&app, "demo-en", "/promo/", "/services").await;

    assert_eq!(output["from"], "/promo", "{output:#}");
    let item = item_from(&app, "demo-en", "/promo").await.expect("listed");
    assert_eq!(item["id"], output["id"]);
    let rows = app
        .database()
        .query(
            "SELECT from_path FROM oxleaf_redirects WHERE id = $1",
            &[output["id"].clone()],
        )
        .await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["from_path"], "/promo");
    for path in ["/promo", "/promo/"] {
        assert_redirect(&get(&app, "demo-en", path).await, 301, "/services");
    }
}

#[laravel::test]
async fn ac_redirect_29_head_answers_like_get_and_the_case_must_match() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let head = app
        .request("HEAD", "/about-us")
        .site("demo-en")
        .send()
        .await;
    let other_case = get(&app, "demo-en", "/About-Us").await;

    assert_redirect(&head, 301, "/about");
    assert_eq!(other_case.status, 404, "{}", other_case.text());
}

#[laravel::test]
async fn ac_redirect_31_the_registry_lists_the_three_redirect_actions() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    for (name, wire_name) in [
        ("CreateRedirect", "redirect_create"),
        ("UpdateRedirect", "redirect_update"),
        ("DeleteRedirect", "redirect_delete"),
    ] {
        let entry = actions
            .by_name(name)
            .unwrap_or_else(|| panic!("{name} is registered"));
        assert_eq!(entry.meta.wire_name, wire_name);
        assert_eq!(
            actions.get(wire_name).map(|entry| entry.meta.name),
            Some(name)
        );
    }
    let commands = app.command_names();
    for command in [
        "oxleaf:redirect:create",
        "oxleaf:redirect:update",
        "oxleaf:redirect:delete",
    ] {
        assert!(
            commands.iter().any(|listed| listed == command),
            "{command}: {commands:?}"
        );
    }
}

#[laravel::test]
async fn ac_redirect_32_redirect_create_on_the_cli_is_audited_as_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let args: Vec<String> = [
        "oxleaf:redirect:create",
        "--as",
        "ada@oxleaf.test",
        "--input",
        r#"{ "site": "demo-en", "from": "/cli", "to": { "url": "/services" } }"#,
    ]
    .map(str::to_owned)
    .to_vec();

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let item = item_from(&app, "demo-en", "/cli").await.expect("listed");
    assert_eq!(item["origin"], "manual", "{item:#}");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "redirect_created", "{entry:#}");
    assert_eq!(entry["source"], "cli", "{entry:#}");
}

#[laravel::test]
async fn ac_redirect_33_a_path_without_a_slash_on_the_cli_exits_7() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let args: Vec<String> = [
        "oxleaf:redirect:create",
        "--as",
        "ada@oxleaf.test",
        "--input",
        r#"{ "site": "demo-en", "from": "nope", "to": { "url": "/services" } }"#,
    ]
    .map(str::to_owned)
    .to_vec();

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 7, "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "validation_failed", "{error}");
    let keys: Vec<&str> = error["error"]["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .filter_map(|problem| problem["key"].as_str())
        .collect();
    assert_eq!(keys, ["redirect.fromFormat"], "{error}");
}

#[laravel::test]
async fn ac_redirect_34_a_token_without_publish_neither_lists_nor_calls_redirect_create() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let tools = app
        .mcp()
        .token(FIXTURE_AGENT_TOKEN)
        .call("tools/list", json!({}))
        .await;
    let listed = names(&tools);
    let call = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "redirect_create",
        json!({ "site": "demo-en", "from": "/mcp", "to": { "url": "/services" } }),
    )
    .await;

    assert!(listed.contains(&"redirect_list".to_owned()), "{listed:?}");
    let listing = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "redirect_list",
        json!({ "site": "demo-en" }),
    )
    .await;
    assert_eq!(result(&listing)["isError"], false, "{:#}", listing.message);
    assert_eq!(
        structured(&listing),
        list(&app, "eddie", json!({ "site": "demo-en" }))
            .await
            .expect("view redirects")
    );
    let denied = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "redirect_list",
        json!({ "site": "brand-b-en" }),
    )
    .await;
    assert_eq!(result(&denied)["isError"], true, "{:#}", denied.message);
    for tool in ["redirect_create", "redirect_update", "redirect_delete"] {
        assert!(!listed.contains(&tool.to_owned()), "{tool}: {listed:?}");
    }
    let error = &call.message["error"];
    assert_eq!(error["code"], -32602, "{:#}", call.message);
    assert_eq!(error["message"], "Unknown tool: redirect_create");
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert!(
        !froms(&app, json!({ "site": "demo-en" }))
            .await
            .contains(&"/mcp".to_owned())
    );
}

#[laravel::test]
async fn ac_redirect_35_five_hops_answer_and_six_are_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;
    for (from, to) in [
        ("/c1", "/c2"),
        ("/c2", "/c3"),
        ("/c3", "/c4"),
        ("/c4", "/c5"),
        ("/c5", "/c6"),
        ("/c6", "/c7"),
        ("/c7", "/services"),
    ] {
        create_url(&app, "demo-en", from, to).await;
    }

    let five = get(&app, "demo-en", "/c2").await;
    let six = get(&app, "demo-en", "/c1").await;

    assert_redirect(&five, 301, "/services");
    assert_eq!(six.status, 404, "{}", six.text());
}

#[laravel::test]
async fn ac_redirect_36_a_token_with_publish_creates_a_redirect_through_mcp() {
    // The kit serves the admin on the host of `demo-en`, where `/mcp` is the MCP endpoint; on an
    // admin origin of its own, `/mcp` on `demo-en` is a path of the site.
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_ADMIN_URL", "http://admin.localhost:8000")
        .build()
        .await;
    let secret = app
        .as_user("ada")
        .dispatch(CreateToken {
            name: "Redirect agent".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(json!({ "demo-en": ["view", "edit", "publish"] }))
                .expect("scopes"),
        })
        .await
        .expect("ada creates a token")
        .secret;

    let tools = app.mcp().token(&secret).call("tools/list", json!({})).await;
    let call = call_tool(
        &app,
        &secret,
        "redirect_create",
        json!({ "site": "demo-en", "from": "/mcp", "to": { "url": "/services" } }),
    )
    .await;

    assert!(
        names(&tools).contains(&"redirect_create".to_owned()),
        "{:?}",
        names(&tools)
    );
    assert_eq!(result(&call)["isError"], false, "{:#}", call.message);
    let created = structured(&call);
    assert_eq!(created["from"], "/mcp", "{created:#}");
    assert_eq!(created["type"], 301, "{created:#}");
    assert_eq!(created["origin"], "manual", "{created:#}");
    assert_redirect(&get(&app, "demo-en", "/mcp").await, 301, "/services");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "redirect_created", "{entry:#}");
    assert_eq!(entry["source"], "mcp", "{entry:#}");
    assert_eq!(entry["actor"]["kind"], "token", "{entry:#}");
}

#[laravel::test]
async fn ac_cli_20_redirect_create_with_field_flags_prints_the_redirect() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let args: Vec<String> = [
        "oxleaf:redirect:create",
        "--as",
        "ada@oxleaf.test",
        "--site",
        "demo-en",
        "--from",
        "/promo",
        "--to",
        r#"{"url":"/contact"}"#,
    ]
    .map(str::to_owned)
    .to_vec();

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let printed = one_json_line(&output.stdout);
    let id = printed["id"].as_str().expect("a redirect identifier");
    assert!(id.parse::<oxleaf::id::RedirectId>().is_ok(), "{printed}");
    let item = item_from(&app, "demo-en", "/promo").await.expect("listed");
    assert_eq!(item["id"], printed["id"], "{item:#}");
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "redirect_created", "{entry:#}");
    assert_eq!(entry["source"], "cli", "{entry:#}");
    assert_eq!(entry["site"], "demo-en", "{entry:#}");
}

// What the ACs above stand on (no AC ID).

#[laravel::test]
async fn a_redirect_that_closes_a_loop_through_the_stored_target_is_refused_on_update() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = create_url(&app, "demo-en", "/x", "/old-contact").await;

    // `/old-contact` leads to `/contact`, so moving `/x` to `/contact` closes the loop.
    let error = app
        .as_user("ada")
        .dispatch_json(
            "redirect_update",
            json!({ "redirect": created["id"], "from": "/contact" }),
        )
        .await
        .expect_err("refused");

    assert_eq!(
        problems(&error),
        [("to".to_owned(), "redirect.self".to_owned())]
    );
}

#[laravel::test]
async fn an_update_that_changes_nothing_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let redirect = uid(&app, "redirect.oldContact");

    let output = app
        .as_user("ada")
        .dispatch_json(
            "redirect_update",
            json!({ "redirect": redirect, "from": "/old-contact/", "type": 301 }),
        )
        .await
        .expect("a no-op");

    assert_eq!(output["updated_at"], "2026-11-16T10:00:00Z", "{output:#}");
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert!(events_named(&app, "RedirectUpdated").is_empty());
}

#[laravel::test]
async fn a_leaf_in_the_trash_and_a_leaf_of_another_group_are_no_target() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for leaf in ["leaf.oldPromo", "leaf.bAbout", "leaf.settings"] {
        let error = create(
            &app,
            "ada",
            json!({ "site": "demo-en", "from": "/x", "to": { "leaf": uid(&app, leaf) } }),
        )
        .await
        .expect_err("refused");
        assert_eq!(
            problems(&error),
            [("to".to_owned(), "redirect.targetInvalid".to_owned())],
            "{leaf}"
        );
    }
    for url in ["ftp://example.com", "//evil.example", "javascript:alert(1)"] {
        let error = create(
            &app,
            "ada",
            json!({ "site": "demo-en", "from": "/x", "to": { "url": url } }),
        )
        .await
        .expect_err("refused");
        assert_eq!(
            problems(&error),
            [("to".to_owned(), "redirect.targetInvalid".to_owned())],
            "{url}"
        );
    }
}

#[laravel::test]
async fn the_audit_target_of_a_deleted_redirect_is_gone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = create_url(&app, "demo-en", "/gone", "/services").await;
    let seq = newest_audit(&app).await["seq"].clone();
    app.as_user("ada")
        .dispatch_json("redirect_delete", json!({ "redirect": created["id"] }))
        .await
        .expect("ada deletes it");

    let entry = app
        .as_user("ada")
        .read_json("audit_get", json!({ "seq": seq }))
        .await
        .expect("ada reads the entry");

    assert_eq!(entry["code"], "redirect_created", "{entry:#}");
    assert_eq!(entry["target"]["state"], "gone", "{entry:#}");
    let newest = newest_audit(&app).await;
    assert_eq!(newest["target"]["state"], "gone", "{newest:#}");
}

#[laravel::test]
async fn the_redirect_actions_and_read_have_the_meta_and_inputs_of_the_catalogue() {
    use oxleaf::action::{Permission, ReadRegistry};
    use oxleaf::auth::Capability;

    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();
    let manage = [Permission::Capability(Capability::RedirectsManage)];

    for (wire, code, event, destructive, properties, required) in [
        (
            "redirect_create",
            "redirect_created",
            "RedirectCreated",
            false,
            &["site", "from", "to", "type"][..],
            &["from", "site", "to"][..],
        ),
        (
            "redirect_update",
            "redirect_updated",
            "RedirectUpdated",
            false,
            &["redirect", "from", "to", "type"][..],
            &["redirect"][..],
        ),
        (
            "redirect_delete",
            "redirect_deleted",
            "RedirectDeleted",
            true,
            &["redirect"][..],
            &["redirect"][..],
        ),
    ] {
        let entry = actions.get(wire).expect("registered");
        let meta = &entry.meta;
        assert_eq!((meta.audit_code, meta.event), (code, event), "{wire}");
        assert_eq!(meta.needs, manage, "{wire}");
        assert_eq!(
            [meta.user_only, meta.cli, meta.mcp, meta.destructive],
            [false, true, true, destructive],
            "{wire}"
        );
        let keys: Vec<&str> = entry.input_schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, properties, "{wire}");
        let mut listed: Vec<&str> = entry.input_schema["required"]
            .as_array()
            .map(|required| required.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        listed.sort_unstable();
        assert_eq!(listed, required, "{wire}");
    }
    let create = actions.get("redirect_create").expect("registered");
    assert_eq!(
        create.input_schema["properties"]["type"]["enum"],
        json!([301, 302])
    );

    let reads = app.resolve::<ReadRegistry>();
    let read = reads.get("redirect_list").expect("registered");
    assert_eq!(
        read.meta.needs,
        [Permission::Capability(Capability::RedirectsView)]
    );
    assert_eq!(
        (read.meta.cli, read.meta.mcp, read.meta.user_only),
        (true, true, false)
    );
    assert_eq!(read.input_schema["required"], json!(["site"]));
}

// The automatic redirects: what a move, a publish, a save and an unpublish record when a public
// path changes.

/// A dispatch as `user` that must succeed.
async fn dispatch_ok(app: &TestApp, user: &str, wire: &str, input: Value) -> Value {
    app.as_user(user)
        .dispatch_json(wire, input)
        .await
        .unwrap_or_else(|error| panic!("{user} dispatches {wire}: {error}"))
}

/// `MoveLeaf` as `paula`: a leaf of the UX fixture under a parent of the UX fixture.
async fn move_under(app: &TestApp, leaf: &str, parent: &str) -> Value {
    dispatch_ok(
        app,
        "paula",
        "leaf_move",
        json!({ "leaf": uid(app, leaf), "parent": uid(app, parent) }),
    )
    .await
}

/// The working draft's version of a leaf on a site, as `ada` reads it.
async fn current_version(app: &TestApp, leaf: &str, site: &str) -> Value {
    app.as_user("ada")
        .read_json("leaf_get", json!({ "leaf": uid(app, leaf), "site": site }))
        .await
        .unwrap_or_else(|error| panic!("ada reads {leaf} on {site}: {error}"))["version"]
        .clone()
}

/// `UpdateLeaf` as `paula` with a new slug, at the current version.
async fn save_slug(app: &TestApp, leaf: &str, site: &str, slug: &str) -> Value {
    let base = current_version(app, leaf, site).await;
    dispatch_ok(
        app,
        "paula",
        "leaf_update",
        json!({ "leaf": uid(app, leaf), "site": site, "base_version": base, "slug": slug }),
    )
    .await
}

/// `PublishLeaf` or `UnpublishLeaf` (`wire`) as `paula`, at the current version.
async fn publishing(app: &TestApp, wire: &str, leaf: &str, site: &str) -> Value {
    let base = current_version(app, leaf, site).await;
    dispatch_ok(
        app,
        "paula",
        wire,
        json!({ "leaf": uid(app, leaf), "site": site, "base_version": base }),
    )
    .await
}

/// The items of `ada`'s first page of `redirect_list` for a site.
async fn items(app: &TestApp, site: &str) -> Vec<Value> {
    list(app, "ada", json!({ "site": site }))
        .await
        .expect("ada lists the redirects")["items"]
        .as_array()
        .expect("items")
        .clone()
}

/// The items of a site's `redirect_list` that the fixture does not have, as (from, target leaf,
/// type, origin), sorted by `from`.
async fn new_items(app: &TestApp, site: &str) -> Vec<(String, Value, Value, Value)> {
    let fixture = [
        uid(app, "redirect.aboutUs"),
        uid(app, "redirect.oldContact"),
    ];
    let mut rows: Vec<(String, Value, Value, Value)> = items(app, site)
        .await
        .into_iter()
        .filter(|item| !fixture.contains(&item["id"]))
        .map(|item| {
            (
                item["from"].as_str().expect("a from").to_owned(),
                item["to"].clone(),
                item["type"].clone(),
                item["origin"].clone(),
            )
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

/// The target `{ "leaf": <id> }` of a leaf of the UX fixture.
fn to_leaf(app: &TestApp, leaf: &str) -> Value {
    json!({ "leaf": uid(app, leaf) })
}

/// The automatic redirect row of a new item, as `new_items` lists it.
fn automatic(app: &TestApp, from: &str, leaf: &str) -> (String, Value, Value, Value) {
    (
        from.to_owned(),
        to_leaf(app, leaf),
        json!(301),
        json!("automatic"),
    )
}

#[laravel::test]
async fn ac_redirect_02_a_move_writes_an_automatic_redirect_from_the_old_path() {
    let app = TestApp::fixture(Fixture::Ux).await;

    move_under(&app, "leaf.team", "leaf.home").await;

    let item = item_from(&app, "demo-en", "/about/team")
        .await
        .expect("an item from /about/team");
    assert_eq!(item["to"], to_leaf(&app, "leaf.team"), "{item:#}");
    assert_eq!(item["type"], 301);
    assert_eq!(item["origin"], "automatic");
    assert_redirect(&get(&app, "demo-en", "/about/team").await, 301, "/team");
    let created = events_named(&app, "RedirectCreated");
    assert_eq!(created.len(), 1, "{created:#?}");
    assert_eq!(created[0]["redirect"], item["id"]);
    assert_eq!(newest_audit(&app).await["code"], "moved");
}

#[laravel::test]
async fn ac_redirect_03_a_moved_subtree_gets_one_redirect_per_public_path_on_every_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = stored(&app).await;

    let output = move_under(&app, "leaf.about", "leaf.services").await;

    assert_eq!(output["redirects_created"], 3, "{output:#}");
    assert_eq!(stored(&app).await, before + 3);
    assert_eq!(
        new_items(&app, "demo-en").await,
        [
            automatic(&app, "/about", "leaf.about"),
            automatic(&app, "/about/team", "leaf.team"),
        ]
    );
    assert_eq!(
        new_items(&app, "demo-nl").await,
        [automatic(&app, "/over-ons", "leaf.about")]
    );
    assert_redirect(
        &get(&app, "demo-en", "/about-us").await,
        301,
        "/services/about",
    );
}

#[laravel::test]
async fn ac_redirect_04_moving_a_leaf_that_was_never_published_writes_no_redirect() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let en = items(&app, "demo-en").await;
    let nl = items(&app, "demo-nl").await;

    move_under(&app, "leaf.contact", "leaf.services").await;

    assert_eq!(items(&app, "demo-en").await, en);
    assert_eq!(items(&app, "demo-nl").await, nl);
}

#[laravel::test]
async fn ac_redirect_05_moving_back_drops_the_redirect_from_the_path_the_leaf_takes_again() {
    let app = TestApp::fixture(Fixture::Ux).await;
    move_under(&app, "leaf.team", "leaf.home").await;

    move_under(&app, "leaf.team", "leaf.about").await;

    assert!(item_from(&app, "demo-en", "/about/team").await.is_none());
    let team = item_from(&app, "demo-en", "/team")
        .await
        .expect("an item from /team");
    assert_eq!(team["to"], to_leaf(&app, "leaf.team"), "{team:#}");
    let back = get(&app, "demo-en", "/about/team").await;
    assert_eq!(back.status, 200, "{}", back.text());
    assert_redirect(&get(&app, "demo-en", "/team").await, 301, "/about/team");
}

#[laravel::test]
async fn ac_redirect_06_publishing_a_changed_slug_redirects_the_old_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "leaf.services", "demo-en", "what-we-do").await;

    let output = publishing(&app, "leaf_publish", "leaf.services", "demo-en").await;

    assert_eq!(output["redirects_created"], 1, "{output:#}");
    assert_redirect(&get(&app, "demo-en", "/services").await, 301, "/what-we-do");
    let page = get(&app, "demo-en", "/what-we-do").await;
    assert_eq!(page.status, 200, "{}", page.text());
    assert_eq!(items(&app, "demo-nl").await, Vec::<Value>::new());
}

#[laravel::test]
async fn ac_redirect_07_a_published_slug_redirects_the_leaf_and_its_public_descendants() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "leaf.about", "demo-en", "company").await;

    let output = publishing(&app, "leaf_publish", "leaf.about", "demo-en").await;

    assert_eq!(output["redirects_created"], 2, "{output:#}");
    assert_eq!(
        new_items(&app, "demo-en").await,
        [
            automatic(&app, "/about", "leaf.about"),
            automatic(&app, "/about/team", "leaf.team"),
        ]
    );
    assert_eq!(new_items(&app, "demo-nl").await, []);
    assert_redirect(
        &get(&app, "demo-en", "/about/team").await,
        301,
        "/company/team",
    );
}

#[laravel::test]
async fn ac_redirect_08_a_first_publish_drops_the_redirect_from_the_path_it_takes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    create_url(&app, "demo-en", "/contact", "/about").await;

    let first = get(&app, "demo-en", "/contact").await;
    publishing(&app, "leaf_publish", "leaf.contact", "demo-en").await;
    let second = get(&app, "demo-en", "/contact").await;

    assert_redirect(&first, 301, "/about");
    assert_eq!(second.status, 200, "{}", second.text());
    assert_eq!(second.json()["leaf"]["id"], uid(&app, "leaf.contact"));
    assert!(item_from(&app, "demo-en", "/contact").await.is_none());
}

#[laravel::test]
async fn ac_redirect_30_record_path_changes_removes_and_rewrites_in_one_transaction() {
    use oxleaf::delivery::redirects::{RedirectChange, record_path_changes};
    use oxleaf::id::{LeafId, RedirectId};

    let app = TestApp::fixture(Fixture::Ux).await;
    let leaf = |name: &str| LeafId::from_uuid(app.id(name)).expect("never nil");
    let redirect = |name: &str| RedirectId::from_uuid(app.id(name)).expect("never nil");
    let change = |leaf: LeafId, old: Option<&str>, new: &str| RedirectChange {
        site: "demo-en".to_owned(),
        leaf,
        old_path: old.map(str::to_owned),
        new_path: new.to_owned(),
    };
    let before = item_from(&app, "demo-en", "/about-us")
        .await
        .expect("the fixture's automatic redirect");

    let mut tx = app.storage().begin().await.expect("a transaction");
    let outcome = record_path_changes(
        &mut tx,
        &[
            change(leaf("leaf.services"), None, "/old-contact"),
            change(leaf("leaf.about"), Some("/about-us"), "/about"),
            change(leaf("leaf.team"), Some("/t"), "/t"),
        ],
    )
    .await
    .expect("recorded");
    tx.commit().await.expect("committed");

    assert_eq!(outcome.removed, [redirect("redirect.oldContact")]);
    assert_eq!(outcome.created, [redirect("redirect.aboutUs")]);
    let after = item_from(&app, "demo-en", "/about-us")
        .await
        .expect("still from /about-us");
    assert_eq!(after["id"], before["id"]);
    assert_eq!(after["to"], to_leaf(&app, "leaf.about"));
    assert_eq!(after["type"], 301);
    assert_eq!(after["origin"], "automatic");
    let rows = app
        .database()
        .query(
            "SELECT COUNT(*) AS n FROM oxleaf_redirects WHERE site = $1",
            &[json!("demo-en")],
        )
        .await;
    assert_eq!(rows[0]["n"], 1, "{rows:?}");
}

#[laravel::test]
async fn ac_redirect_37_a_slug_saved_without_a_live_version_redirects_the_public_descendants() {
    let app = TestApp::fixture(Fixture::Ux).await;
    publishing(&app, "leaf_unpublish", "leaf.about", "demo-en").await;
    let team = get(&app, "demo-en", "/about/team").await;
    assert_eq!(team.status, 200, "team still answers: {}", team.text());

    save_slug(&app, "leaf.about", "demo-en", "company").await;

    let item = item_from(&app, "demo-en", "/about/team")
        .await
        .expect("an item from /about/team");
    assert_eq!(item["to"], to_leaf(&app, "leaf.team"), "{item:#}");
    assert_eq!(item["type"], 301);
    assert_eq!(item["origin"], "automatic");
    assert!(item_from(&app, "demo-en", "/about").await.is_none());
    assert_redirect(
        &get(&app, "demo-en", "/about/team").await,
        301,
        "/company/team",
    );
    let moved = get(&app, "demo-en", "/company/team").await;
    assert_eq!(moved.status, 200, "{}", moved.text());
}

#[laravel::test]
async fn ac_redirect_38_an_unpublish_that_applies_a_pending_slug_redirects_the_descendants() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "leaf.about", "demo-en", "company").await;
    let before = items(&app, "demo-en").await.len();

    publishing(&app, "leaf_unpublish", "leaf.about", "demo-en").await;

    assert_eq!(items(&app, "demo-en").await.len(), before + 1);
    assert_eq!(
        new_items(&app, "demo-en").await,
        [automatic(&app, "/about/team", "leaf.team")]
    );
    assert!(item_from(&app, "demo-en", "/about").await.is_none());
    assert_redirect(
        &get(&app, "demo-en", "/about/team").await,
        301,
        "/company/team",
    );
    for path in ["/about", "/company"] {
        let response = get(&app, "demo-en", path).await;
        assert_eq!(response.status, 404, "{path}: {}", response.text());
    }
}

#[laravel::test]
async fn automatic_redirects_are_emitted_after_the_action_event_without_an_audit_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "leaf.about", "demo-en", "company").await;
    let seen = app.events().len();

    let output = publishing(&app, "leaf_publish", "leaf.about", "demo-en").await;

    let emitted: Vec<Value> = app.events()[seen..]
        .iter()
        .map(|event| event.to_json())
        .collect();
    let names: Vec<&str> = emitted
        .iter()
        .map(|event| event["event"].as_str().expect("a name"))
        .collect();
    assert_eq!(
        names,
        ["LeafPublished", "RedirectCreated", "RedirectCreated"]
    );
    assert_eq!(emitted[0]["redirects_created"], 2);
    let froms: Vec<&Value> = emitted[1..].iter().map(|event| &event["from"]).collect();
    assert_eq!(froms, [&json!("/about"), &json!("/about/team")]);
    for event in &emitted[1..] {
        assert_eq!(event["origin"], "automatic", "{event:#}");
        assert_eq!(event["site"], "demo-en", "{event:#}");
        assert_eq!(event["action"], "PublishLeaf", "{event:#}");
    }
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["details"]["redirects_created"], 2);
    assert_eq!(output["redirects_created"], 2);
    assert_eq!(app.write_log().len(), 2);
}

#[laravel::test]
async fn remove_for_leaves_deletes_every_redirect_to_the_leaves() {
    use oxleaf::delivery::redirects::remove_for_leaves;
    use oxleaf::id::LeafId;

    let app = TestApp::fixture(Fixture::Ux).await;
    let about = LeafId::from_uuid(app.id("leaf.about")).expect("never nil");
    let team = LeafId::from_uuid(app.id("leaf.team")).expect("never nil");
    move_under(&app, "leaf.about", "leaf.services").await;
    assert_eq!(stored(&app).await, 5);

    let mut tx = app.storage().begin().await.expect("a transaction");
    let none = remove_for_leaves(&mut tx, &[])
        .await
        .expect("nothing to do");
    let removed = remove_for_leaves(&mut tx, &[about, team])
        .await
        .expect("removed");
    tx.commit().await.expect("committed");

    assert_eq!((none, removed), (0, 4));
    assert_eq!(stored(&app).await, 1);
    assert!(item_from(&app, "demo-en", "/old-contact").await.is_some());
}

#[laravel::test]
async fn the_scheduled_publish_and_unpublish_of_a_pending_slug_record_their_redirects() {
    use crate::publish::schedule_now;
    use crate::sched::run_at;

    // A scheduled publish: the leaf and its public descendant.
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "leaf.about", "demo-en", "company").await;
    schedule_now(
        &app,
        "paula",
        "leaf.about",
        "demo-en",
        Some("2026-12-02T09:00:00Z"),
        None,
    )
    .await
    .expect("paula schedules the publish");
    run_at(&app, "2026-12-02T09:00:01Z").await;
    assert_eq!(
        new_items(&app, "demo-en").await,
        [
            automatic(&app, "/about", "leaf.about"),
            automatic(&app, "/about/team", "leaf.team"),
        ]
    );
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["details"]["redirects_created"], 2);
    let created = events_named(&app, "RedirectCreated");
    assert_eq!(created.len(), 2, "{created:#?}");
    assert_eq!(created[0]["action"], "PublishScheduled");

    // A scheduled unpublish: only the descendant.
    let app = TestApp::fixture(Fixture::Ux).await;
    save_slug(&app, "leaf.about", "demo-en", "company").await;
    schedule_now(
        &app,
        "paula",
        "leaf.about",
        "demo-en",
        None,
        Some("2026-12-02T09:00:00Z"),
    )
    .await
    .expect("paula schedules the unpublish");
    run_at(&app, "2026-12-02T09:00:01Z").await;
    assert_eq!(
        new_items(&app, "demo-en").await,
        [automatic(&app, "/about/team", "leaf.team")]
    );
    let entry = newest_audit(&app).await;
    assert_eq!(entry["code"], "unpublished", "{entry:#}");
    assert_eq!(entry["details"]["redirects_created"], 1);
    assert_redirect(
        &get(&app, "demo-en", "/about/team").await,
        301,
        "/company/team",
    );
}

#[laravel::test]
async fn ac_redirect_11_a_target_must_be_a_safe_url_or_a_routable_leaf_of_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let id = |name: &str| app.id(name).to_string();

    for to in [
        json!({ "url": "ftp://example.com" }),
        json!({ "url": "//evil.example" }),
        json!({ "url": "javascript:alert(1)" }),
        json!({ "leaf": id("leaf.settings") }),
        json!({ "leaf": id("leaf.oldPromo") }),
        json!({ "leaf": id("leaf.bAbout") }),
    ] {
        let error = app
            .as_user("ada")
            .dispatch_json(
                "redirect_create",
                json!({ "site": "demo-en", "from": "/x", "to": to.clone() }),
            )
            .await
            .expect_err("an invalid target");
        assert_eq!(error.kind, ErrorKind::ValidationFailed, "{to}: {error}");
        let problems = error.to_json()["error"]["problems"].clone();
        assert_eq!(
            problems.as_array().map(Vec::len),
            Some(1),
            "{to}: {problems:#}"
        );
        assert_eq!(problems[0]["path"], "to", "{to}: {problems:#}");
        assert_eq!(
            problems[0]["key"], "redirect.targetInvalid",
            "{to}: {problems:#}"
        );
    }
}

#[laravel::test]
async fn ac_redirect_15_the_list_shows_each_target_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let list = app
        .as_user("eddie")
        .read_json("redirect_list", json!({ "site": "demo-en" }))
        .await
        .expect("eddie may view the redirects");

    assert_eq!(list["total"], 2, "{list:#}");
    let items = list["items"].as_array().expect("items");
    assert_eq!(items[0]["from"], "/old-contact");
    assert_eq!(items[0]["to"], json!({ "url": "/contact" }));
    assert_eq!(items[0]["type"], 301);
    assert_eq!(items[0]["origin"], "manual");
    assert_eq!(items[0]["leaf"], Value::Null);
    let about = app.id("leaf.about").to_string();
    assert_eq!(items[1]["from"], "/about-us");
    assert_eq!(items[1]["to"], json!({ "leaf": about }));
    assert_eq!(items[1]["origin"], "automatic");
    assert_eq!(
        items[1]["leaf"],
        json!({ "id": about, "title": "About us", "path": "/about", "in_trash": false })
    );
}

#[laravel::test]
async fn ac_redirect_25_a_redirect_to_a_trashed_leaf_answers_404_until_the_restore() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let team = app.id("leaf.team").to_string();
    app.as_user("paula")
        .dispatch_json(
            "leaf_move",
            json!({ "leaf": team, "parent": app.id("leaf.home").to_string() }),
        )
        .await
        .expect("paula moves team");
    crate::bin::delete_as(&app, "paula", "leaf.team")
        .await
        .expect("deleted");

    let in_trash = app
        .request("GET", "/about/team")
        .site("demo-en")
        .send()
        .await;
    let list = app
        .as_user("ada")
        .read_json("redirect_list", json!({ "site": "demo-en" }))
        .await
        .expect("the redirects");
    crate::bin::restore_as(&app, "paula", "leaf.team")
        .await
        .expect("restored");
    let restored = app
        .request("GET", "/about/team")
        .site("demo-en")
        .send()
        .await;

    assert_eq!(in_trash.status, 404, "{}", in_trash.text());
    assert_eq!(restored.status, 301, "{}", restored.text());
    assert_eq!(restored.header("location"), Some("/team"));
    let item = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["from"] == "/about/team")
        .unwrap_or_else(|| panic!("no redirect from /about/team: {list:#}"))
        .clone();
    assert_eq!(
        item["leaf"],
        json!({ "id": team, "title": null, "path": null, "in_trash": true })
    );
}

#[laravel::test]
async fn ac_redirect_26_a_purge_removes_the_redirects_to_the_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("ada")
        .dispatch_json(
            "redirect_create",
            json!({
                "site": "demo-en",
                "from": "/g5",
                "to": { "leaf": app.id("leaf.generated05").to_string() },
            }),
        )
        .await
        .expect("ada creates the redirect");
    crate::bin::delete_as(&app, "paula", "leaf.generated05")
        .await
        .expect("deleted");
    app.clock()
        .set("2027-01-02T12:00:00Z".parse().expect("a time"));

    app.run_scheduler().await;

    let list = app
        .as_user("ada")
        .read_json("redirect_list", json!({ "site": "demo-en" }))
        .await
        .expect("the redirects");
    assert!(
        list["items"]
            .as_array()
            .expect("items")
            .iter()
            .all(|item| item["from"] != "/g5"),
        "{list:#}"
    );
}

#[laravel::test]
async fn legacy_sitemap_names_reach_site_redirects_and_application_routes() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .route("GET", "/sitemap-current.xml", 200, "Custom sitemap")
        .build()
        .await;
    for path in ["/sitemap-index.xml", "/sitemap-0.xml"] {
        create_url(&app, "demo-en", path, "/sitemap.xml").await;
        let response = get(&app, "demo-en", &format!("{path}?a=1")).await;
        assert_redirect(&response, 301, "/sitemap.xml?a=1");
        assert_eq!(response.header("cache-control"), Some("private, no-cache"));
        assert_eq!(response.header("set-cookie"), None);
    }
    let custom = get(&app, "demo-en", "/sitemap-current.xml").await;
    assert_eq!(custom.text(), "Custom sitemap");
}

#[laravel::test]
async fn ac_redirect_39_an_owned_child_leaf_gets_no_redirect_for_a_new_slug() {
    let app = owned::build().await;
    let root = app.as_user("root");
    let red = owned::id("owned.red").to_string();
    let version = async || {
        root.read_json("leaf_get", json!({ "leaf": red, "site": "shop-en" }))
            .await
            .expect("root reads red")["version"]
            .clone()
    };

    let base = version().await;
    root.dispatch_json(
        "leaf_update",
        json!({ "leaf": red, "site": "shop-en", "base_version": base, "slug": "crimson" }),
    )
    .await
    .expect("root saves the slug");
    let base = version().await;
    let output = root
        .dispatch_json(
            "leaf_publish",
            json!({ "leaf": red, "site": "shop-en", "base_version": base }),
        )
        .await
        .expect("root publishes red");

    assert_eq!(output["redirects_created"], 0, "{output:#}");
    let listed = root
        .read_json("redirect_list", json!({ "site": "shop-en" }))
        .await
        .expect("root lists the redirects");
    assert_eq!(listed["items"], json!([]), "{listed:#}");
    assert_eq!(get(&app, "shop-en", "/chair/red").await.status, 404);
}
