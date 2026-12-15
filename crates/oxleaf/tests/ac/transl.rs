//! TRANSL: `TranslateLeaf`, which copies content from one site's document of a leaf into another
//! site's working draft, aligning blocks and list items by `_uid`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: the registry entry, command and tool of the action, a no-op that writes nothing, the
//! fill-empty insertion at the start and the shared fields a copy leaves alone; they carry no AC
//! ID. Every test runs on both databases.

use oxleaf::action::{ActionRegistry, ErrorData, Permission};
use oxleaf::auth::LeafAction;
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{Fixture, TestApp};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::mcp::{agent_version, call_tool, result, structured};
use crate::publish::{
    audit_count, conflict_reason, events_named, get, get_live, id, newest_entry, update, version,
};
use crate::revision::{about_before_schema_change, revision_count, revision_list, stored_about};
use crate::schemas::tree;

/// `TranslateLeaf` as a user: a leaf of the UX fixture, the target site, the source, the mode (left
/// out for `None`) and `base_version`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn translate(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    source: &str,
    mode: Option<&str>,
    base: u64,
) -> Result<Value, Error> {
    let mut input = json!({
        "leaf": id(name), "site": site, "source": source, "base_version": base,
    });
    if let Some(mode) = mode {
        input["mode"] = Value::from(mode);
    }
    app.as_user(user)
        .dispatch_json("leaf_translate", input)
        .await
}

/// `TranslateLeaf` as a user at the current version of the target.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn translate_now(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    source: &str,
    mode: Option<&str>,
) -> Result<Value, Error> {
    let base = version(app, name, site).await.get();
    translate(app, user, name, site, source, mode, base).await
}

/// `user` saves `fields` on a leaf of the UX fixture at the current version; it must succeed.
async fn save(app: &TestApp, user: &str, name: &str, site: &str, fields: Value) {
    let base = version(app, name, site).await;
    app.as_user(user)
        .dispatch(update(name, site, base, fields))
        .await
        .unwrap_or_else(|error| panic!("{user} saves {name} on {site}: {error}"));
}

/// The top-level blocks of a `leaf_get` result.
fn blocks(detail: &Value) -> Vec<Value> {
    detail["fields"]["blocks"]
        .as_array()
        .unwrap_or_else(|| panic!("no blocks: {detail:#}"))
        .clone()
}

/// The `_uid`s of a list of blocks or items.
fn uids(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|item| item["_uid"].as_str().expect("a _uid").to_owned())
        .collect()
}

/// The ids of names of the UX fixture.
fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| id(name)).collect()
}

/// The block with a `_uid` among the top-level blocks of a `leaf_get` result.
fn block(detail: &Value, uid: &str) -> Value {
    let uid = id(uid);
    blocks(detail)
        .into_iter()
        .find(|block| block["_uid"] == uid.as_str())
        .unwrap_or_else(|| panic!("no block {uid}: {detail:#}"))
}

/// The `content` of the second Column of `uid.aboutColumns` in a `leaf_get` result.
fn second_column(detail: &Value) -> Vec<Value> {
    block(detail, "uid.aboutColumns")["columns"][1]["content"]
        .as_array()
        .expect("the second column's content")
        .clone()
}

/// The five top-level blocks of `leaf.about`, in the fixture's order.
const ABOUT_BLOCKS: [&str; 5] = [
    "uid.aboutHero",
    "uid.aboutText",
    "uid.aboutColumns",
    "uid.aboutQuote",
    "uid.aboutCta",
];

/// A rich text value of one paragraph.
fn rich(text: &str) -> Value {
    json!({
        "type": "doc",
        "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": text } ] } ]
    })
}

#[laravel::test]
async fn ac_transl_01_a_fill_empty_copy_that_changes_nothing_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let sent = version(&app, "leaf.about", "demo-nl").await.get();
    let audits = audit_count(&app).await;

    let output = translate(&app, "tess", "leaf.about", "demo-nl", "demo-en", None, sent)
        .await
        .expect("tess copies from demo-en");

    assert_eq!(output["mode"], "fill_empty", "{output:#}");
    assert_eq!(output["changed"], false, "{output:#}");
    for counter in ["fields_copied", "blocks_added", "blocks_removed"] {
        assert_eq!(output[counter], 0, "{counter}: {output:#}");
    }
    assert_eq!(output["version"], sent, "{output:#}");
    assert_eq!(revision_count(&app, "leaf.about", "demo-nl").await, 3);
    let nl = get(&app, "leaf.about", "demo-nl").await;
    assert_eq!(nl["status"], "changed", "{nl:#}");
    assert_eq!(nl["version"], sent, "{nl:#}");
    // A no-op of the dispatcher: no audit entry, event or write.
    assert_eq!(audit_count(&app).await, audits);
    assert!(events_named(&app, "LeafTranslated").is_empty());
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

/// AC-TRANSL-02's Given and When: `tess` removes the Quote block on `demo-nl` and copies with
/// `fill_empty`. Returns the output of the copy.
async fn quote_filled_back(app: &TestApp) -> Value {
    let stored = blocks(&get(app, "leaf.about", "demo-nl").await);
    let quote = id("uid.aboutQuote");
    let without: Vec<Value> = stored
        .into_iter()
        .filter(|block| block["_uid"] != quote.as_str())
        .collect();
    save(
        app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": without }),
    )
    .await;
    translate_now(
        app,
        "tess",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("tess copies from demo-en")
}

#[laravel::test]
async fn ac_transl_02_fill_empty_adds_a_missing_block_where_the_source_has_it() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = quote_filled_back(&app).await;

    assert_eq!(output["changed"], true, "{output:#}");
    assert_eq!(output["blocks_added"], 1, "{output:#}");
    assert_eq!(output["fields_copied"], 0, "{output:#}");
    let nl = get(&app, "leaf.about", "demo-nl").await;
    assert_eq!(uids(&blocks(&nl)), ids(&ABOUT_BLOCKS));
    assert_eq!(
        block(&nl, "uid.aboutQuote")["quote"],
        "Fast to run, fast to ship."
    );
}

#[laravel::test]
async fn ac_transl_03_a_copy_is_one_write_with_one_revision_and_publishes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let stored = blocks(&get(&app, "leaf.about", "demo-nl").await);
    let quote = id("uid.aboutQuote");
    let without: Vec<Value> = stored
        .into_iter()
        .filter(|block| block["_uid"] != quote.as_str())
        .collect();
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": without }),
    )
    .await;
    let live_before = get_live(&app, "leaf.about", "demo-nl").await["fields"].clone();
    translate_now(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("tess copies from demo-en");

    let items = revision_list(&app, "ada", "leaf.about", "demo-nl").await;
    assert_eq!(items.len(), 5, "{items:#?}");
    let newest = &items[0];
    assert_eq!(newest["number"], 5, "{newest:#}");
    assert_eq!(newest["event"], "copied", "{newest:#}");
    assert_eq!(newest["actor"]["user"], id("user.tess"), "{newest:#}");
    let live_after = get_live(&app, "leaf.about", "demo-nl").await["fields"].clone();
    assert_eq!(live_after, live_before, "nothing is published");
}

#[laravel::test]
async fn ac_transl_04_fill_empty_copies_an_empty_value_inside_a_matched_block() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut stored = blocks(&get(&app, "leaf.about", "demo-nl").await);
    stored[0]["subheading"] = json!("");
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": stored }),
    )
    .await;

    let output = translate_now(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("tess copies from demo-en");

    assert_eq!(output["fields_copied"], 1, "{output:#}");
    assert_eq!(output["blocks_added"], 0, "{output:#}");
    let hero = block(&get(&app, "leaf.about", "demo-nl").await, "uid.aboutHero");
    assert_eq!(hero["subheading"], "A fast CMS for agencies", "{hero:#}");
    assert_eq!(hero["heading"], "Over Oxleaf", "{hero:#}");
}

#[laravel::test]
async fn a_translation_changes_only_the_fields_merged_after_a_schema_change() {
    let app = TestApp::fixture(Fixture::Ux).await;
    about_before_schema_change(&app, |hero| hero["subheading"] = json!("")).await;
    let before = stored_about(&app).await;

    let output = translate_now(&app, "tess", "leaf.about", "demo-nl", "demo-en", None)
        .await
        .expect("fill the empty subheading");

    assert_eq!(output["fields_copied"], 1);
    assert_eq!(output["blocks_removed"], 0);
    let fields = stored_about(&app).await.fields;
    assert_eq!(fields["blocks"][0]["subheading"], "A fast CMS for agencies");
    assert_eq!(fields["blocks"][0]["retired"], "hero");
    assert_eq!(fields["blocks"][2]["columns"][0]["retired"], "column");
    assert_eq!(fields["blocks"].as_array().expect("blocks").len(), 5);
    assert_eq!(fields["retired"], "page");
    assert_eq!(
        fields["seo"], before.fields["seo"],
        "a field outside the merge stays stored as is"
    );
}

#[laravel::test]
async fn a_translation_leaves_hidden_blocks_alone_when_no_readable_field_changes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let old = about_before_schema_change(&app, |_| {}).await;
    let before = stored_about(&app).await;
    let base = version(&app, "leaf.about", "demo-nl").await;

    let output = translate_now(&app, "tess", "leaf.about", "demo-nl", "demo-en", None)
        .await
        .expect("there is nothing to fill");

    assert_eq!(output["changed"], false);
    assert_eq!(output["version"], base.get());
    assert_eq!(stored_about(&app).await, before);
    assert_eq!(
        revision_count(&app, "leaf.about", "demo-nl").await,
        usize::try_from(old).expect("a small revision number")
    );
}

#[laravel::test]
async fn a_translation_still_rejects_an_invalid_value_in_a_changed_container() {
    let app = TestApp::fixture(Fixture::Ux).await;
    about_before_schema_change(&app, |hero| {
        hero["heading"] = json!("x".repeat(81));
        hero["subheading"] = json!("");
    })
    .await;
    let before = stored_about(&app).await;

    let error = translate_now(&app, "tess", "leaf.about", "demo-nl", "demo-en", None)
        .await
        .expect_err("the current limit is 80");

    assert_eq!(error.kind, ErrorKind::ValidationFailed);
    assert_eq!(
        error.to_json()["error"]["problems"],
        json!([{
            "path": format!("blocks.{}.heading", id("uid.aboutHero")),
            "key": "validation.maxLength", "args": {"max": 80}, "tier": "save"
        }])
    );
    assert_eq!(stored_about(&app).await, before);
}

#[laravel::test]
async fn ac_transl_05_replace_makes_the_fields_equal_and_leaves_slug_path_and_source_alone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let en_before = get(&app, "leaf.about", "demo-en").await;

    translate_now(
        &app,
        "ada",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada replaces from demo-en");

    let nl = get(&app, "leaf.about", "demo-nl").await;
    assert_eq!(nl["fields"], en_before["fields"]);
    assert_eq!(block(&nl, "uid.aboutHero")["heading"], "About Oxleaf");
    assert_eq!(nl["slug"], "over-ons", "{nl:#}");
    assert_eq!(nl["path"], "/over-ons", "{nl:#}");
    assert_eq!(nl["status"], "changed", "{nl:#}");
    let en_after = get(&app, "leaf.about", "demo-en").await;
    for key in ["version", "fields", "status"] {
        assert_eq!(en_after[key], en_before[key], "{key}");
    }
}

#[laravel::test]
async fn ac_transl_06_replace_drops_a_block_the_source_does_not_have() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut stored = blocks(&get(&app, "leaf.about", "demo-nl").await);
    stored.push(json!({ "_type": "quote", "quote": "Een extra citaat." }));
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": stored }),
    )
    .await;
    assert_eq!(blocks(&get(&app, "leaf.about", "demo-nl").await).len(), 6);

    let output = translate_now(
        &app,
        "ada",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada replaces from demo-en");

    assert_eq!(output["blocks_removed"], 1, "{output:#}");
    assert_eq!(output["blocks_added"], 0, "{output:#}");
    let en = get(&app, "leaf.about", "demo-en").await;
    let nl = get(&app, "leaf.about", "demo-nl").await;
    assert_eq!(uids(&blocks(&nl)), uids(&blocks(&en)));
    assert_eq!(uids(&blocks(&nl)), ids(&ABOUT_BLOCKS));
}

#[laravel::test]
async fn ac_transl_07_fill_empty_leaves_a_per_language_block_structure_alone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let stored = get(&app, "leaf.about", "demo-nl").await;
    let order = [
        "uid.aboutCta",
        "uid.aboutHero",
        "uid.aboutText",
        "uid.aboutColumns",
        "uid.aboutQuote",
    ];
    let mut reordered: Vec<Value> = order.iter().map(|uid| block(&stored, uid)).collect();
    reordered.push(json!({ "_type": "text", "body": rich("Alleen in het Nederlands.") }));
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": reordered }),
    )
    .await;
    let before = uids(&blocks(&get(&app, "leaf.about", "demo-nl").await));
    assert_eq!(before.len(), 6);

    let output = translate_now(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("tess copies from demo-en");

    assert_eq!(output["changed"], false, "{output:#}");
    let after = uids(&blocks(&get(&app, "leaf.about", "demo-nl").await));
    assert_eq!(after, before);
    assert_eq!(after[..5], ids(&order)[..]);
}

#[laravel::test]
async fn ac_transl_08_fill_empty_adds_a_nested_block_with_its_uid() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut stored = blocks(&get(&app, "leaf.about", "demo-nl").await);
    let columns = stored
        .iter_mut()
        .find(|block| block["_uid"] == id("uid.aboutColumns").as_str())
        .expect("the Columns block");
    let content = columns["columns"][1]["content"]
        .as_array_mut()
        .expect("the second column's content");
    content.retain(|block| block["_type"] != "image");
    assert_eq!(content.len(), 1);
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": stored }),
    )
    .await;

    let output = translate_now(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("tess copies from demo-en");

    assert_eq!(output["blocks_added"], 1, "{output:#}");
    let column = second_column(&get(&app, "leaf.about", "demo-nl").await);
    let en_image = second_column(&get(&app, "leaf.about", "demo-en").await)[1].clone();
    assert_eq!(column.len(), 2, "{column:#?}");
    assert_eq!(column[0]["_type"], "text");
    assert_eq!(column[1]["_type"], "image");
    assert_eq!(column[1]["image"], id("asset.teamAda"));
    assert_eq!(column[1]["_uid"], en_image["_uid"]);
}

#[laravel::test]
async fn ac_transl_09_replace_copies_the_source_working_draft_and_keeps_slug_and_shared_values() {
    let app = TestApp::fixture(Fixture::Ux).await;

    translate_now(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada replaces from demo-en");

    let nl = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(nl["fields"]["summary"], "Updated by the content agent.");
    assert_eq!(nl["fields"]["title"], "Hello Oxleaf");
    assert_eq!(nl["slug"], "hallo-oxleaf", "{nl:#}");
    assert_eq!(nl["fields"]["published_at"], "2026-11-21T08:30:00Z");
}

#[laravel::test]
async fn ac_transl_10_an_absent_or_disabled_target_is_not_enabled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables services on demo-nl");
    let services_before = get(&app, "leaf.services", "demo-nl").await["fields"].clone();

    let absent = translate(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        "demo-en",
        Some("replace"),
        1,
    )
    .await
    .expect_err("team is absent on demo-nl");
    let disabled = translate(
        &app,
        "ada",
        "leaf.services",
        "demo-nl",
        "demo-en",
        Some("replace"),
        1,
    )
    .await
    .expect_err("services is disabled on demo-nl");

    assert_eq!(conflict_reason(&absent), "not_enabled");
    assert_eq!(conflict_reason(&disabled), "not_enabled");
    assert_eq!(
        get(&app, "leaf.services", "demo-nl").await["fields"],
        services_before
    );
}

#[laravel::test]
async fn ac_transl_11_a_source_without_a_document_is_no_source_document() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = translate_now(&app, "ada", "leaf.team", "demo-en", "demo-nl", None)
        .await
        .expect_err("team has no document on demo-nl");

    assert_eq!(conflict_reason(&error), "no_source_document");
}

#[laravel::test]
async fn ac_transl_12_the_same_site_an_unknown_site_and_another_group_are_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let mut errors = Vec::new();
    for source in ["demo-nl", "no-such-site", "brand-b-en"] {
        errors.push(
            translate_now(&app, "ada", "leaf.about", "demo-nl", source, None)
                .await
                .expect_err(source),
        );
    }

    assert_eq!(errors[0].kind, ErrorKind::InvalidInput, "{}", errors[0]);
    assert_eq!(errors[1].kind, ErrorKind::InvalidInput, "{}", errors[1]);
    assert_eq!(errors[2].kind, ErrorKind::NotAllowedHere, "{}", errors[2]);
    match &errors[2].data {
        ErrorData::NotAllowedHere { reason, .. } => assert_eq!(reason, "other_site_group"),
        other => panic!("not a not_allowed_here payload: {other:?}"),
    }
}

#[laravel::test]
async fn ac_transl_13_a_stale_version_is_refused_with_the_current_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let current = version(&app, "leaf.about", "demo-nl").await;
    let fields = get(&app, "leaf.about", "demo-nl").await["fields"].clone();

    let error = translate(
        &app,
        "ada",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("replace"),
        current.get() - 1,
    )
    .await
    .expect_err("a stale version");

    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    match &error.data {
        ErrorData::StaleVersion {
            current_version, ..
        } => assert_eq!(*current_version, current),
        other => panic!("not a stale_version payload: {other:?}"),
    }
    assert_eq!(get(&app, "leaf.about", "demo-nl").await["fields"], fields);
}

#[laravel::test]
async fn ac_transl_14_a_viewer_of_the_target_site_is_denied() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let fields = get(&app, "leaf.about", "demo-en").await["fields"].clone();

    let error = translate_now(
        &app,
        "tess",
        "leaf.about",
        "demo-en",
        "demo-nl",
        Some("replace"),
    )
    .await
    .expect_err("tess only views demo-en");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(get(&app, "leaf.about", "demo-en").await["fields"], fields);
}

#[laravel::test]
async fn ac_transl_15_translate_on_the_target_without_view_on_the_source_is_denied() {
    let app = tree::build().await;
    let home = app
        .as_user("root")
        .dispatch_json(
            "leaf_create",
            json!({ "site": "main-en", "content_type": "page", "fields": { "title": "Home" } }),
        )
        .await
        .expect("root creates the home leaf");
    let home = home["leaf"].as_str().expect("a leaf id").to_owned();
    let enabled = app
        .as_user("root")
        .dispatch_json(
            "leaf_enable",
            json!({ "leaf": home, "site": "main-de", "start_from": "copy" }),
        )
        .await
        .expect("root enables the home leaf on main-de as a copy");

    let error = app
        .as_user("tom")
        .dispatch_json(
            "leaf_translate",
            json!({
                "leaf": home, "site": "main-de", "source": "main-en",
                "base_version": enabled["version"],
            }),
        )
        .await
        .expect_err("tom holds no view on main-en");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
}

#[laravel::test]
async fn ac_transl_16_a_copy_is_audited_and_emitted_with_its_counts() {
    let app = TestApp::fixture(Fixture::Ux).await;
    quote_filled_back(&app).await;

    let newest = newest_entry(&app).await;
    assert_eq!(newest["code"], "translated", "{newest:#}");
    assert_eq!(newest["action"], "TranslateLeaf", "{newest:#}");
    assert_eq!(newest["actor"]["user"], id("user.tess"), "{newest:#}");
    assert_eq!(newest["source"], "admin", "{newest:#}");
    assert_eq!(newest["target"]["kind"], "leaf", "{newest:#}");
    assert_eq!(newest["target"]["id"], id("leaf.about"), "{newest:#}");
    assert_eq!(newest["site"], "demo-nl", "{newest:#}");
    let expected = json!({
        "source": "demo-en", "mode": "fill_empty", "changed": true,
        "fields_copied": 0, "blocks_added": 1, "blocks_removed": 0,
    });
    assert_eq!(newest["details"], expected);
    let events = events_named(&app, "LeafTranslated");
    assert_eq!(events.len(), 1, "{events:#?}");
    let event = &events[0];
    assert_eq!(event["leaf"], id("leaf.about"), "{event:#}");
    assert_eq!(event["site"], "demo-nl", "{event:#}");
    for key in [
        "source",
        "mode",
        "changed",
        "fields_copied",
        "blocks_added",
        "blocks_removed",
    ] {
        assert_eq!(event[key], expected[key], "{key}: {event:#}");
    }
}

#[laravel::test]
async fn ac_transl_17_the_agent_copies_through_the_tool_leaf_translate() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.about", "demo-nl").await;

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_translate",
        json!({
            "leaf": id("leaf.about"), "site": "demo-nl", "source": "demo-en",
            "mode": "replace", "base_version": v,
        }),
    )
    .await;

    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    assert_eq!(structured(&response)["changed"], true);
    let en = get(&app, "leaf.about", "demo-en").await;
    let nl = get(&app, "leaf.about", "demo-nl").await;
    assert_eq!(nl["fields"], en["fields"]);
    let newest = newest_entry(&app).await;
    assert_eq!(newest["actor"]["kind"], "token", "{newest:#}");
    assert_eq!(
        newest["actor"]["token"],
        id("token.contentAgent"),
        "{newest:#}"
    );
    assert_eq!(newest["source"], "mcp", "{newest:#}");
    assert_eq!(newest["code"], "translated", "{newest:#}");
}

/// The `label`s of the `items` of a `leaf_get` result of a menu.
fn labels(detail: &Value) -> Vec<String> {
    detail["fields"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["label"].as_str().expect("a label").to_owned())
        .collect()
}

#[laravel::test]
async fn ac_transl_18_fill_empty_adds_a_missing_list_item_in_the_source_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    translate_now(
        &app,
        "ada",
        "leaf.mainMenu",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada replaces the menu from demo-en");
    let stored = get(&app, "leaf.mainMenu", "demo-nl").await;
    let without: Vec<Value> = stored["fields"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["label"] != "News")
        .cloned()
        .collect();
    assert_eq!(without.len(), 3);
    save(
        &app,
        "ada",
        "leaf.mainMenu",
        "demo-nl",
        json!({ "items": without }),
    )
    .await;

    let output = translate_now(
        &app,
        "ada",
        "leaf.mainMenu",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("ada copies the menu from demo-en");

    assert_eq!(output["blocks_added"], 1, "{output:#}");
    assert_eq!(
        labels(&get(&app, "leaf.mainMenu", "demo-nl").await),
        ["Home", "About us", "News", "Contact"]
    );
}

#[laravel::test]
async fn ac_transl_19_fill_empty_never_adds_a_uid_the_document_already_holds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut stored = blocks(&get(&app, "leaf.about", "demo-nl").await);
    let image_uid = id("uid.aboutColumn2Image");
    let columns = stored
        .iter_mut()
        .find(|block| block["_uid"] == id("uid.aboutColumns").as_str())
        .expect("the Columns block");
    let content = columns["columns"][1]["content"]
        .as_array_mut()
        .expect("the second column's content");
    let at = content
        .iter()
        .position(|block| block["_uid"] == image_uid.as_str())
        .expect("the Image block");
    let image = content.remove(at);
    stored.push(image);
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": stored }),
    )
    .await;

    let output = translate_now(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("tess copies from demo-en");

    assert_eq!(output["blocks_added"], 0, "{output:#}");
    let nl = get(&app, "leaf.about", "demo-nl").await;
    let column = second_column(&nl);
    assert_eq!(column.len(), 1, "{column:#?}");
    assert_eq!(column[0]["_type"], "text");
    let document = nl["fields"].to_string();
    assert_eq!(document.matches(image_uid.as_str()).count(), 1, "{nl:#}");
}

#[laravel::test]
async fn ac_transl_20_fill_empty_fills_an_empty_start() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("ada")
        .dispatch_json(
            "leaf_enable",
            json!({ "leaf": id("leaf.team"), "site": "demo-nl", "start_from": "empty" }),
        )
        .await
        .expect("ada enables team empty on demo-nl");

    let output = translate_now(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        "demo-en",
        Some("fill_empty"),
    )
    .await
    .expect("ada copies team from demo-en");

    assert_eq!(output["changed"], true, "{output:#}");
    assert!(
        output["fields_copied"].as_u64().expect("a count") >= 1,
        "{output:#}"
    );
    assert_eq!(
        get(&app, "leaf.team", "demo-nl").await["fields"]["title"],
        "Team"
    );
}

#[laravel::test]
async fn ac_transl_21_a_copy_does_not_reach_the_children() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let child_before = get(&app, "leaf.helloOxleaf", "demo-nl").await;

    translate_now(
        &app,
        "ada",
        "leaf.news",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada replaces news from demo-en");

    let child_after = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(child_after["fields"], child_before["fields"]);
    assert_eq!(child_after["version"], child_before["version"]);
}

#[laravel::test]
async fn ac_transl_22_a_block_of_another_type_with_the_same_uid_does_not_match() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut stored = blocks(&get(&app, "leaf.about", "demo-nl").await);
    let quote = id("uid.aboutQuote");
    let at = stored
        .iter()
        .position(|block| block["_uid"] == quote.as_str())
        .expect("the Quote block");
    stored[at] = json!({ "_uid": quote, "_type": "text", "body": rich("Geen citaat.") });
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": stored }),
    )
    .await;

    let output = translate_now(
        &app,
        "ada",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada replaces from demo-en");

    assert_eq!(output["blocks_added"], 1, "{output:#}");
    assert_eq!(output["blocks_removed"], 1, "{output:#}");
    let nl = get(&app, "leaf.about", "demo-nl").await;
    assert_eq!(block(&nl, "uid.aboutQuote")["_type"], "quote");
}

#[laravel::test]
async fn ac_transl_23_a_disabled_source_still_has_a_document_to_copy() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.about"), "site": "demo-en" }),
        )
        .await
        .expect("paula disables about on demo-en");

    translate_now(
        &app,
        "ada",
        "leaf.about",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada copies from the disabled demo-en");

    let hero = block(&get(&app, "leaf.about", "demo-nl").await, "uid.aboutHero");
    assert_eq!(hero["heading"], "About Oxleaf", "{hero:#}");
}

#[laravel::test]
async fn fill_empty_inserts_a_missing_first_block_at_the_start() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let stored = blocks(&get(&app, "leaf.about", "demo-nl").await);
    let hero = id("uid.aboutHero");
    let without: Vec<Value> = stored
        .into_iter()
        .filter(|block| block["_uid"] != hero.as_str())
        .collect();
    save(
        &app,
        "tess",
        "leaf.about",
        "demo-nl",
        json!({ "blocks": without }),
    )
    .await;

    let output = translate_now(&app, "tess", "leaf.about", "demo-nl", "demo-en", None)
        .await
        .expect("tess copies from demo-en");

    assert_eq!(output["blocks_added"], 1, "{output:#}");
    let nl = get(&app, "leaf.about", "demo-nl").await;
    assert_eq!(uids(&blocks(&nl)), ids(&ABOUT_BLOCKS));
    assert_eq!(block(&nl, "uid.aboutHero")["heading"], "About Oxleaf");
}

#[laravel::test]
async fn a_replace_leaves_the_shared_values_and_the_other_sites_alone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // The shared values, the source and the other sites stay as they are; one revision `copied`.
    let nl_before = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    let en_before = get(&app, "leaf.helloOxleaf", "demo-en").await;

    let output = translate_now(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-nl",
        "demo-en",
        Some("replace"),
    )
    .await
    .expect("ada replaces from demo-en");

    let nl = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    for shared in ["published_at", "category", "featured", "hero_image"] {
        assert_eq!(
            nl["fields"][shared], nl_before["fields"][shared],
            "{shared}"
        );
    }
    assert_eq!(
        output["version"],
        nl_before["version"].as_u64().expect("a version") + 1
    );
    let en = get(&app, "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(en["version"], en_before["version"]);
    assert_eq!(en["fields"], en_before["fields"]);
    let revisions = revision_list(&app, "ada", "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(revisions[0]["event"], "copied");
    assert_eq!(revisions[0]["detail"], json!({ "from_site": "demo-en" }));
}

#[laravel::test]
async fn the_action_is_in_the_registry_with_its_meta_input_command_and_tool() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    let entry = actions.get("leaf_translate").expect("registered");
    let meta = &entry.meta;
    assert_eq!(
        (meta.name, meta.audit_code, meta.event),
        ("TranslateLeaf", "translated", "LeafTranslated")
    );
    assert_eq!(
        meta.needs,
        [
            Permission::Leaf(LeafAction::Edit),
            Permission::Leaf(LeafAction::Translate),
        ]
    );
    assert!(!meta.user_only);
    assert_eq!([meta.cli, meta.mcp, meta.destructive], [true, true, false]);
    let schema = &entry.input_schema;
    let mut keys: Vec<&str> = schema["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["base_version", "leaf", "mode", "site", "source"]);
    let mut required: Vec<&str> = schema["required"]
        .as_array()
        .expect("a required list")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    required.sort_unstable();
    assert_eq!(required, ["base_version", "leaf", "site", "source"]);
    assert_eq!(
        schema["$defs"]["TranslateMode"]["enum"],
        json!(["fill_empty", "replace"]),
        "{schema:#}"
    );

    let commands = app.command_names();
    assert!(
        commands
            .iter()
            .any(|command| command == "oxleaf:leaf:translate"),
        "{commands:?}"
    );
    let listed = crate::mcp::names(
        &app.mcp()
            .token(FIXTURE_AGENT_TOKEN)
            .call("tools/list", json!({}))
            .await,
    );
    assert!(listed.contains(&"leaf_translate".to_owned()), "{listed:?}");
    // An unknown mode and a missing version are refused before anything is read.
    let error = app
        .as_user("ada")
        .dispatch_json(
            "leaf_translate",
            json!({ "leaf": id("leaf.about"), "site": "demo-nl", "source": "demo-en", "mode": "all" }),
        )
        .await
        .expect_err("an unknown mode and no base_version");
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
}
