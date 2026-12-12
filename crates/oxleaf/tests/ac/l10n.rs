//! L10N: a leaf's localization per site: `EnableLeaf` and `DisableLeaf` with their cascade, the
//! localizations that `leaf_get` returns, references across sites and groups, and the site sets of
//! a subtree.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: the order of the checks of the two actions, the order of a cascade, the shared values
//! of an empty start, a source that is no registered site, and the registry entries, commands and
//! tools of the two actions; they carry no AC ID. Every test runs on both databases.

use oxleaf::action::{ActionRegistry, Permission};
use oxleaf::auth::LeafAction;
use oxleaf::schema::SchemaDescription;
use oxleaf::site::{document_sites_of_subtree, enabled_sites_of_subtree};
use oxleaf::testing::{Fixture, TestApp};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::publish::{audit_count, conflict_reason, events_named, get, id, leaf, problems};
use crate::revision::revision_count;
use crate::schemas::tree;

/// `EnableLeaf` as a user: a leaf of the UX fixture on a site, with more input members.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn enable(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    more: Value,
) -> Result<Value, Error> {
    enable_id(app, user, &id(name), site, more).await
}

/// `EnableLeaf` as a user for a leaf given by its id.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn enable_id(
    app: &TestApp,
    user: &str,
    leaf: &str,
    site: &str,
    more: Value,
) -> Result<Value, Error> {
    let mut input = json!({ "leaf": leaf, "site": site });
    input
        .as_object_mut()
        .expect("an object")
        .extend(more.as_object().expect("an object").clone());
    app.as_user(user).dispatch_json("leaf_enable", input).await
}

/// `DisableLeaf` as a user: a leaf of the UX fixture on a site.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn disable(app: &TestApp, user: &str, name: &str, site: &str) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json("leaf_disable", json!({ "leaf": id(name), "site": site }))
        .await
}

/// `user` disables a leaf of the UX fixture on a site, which must succeed.
async fn disabled(app: &TestApp, user: &str, name: &str, site: &str) -> Value {
    disable(app, user, name, site)
        .await
        .unwrap_or_else(|error| panic!("{user} disables {name} on {site}: {error}"))
}

/// What `ada` gets from `leaf_get` for a leaf given by its id.
async fn get_id(app: &TestApp, leaf: &str, site: &str) -> Value {
    app.as_user("ada")
        .read_json("leaf_get", json!({ "leaf": leaf, "site": site }))
        .await
        .unwrap_or_else(|error| panic!("ada reads {leaf} on {site}: {error}"))
}

/// The `localizations` entry of a `leaf_get` result for a site.
fn entry<'a>(detail: &'a Value, site: &str) -> &'a Value {
    detail["localizations"]
        .as_array()
        .expect("localizations")
        .iter()
        .find(|entry| entry["site"] == site)
        .unwrap_or_else(|| panic!("no entry for {site}: {detail:#}"))
}

/// The `localizations` entry of a leaf of the UX fixture for a site, as `ada` reads it on
/// `demo-en`.
async fn localization(app: &TestApp, name: &str, site: &str) -> Value {
    entry(&get(app, name, "demo-en").await, site).clone()
}

/// The ids of leaves of the UX fixture, as JSON.
fn ids(names: &[&str]) -> Value {
    names.iter().map(|name| Value::from(id(name))).collect()
}

/// The reason of a `NotAllowedHere` or `Conflict` error.
#[track_caller]
fn reason(error: &Error, kind: ErrorKind) -> String {
    assert_eq!(error.kind, kind, "{error}");
    error.to_json()["error"]["reason"]
        .as_str()
        .unwrap_or_else(|| panic!("no reason: {error}"))
        .to_owned()
}

/// `ada` creates a `page` with `slug` under a parent of the UX fixture on a site; its output.
async fn page_under(app: &TestApp, parent: &str, site: &str, slug: &str) -> Value {
    app.as_user("ada")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": site, "content_type": "page", "parent": id(parent), "slug": slug,
                "fields": { "title": "Another team" },
            }),
        )
        .await
        .unwrap_or_else(|error| panic!("ada creates a page under {parent} on {site}: {error}"))
}

/// The UX fixture's leaves under `leaf.home` and under `/_data`, with their names.
const ALL_LEAVES: [&str; 17] = [
    "leaf.home",
    "leaf.about",
    "leaf.team",
    "leaf.services",
    "leaf.contact",
    "leaf.spring",
    "leaf.longPage",
    "leaf.news",
    "leaf.helloOxleaf",
    "leaf.winterSale",
    "leaf.releaseNotes",
    "leaf.categories",
    "leaf.catProduct",
    "leaf.catEngineering",
    "leaf.catCommunity",
    "leaf.mainMenu",
    "leaf.settings",
];

/// The symbolic name of a leaf id among [`ALL_LEAVES`], or the id itself.
fn name_of(leaf: &Value) -> String {
    let text = leaf.as_str().expect("a leaf id");
    ALL_LEAVES
        .iter()
        .find(|name| id(name) == text)
        .map_or_else(|| text.to_owned(), |name| (*name).to_owned())
}

/// The names of the ids in a list.
fn names_in(list: &Value) -> Vec<String> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(name_of)
        .collect()
}

/// The two site sets of a subtree, read in a transaction that is rolled back.
async fn site_sets(app: &TestApp, name: &str) -> (Vec<String>, Vec<String>) {
    let mut tx = app.storage().begin().await.expect("a transaction");
    let enabled = enabled_sites_of_subtree(&mut tx, leaf(name))
        .await
        .expect("the enabled sites");
    let documents = document_sites_of_subtree(&mut tx, leaf(name))
        .await
        .expect("the document sites");
    tx.rollback().await.expect("rolls back");
    (enabled, documents)
}

/// The default document of a content type of the app, as JSON.
fn blank(app: &TestApp, content_type: &str) -> Value {
    let description = app.resolve::<SchemaDescription>();
    Value::Object(
        description
            .blank(content_type)
            .expect("a known content type"),
    )
}

#[laravel::test]
async fn ac_l10n_01_a_new_leaf_is_enabled_on_its_site_and_absent_on_the_others() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let created = app
        .as_user("ada")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-en", "content_type": "article", "parent": id("leaf.news"),
                "fields": { "title": "Draft idea" },
            }),
        )
        .await
        .expect("ada creates an article");
    let new = created["leaf"].as_str().expect("a leaf id");

    let detail = get_id(&app, new, "demo-en").await;
    let en = entry(&detail, "demo-en");
    assert_eq!(en["state"], "enabled", "{detail:#}");
    assert_eq!(en["path"], "/news/draft-idea", "{detail:#}");
    let nl = entry(&detail, "demo-nl");
    assert_eq!(nl["state"], "absent", "{detail:#}");
    for key in ["slug", "path", "url"] {
        assert_eq!(nl[key], Value::Null, "{key}: {detail:#}");
    }
    assert_eq!(get_id(&app, new, "demo-nl").await["status"], "disabled");
}

#[laravel::test]
async fn ac_l10n_02_enabling_as_a_copy_creates_a_draft_with_the_source_fields_and_uids() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let en_before = get(&app, "leaf.team", "demo-en").await;

    let output = enable(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        json!({ "start_from": "copy", "source": "demo-en" }),
    )
    .await
    .expect("ada enables team on demo-nl");

    assert_eq!(output["created_document"], true, "{output:#}");
    assert_eq!(output["slug"], "team", "{output:#}");
    assert_eq!(output["path"], "/over-ons/team", "{output:#}");
    assert_eq!(output["version"], 1, "{output:#}");
    let nl = get(&app, "leaf.team", "demo-nl").await;
    assert_eq!(nl["status"], "draft", "{nl:#}");
    assert_eq!(
        nl["fields"], en_before["fields"],
        "every value and _uid is copied"
    );
    let en_after = get(&app, "leaf.team", "demo-en").await;
    assert_eq!(en_after["version"], en_before["version"]);
}

#[laravel::test]
async fn ac_l10n_03_enabling_empty_starts_from_the_default_document() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = enable(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        json!({ "start_from": "empty" }),
    )
    .await
    .expect("ada enables team empty on demo-nl");

    assert_eq!(output["slug"], "team", "{output:#}");
    assert_eq!(output["path"], "/over-ons/team", "{output:#}");
    let nl = get(&app, "leaf.team", "demo-nl").await;
    assert_eq!(nl["status"], "draft", "{nl:#}");
    assert_eq!(nl["version"], 1, "{nl:#}");
    assert_eq!(nl["fields"], blank(&app, "page"), "{nl:#}");
}

#[laravel::test]
async fn ac_l10n_04_an_empty_start_takes_the_shared_values_of_the_reference_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let en = get(&app, "leaf.releaseNotes", "demo-en").await;

    enable(
        &app,
        "ada",
        "leaf.releaseNotes",
        "demo-nl",
        json!({ "start_from": "empty" }),
    )
    .await
    .expect("ada enables the release notes empty on demo-nl");

    let nl = get(&app, "leaf.releaseNotes", "demo-nl").await;
    let shared = ["published_at", "category", "featured", "hero_image"];
    for field in shared {
        assert_eq!(nl["fields"][field], en["fields"][field], "{field}: {nl:#}");
    }
    assert_eq!(nl["fields"]["published_at"], "2026-12-05T09:00:00Z");
    let blank = blank(&app, "article");
    let fields = nl["fields"].as_object().expect("fields");
    assert_eq!(
        fields.keys().collect::<Vec<_>>(),
        blank
            .as_object()
            .expect("an object")
            .keys()
            .collect::<Vec<_>>(),
        "{nl:#}"
    );
    for (field, value) in fields {
        if !shared.contains(&field.as_str()) {
            assert_eq!(value, &blank[field], "{field}: {nl:#}");
        }
    }
    assert_eq!(nl["path"], "/nieuws/release-notes-0-1", "{nl:#}");
}

#[laravel::test]
async fn ac_l10n_05_without_a_start_option_the_leaf_is_copied_from_the_first_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = enable(&app, "ada", "leaf.team", "demo-nl", json!({}))
        .await
        .expect("ada enables team on demo-nl");

    assert_eq!(output["start_from"], "copy", "{output:#}");
    assert_eq!(output["source"], "demo-en", "{output:#}");
    assert_eq!(
        get(&app, "leaf.team", "demo-nl").await["fields"],
        get(&app, "leaf.team", "demo-en").await["fields"]
    );
}

#[laravel::test]
async fn ac_l10n_06_a_derived_slug_that_a_sibling_uses_gets_a_suffix() {
    let app = TestApp::fixture(Fixture::Ux).await;
    page_under(&app, "leaf.about", "demo-nl", "team").await;

    let output = enable(&app, "ada", "leaf.team", "demo-nl", json!({}))
        .await
        .expect("ada enables team on demo-nl");

    assert_eq!(output["slug"], "team-2", "{output:#}");
    assert_eq!(output["path"], "/over-ons/team-2", "{output:#}");
}

#[laravel::test]
async fn ac_l10n_07_a_given_slug_is_normalized() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = enable(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        json!({ "slug": "Het Team" }),
    )
    .await
    .expect("ada enables team on demo-nl");

    assert_eq!(output["slug"], "het-team", "{output:#}");
    assert_eq!(output["path"], "/over-ons/het-team", "{output:#}");
}

#[laravel::test]
async fn ac_l10n_08_a_given_slug_that_a_sibling_uses_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    page_under(&app, "leaf.about", "demo-nl", "team").await;

    let error = enable(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        json!({ "slug": "team" }),
    )
    .await
    .expect_err("the sibling has the slug team");

    let found = problems(&error);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["key"], "validation.slug.taken");
    assert_eq!(found[0]["path"], "@slug");
    assert_eq!(
        localization(&app, "leaf.team", "demo-nl").await["state"],
        "absent"
    );
}

#[laravel::test]
async fn ac_l10n_09_a_leaf_is_enabled_only_under_an_enabled_parent() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let members = app
        .as_user("ada")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-en", "content_type": "page", "parent": id("leaf.team"),
                "fields": { "title": "Members" },
            }),
        )
        .await
        .expect("ada creates Members under team");

    let enabled = enable_id(
        &app,
        "ada",
        members["leaf"].as_str().expect("a leaf id"),
        "demo-nl",
        json!({}),
    )
    .await
    .expect_err("team is not enabled on demo-nl");
    let created = app
        .as_user("ada")
        .dispatch_json(
            "leaf_create",
            json!({ "site": "demo-nl", "content_type": "page", "parent": id("leaf.longPage") }),
        )
        .await
        .expect_err("the long page is not enabled on demo-nl");

    assert_eq!(conflict_reason(&enabled), "parent_not_enabled");
    assert_eq!(conflict_reason(&created), "parent_not_enabled");
}

#[laravel::test]
async fn ac_l10n_10_disabling_cascades_to_the_enabled_descendants() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let about_before = localization(&app, "leaf.about", "demo-en").await;
    let team_before = localization(&app, "leaf.team", "demo-en").await;

    let output = disabled(&app, "paula", "leaf.about", "demo-en").await;

    assert_eq!(output["cascaded"], ids(&["leaf.team"]), "{output:#}");
    let about = localization(&app, "leaf.about", "demo-en").await;
    let team = localization(&app, "leaf.team", "demo-en").await;
    assert_eq!(about["state"], "disabled", "{about:#}");
    assert_eq!(about["disabled_via"], Value::Null, "{about:#}");
    assert_eq!(team["state"], "disabled", "{team:#}");
    assert_eq!(team["disabled_via"], id("leaf.about"), "{team:#}");
    for (after, before) in [(&about, &about_before), (&team, &team_before)] {
        assert_eq!(after["slug"], before["slug"]);
        assert_eq!(after["path"], before["path"]);
    }
    assert_eq!(about["slug"], "about");
    assert_eq!(team["path"], "/about/team");
    assert_eq!(
        localization(&app, "leaf.about", "demo-nl").await["state"],
        "enabled"
    );
}

#[laravel::test]
async fn ac_l10n_11_enabling_again_restores_the_cascade_and_the_statuses() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut before = Vec::new();
    for name in ["leaf.about", "leaf.team"] {
        before.push((
            get(&app, name, "demo-en").await["version"].clone(),
            revision_count(&app, name, "demo-en").await,
        ));
    }
    disabled(&app, "paula", "leaf.about", "demo-en").await;

    let output = enable(&app, "paula", "leaf.about", "demo-en", json!({}))
        .await
        .expect("paula enables about again");

    assert_eq!(output["created_document"], false, "{output:#}");
    assert_eq!(output["cascaded"], ids(&["leaf.team"]), "{output:#}");
    for (name, (version, revisions)) in ["leaf.about", "leaf.team"].into_iter().zip(before) {
        let detail = get(&app, name, "demo-en").await;
        assert_eq!(detail["status"], "published", "{name}: {detail:#}");
        assert_eq!(detail["version"], version, "{name}");
        assert_eq!(
            revision_count(&app, name, "demo-en").await,
            revisions,
            "{name}"
        );
    }
}

#[laravel::test]
async fn ac_l10n_12_a_descendant_switched_off_itself_stays_off() {
    let app = TestApp::fixture(Fixture::Ux).await;
    disabled(&app, "paula", "leaf.team", "demo-en").await;
    disabled(&app, "paula", "leaf.about", "demo-en").await;

    let output = enable(&app, "paula", "leaf.about", "demo-en", json!({}))
        .await
        .expect("paula enables about again");

    assert_eq!(output["cascaded"], json!([]), "{output:#}");
    assert_eq!(
        localization(&app, "leaf.about", "demo-en").await["state"],
        "enabled"
    );
    let team = localization(&app, "leaf.team", "demo-en").await;
    assert_eq!(team["state"], "disabled", "{team:#}");
    assert_eq!(team["disabled_via"], Value::Null, "{team:#}");
}

#[laravel::test]
async fn ac_l10n_13_a_start_option_for_a_kept_document_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let fields = get(&app, "leaf.services", "demo-nl").await["fields"].clone();
    disabled(&app, "paula", "leaf.services", "demo-nl").await;

    let refused = enable(
        &app,
        "paula",
        "leaf.services",
        "demo-nl",
        json!({ "start_from": "empty" }),
    )
    .await
    .expect_err("services has a document on demo-nl");
    let between = localization(&app, "leaf.services", "demo-nl").await;
    enable(&app, "paula", "leaf.services", "demo-nl", json!({}))
        .await
        .expect("paula enables services again");

    assert_eq!(conflict_reason(&refused), "document_exists");
    assert_eq!(between["state"], "disabled", "{between:#}");
    let after = get(&app, "leaf.services", "demo-nl").await;
    assert_eq!(after["status"], "published", "{after:#}");
    assert_eq!(after["fields"], fields);
}

#[laravel::test]
async fn ac_l10n_14_enabling_an_enabled_leaf_and_disabling_an_absent_one_are_conflicts() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let enabled = enable(&app, "paula", "leaf.about", "demo-nl", json!({}))
        .await
        .expect_err("about is enabled on demo-nl");
    let disabled = disable(&app, "paula", "leaf.team", "demo-nl")
        .await
        .expect_err("team is absent on demo-nl");

    assert_eq!(conflict_reason(&enabled), "already_enabled");
    assert_eq!(conflict_reason(&disabled), "not_enabled");
}

#[laravel::test]
async fn ac_l10n_15_enabling_and_disabling_need_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let audit = audit_count(&app).await;
    let mut states = Vec::new();
    for (name, site) in [
        ("leaf.services", "demo-nl"),
        ("leaf.team", "demo-nl"),
        ("leaf.services", "demo-en"),
    ] {
        states.push(localization(&app, name, site).await["state"].clone());
    }

    let eddie = disable(&app, "eddie", "leaf.services", "demo-nl").await;
    let tess = enable(&app, "tess", "leaf.team", "demo-nl", json!({})).await;
    let agent = app
        .as_token("token.contentAgent")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-en" }),
        )
        .await;

    for (who, result) in [("eddie", eddie), ("tess", tess), ("token", agent)] {
        let error = result.expect_err(who);
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{who}: {error}");
    }
    for ((name, site), state) in [
        ("leaf.services", "demo-nl"),
        ("leaf.team", "demo-nl"),
        ("leaf.services", "demo-en"),
    ]
    .into_iter()
    .zip(states)
    {
        assert_eq!(
            localization(&app, name, site).await["state"],
            state,
            "{name} on {site}"
        );
    }
    assert_eq!(audit_count(&app).await, audit);
}

#[laravel::test]
async fn ac_l10n_16_a_copy_needs_view_on_the_source_and_an_empty_start_does_not() {
    let app = tree::build().await;
    let home = app
        .as_user("root")
        .dispatch_json(
            "leaf_create",
            json!({ "site": "main-en", "content_type": "page", "fields": { "title": "Home" } }),
        )
        .await
        .expect("root creates the home leaf");
    let home = home["leaf"].as_str().expect("a leaf id");

    let copy = enable_id(
        &app,
        "pia",
        home,
        "main-de",
        json!({ "start_from": "copy" }),
    )
    .await
    .expect_err("pia holds no view on main-en");
    let empty = enable_id(
        &app,
        "pia",
        home,
        "main-de",
        json!({ "start_from": "empty" }),
    )
    .await
    .expect("pia enables the home leaf empty");

    assert_eq!(copy.kind, ErrorKind::PermissionDenied, "{copy}");
    assert_eq!(empty["slug"], "", "{empty:#}");
    assert_eq!(empty["path"], "/", "{empty:#}");
}

#[laravel::test]
async fn ac_l10n_17_both_actions_are_audited_emitted_and_logged() {
    let app = TestApp::fixture(Fixture::Ux).await;

    disabled(&app, "paula", "leaf.about", "demo-en").await;
    enable(&app, "paula", "leaf.about", "demo-en", json!({}))
        .await
        .expect("paula enables about again");

    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    let items = page["items"].as_array().expect("items");
    for (entry, code) in items[..2]
        .iter()
        .zip(["enabled_on_site", "disabled_on_site"])
    {
        assert_eq!(entry["code"], code, "{entry:#}");
        assert_eq!(entry["actor"]["user"], id("user.paula"), "{entry:#}");
        assert_eq!(entry["target"]["id"], id("leaf.about"), "{entry:#}");
        assert_eq!(entry["site"], "demo-en", "{entry:#}");
        assert_eq!(
            entry["details"]["cascaded"],
            ids(&["leaf.team"]),
            "{entry:#}"
        );
    }
    for name in ["LeafDisabled", "LeafEnabled"] {
        let events = events_named(&app, name);
        assert_eq!(events.len(), 1, "{name}: {events:?}");
        assert_eq!(events[0]["leaf"], id("leaf.about"), "{name}");
        assert_eq!(events[0]["site"], "demo-en", "{name}");
        assert_eq!(events[0]["cascaded"], ids(&["leaf.team"]), "{name}");
    }
    let actions: Vec<&str> = app.write_log().iter().map(|entry| entry.action).collect();
    assert_eq!(actions, ["DisableLeaf", "EnableLeaf"]);
}

#[laravel::test]
async fn ac_l10n_18_disabling_the_home_leaf_switches_off_its_routable_tree_only() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut en_before = Vec::new();
    for name in ALL_LEAVES {
        en_before.push(localization(&app, name, "demo-en").await);
    }

    let output = disabled(&app, "paula", "leaf.home", "demo-nl").await;

    let mut cascaded = names_in(&output["cascaded"]);
    cascaded.sort();
    let mut expected = vec![
        "leaf.about",
        "leaf.services",
        "leaf.contact",
        "leaf.spring",
        "leaf.news",
        "leaf.categories",
        "leaf.catProduct",
        "leaf.catEngineering",
        "leaf.helloOxleaf",
        "leaf.winterSale",
    ];
    expected.sort_unstable();
    assert_eq!(cascaded, expected, "{output:#}");
    for name in ["leaf.mainMenu", "leaf.settings"] {
        assert_eq!(
            localization(&app, name, "demo-nl").await["state"],
            "enabled",
            "{name}"
        );
    }
    for (name, before) in ALL_LEAVES.into_iter().zip(en_before) {
        assert_eq!(localization(&app, name, "demo-en").await, before, "{name}");
    }
}

#[laravel::test]
async fn ac_l10n_19_a_leaf_enabled_on_one_site_only_can_be_disabled() {
    let app = TestApp::fixture(Fixture::Ux).await;

    disabled(&app, "paula", "leaf.team", "demo-en").await;

    let detail = get(&app, "leaf.team", "demo-en").await;
    assert_eq!(entry(&detail, "demo-en")["state"], "disabled", "{detail:#}");
    assert_eq!(entry(&detail, "demo-nl")["state"], "absent", "{detail:#}");
}

#[laravel::test]
async fn ac_l10n_21_a_link_into_another_site_group_blocks_saving() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = get(&app, "leaf.helloOxleaf", "demo-en").await["version"].clone();

    let error = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id("leaf.helloOxleaf"), "site": "demo-en", "base_version": before,
                "fields": { "cta": { "type": "page", "leaf": id("leaf.bAbout"), "text": null } },
            }),
        )
        .await
        .expect_err("leaf.bAbout is in the group brand-b");

    let found = problems(&error);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["path"], "cta", "{found:#?}");
    assert_eq!(found[0]["key"], "validation.reference.otherGroup");
    assert_eq!(found[0]["tier"], "save");
    assert_eq!(
        get(&app, "leaf.helloOxleaf", "demo-en").await["version"],
        before
    );
}

#[laravel::test]
async fn ac_l10n_22_a_reference_to_a_leaf_not_enabled_on_the_site_may_be_saved() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let version = get(&app, "leaf.helloOxleaf", "demo-nl").await["version"].clone();

    app.as_user("ada")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id("leaf.helloOxleaf"), "site": "demo-nl", "base_version": version,
                "fields": { "related": ids(&["leaf.winterSale", "leaf.releaseNotes"]) },
            }),
        )
        .await
        .expect("a leaf absent on demo-nl may be referenced");

    assert_eq!(
        get(&app, "leaf.helloOxleaf", "demo-nl").await["fields"]["related"],
        ids(&["leaf.winterSale", "leaf.releaseNotes"])
    );
}

#[laravel::test]
async fn ac_l10n_23_the_localizations_have_one_entry_per_site_with_seven_keys() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let detail = get(&app, "leaf.about", "demo-en").await;

    let entries = detail["localizations"].as_array().expect("localizations");
    let sites: Vec<&Value> = entries.iter().map(|entry| &entry["site"]).collect();
    assert_eq!(sites, ["demo-en", "demo-nl"], "{detail:#}");
    for entry in entries {
        let mut keys: Vec<&str> = entry
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "disabled_via",
                "path",
                "site",
                "slug",
                "state",
                "status",
                "url"
            ],
            "{entry:#}"
        );
    }
}

#[laravel::test]
async fn ac_l10n_24_a_translator_edits_one_site_only() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let en_before = get(&app, "leaf.about", "demo-en").await;
    let version = get(&app, "leaf.about", "demo-nl").await["version"].clone();

    app.as_user("tess")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id("leaf.about"), "site": "demo-nl", "base_version": version,
                "fields": { "title": "Over ons!" },
            }),
        )
        .await
        .expect("tess translates about on demo-nl");

    assert_eq!(
        get(&app, "leaf.about", "demo-nl").await["fields"]["title"],
        "Over ons!"
    );
    let en_after = get(&app, "leaf.about", "demo-en").await;
    for key in ["fields", "version", "status"] {
        assert_eq!(en_after[key], en_before[key], "{key}");
    }
}

#[laravel::test]
async fn ac_l10n_26_the_site_sets_of_a_subtree_follow_enabling_and_documents() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let about = site_sets(&app, "leaf.about").await;
    let team = site_sets(&app, "leaf.team").await;
    disabled(&app, "paula", "leaf.about", "demo-en").await;
    let after = site_sets(&app, "leaf.about").await;

    let both = vec!["demo-en".to_owned(), "demo-nl".to_owned()];
    assert_eq!(about, (both.clone(), both.clone()));
    assert_eq!(
        team,
        (vec!["demo-en".to_owned()], vec!["demo-en".to_owned()])
    );
    assert_eq!(after, (vec!["demo-nl".to_owned()], both));
}

#[laravel::test]
async fn ac_l10n_27_a_source_with_an_empty_start_is_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = enable(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        json!({ "start_from": "empty", "source": "demo-en" }),
    )
    .await
    .expect_err("source applies to a copy only");

    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    assert_eq!(
        localization(&app, "leaf.team", "demo-nl").await["state"],
        "absent"
    );
}

#[laravel::test]
async fn ac_l10n_28_disabling_one_site_leaves_the_other_untouched() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = get(&app, "leaf.services", "demo-en").await;

    disabled(&app, "paula", "leaf.services", "demo-nl").await;

    let after = get(&app, "leaf.services", "demo-en").await;
    for key in ["status", "version", "fields"] {
        assert_eq!(after[key], before[key], "{key}");
    }
    let nl = entry(&after, "demo-nl");
    assert_eq!(nl["state"], "disabled", "{after:#}");
    assert_eq!(nl["status"], "disabled", "{after:#}");
    assert!(events_named(&app, "LeafPublished").is_empty());
    let actions: Vec<&str> = app.write_log().iter().map(|entry| entry.action).collect();
    assert_eq!(actions, ["DisableLeaf"]);
}

#[laravel::test]
async fn ac_l10n_29_a_copy_needs_a_document_on_a_source_of_the_group() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let same = enable(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        json!({ "start_from": "copy", "source": "demo-nl" }),
    )
    .await
    .expect_err("team has no document on demo-nl");
    let other = enable(
        &app,
        "ada",
        "leaf.team",
        "demo-nl",
        json!({ "start_from": "copy", "source": "brand-b-en" }),
    )
    .await
    .expect_err("brand-b-en is in another group");

    assert_eq!(reason(&same, ErrorKind::Conflict), "no_source_document");
    assert_eq!(
        reason(&other, ErrorKind::NotAllowedHere),
        "other_site_group"
    );
    assert_eq!(
        localization(&app, "leaf.team", "demo-nl").await["state"],
        "absent"
    );
}

#[laravel::test]
async fn a_cascade_lists_the_descendants_depth_first_in_sibling_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let children: Vec<String> = app
        .as_user("ada")
        .read_json(
            "tree_list",
            json!({ "site": "demo-nl", "parent": id("leaf.home"), "per_page": 200 }),
        )
        .await
        .expect("ada lists the children of home")["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["status"] != "disabled")
        .map(|item| name_of(&item["leaf"]))
        .collect();

    let output = disabled(&app, "paula", "leaf.home", "demo-nl").await;

    let cascaded = names_in(&output["cascaded"]);
    let top: Vec<&String> = cascaded
        .iter()
        .filter(|name| children.contains(name))
        .collect();
    assert_eq!(top, children.iter().collect::<Vec<_>>(), "{cascaded:?}");
    let place = |name: &str| {
        cascaded
            .iter()
            .position(|item| item == name)
            .unwrap_or_else(|| panic!("{name} in {cascaded:?}"))
    };
    // The articles of the news section come right after it, before the next sibling.
    for article in ["leaf.helloOxleaf", "leaf.winterSale"] {
        assert!(place("leaf.news") < place(article), "{cascaded:?}");
        assert!(place(article) < place("leaf.categories"), "{cascaded:?}");
    }
    for category in ["leaf.catProduct", "leaf.catEngineering"] {
        assert!(place("leaf.categories") < place(category), "{cascaded:?}");
    }
}

#[laravel::test]
async fn the_checks_of_enable_and_disable_run_in_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let unknown = "00000000-0000-4000-8000-00000000abcd";

    let no_leaf = enable_id(&app, "eddie", unknown, "demo-nl", json!({}))
        .await
        .expect_err("no such leaf");
    let no_site = enable(&app, "ada", "leaf.team", "nowhere", json!({}))
        .await
        .expect_err("no such site");
    let other_group = enable(&app, "ada", "leaf.about", "brand-b-en", json!({}))
        .await
        .expect_err("about is not in brand-b");
    let trashed = enable(&app, "ada", "leaf.oldPromo", "demo-nl", json!({}))
        .await
        .expect_err("old promo is in the trash");
    let trashed_off = disable(&app, "ada", "leaf.oldPromo", "demo-en")
        .await
        .expect_err("old promo is in the trash");
    let denied_first = disable(&app, "eddie", "leaf.team", "demo-nl")
        .await
        .expect_err("eddie holds no publish");
    let unregistered = enable(
        &app,
        "eddie",
        "leaf.team",
        "demo-nl",
        json!({ "source": "nowhere" }),
    )
    .await
    .expect_err("nowhere is no site");

    for error in [&no_leaf, &no_site, &other_group] {
        assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    }
    assert_eq!(no_site.to_json()["error"]["resource"], "site", "{no_site}");
    assert_eq!(other_group.to_json()["error"]["resource"], "leaf");
    assert_eq!(trashed.kind, ErrorKind::Trashed, "{trashed}");
    assert_eq!(trashed_off.kind, ErrorKind::Trashed, "{trashed_off}");
    assert_eq!(
        denied_first.kind,
        ErrorKind::PermissionDenied,
        "permission comes before the state: {denied_first}"
    );
    assert_eq!(unregistered.kind, ErrorKind::InvalidInput, "{unregistered}");
}

#[laravel::test]
async fn an_empty_start_keeps_the_shared_values_of_the_group_equal() {
    let app = tree::build().await;
    let root = app.as_user("root");
    let home = root
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "main-en", "content_type": "page",
                "fields": { "title": "Home", "code": "H-1" },
            }),
        )
        .await
        .expect("root creates the home leaf");
    let home = home["leaf"].as_str().expect("a leaf id").to_owned();

    let output = enable_id(
        &app,
        "root",
        &home,
        "main-de",
        json!({ "start_from": "empty" }),
    )
    .await
    .expect("root enables the home leaf empty");

    assert_eq!(output["start_from"], "empty", "{output:#}");
    assert_eq!(output["source"], Value::Null, "{output:#}");
    assert_eq!(output["created_document"], true, "{output:#}");
    let de = root
        .read_json("leaf_get", json!({ "leaf": home, "site": "main-de" }))
        .await
        .expect("root reads the home leaf on main-de");
    assert_eq!(de["fields"]["code"], "H-1", "{de:#}");
    assert_eq!(de["fields"]["title"], "", "{de:#}");
    let entry = app
        .as_system()
        .read_json("audit_list", json!({}))
        .await
        .expect("the system reads the audit log")["items"][0]
        .clone();
    assert_eq!(entry["code"], "enabled_on_site", "{entry:#}");
    assert_eq!(
        entry["details"],
        json!({ "start_from": "empty", "source": null, "created_document": true, "cascaded": [] })
    );
    let events = events_named(&app, "LeafEnabled");
    assert_eq!(events.len(), 1, "{events:?}");
    for key in [
        "leaf",
        "site",
        "created_document",
        "start_from",
        "source",
        "slug",
        "path",
        "version",
        "cascaded",
    ] {
        assert_eq!(events[0][key], output[key], "{key}");
    }
}

#[laravel::test]
async fn enable_and_disable_are_in_the_registry_with_their_meta_inputs_commands_and_tools() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    for (wire, name, code, event, destructive, properties, required) in [
        (
            "leaf_enable",
            "EnableLeaf",
            "enabled_on_site",
            "LeafEnabled",
            false,
            vec!["leaf", "site", "start_from", "source", "slug"],
            vec!["leaf", "site"],
        ),
        (
            "leaf_disable",
            "DisableLeaf",
            "disabled_on_site",
            "LeafDisabled",
            true,
            vec!["leaf", "site"],
            vec!["leaf", "site"],
        ),
    ] {
        let entry = actions.get(wire).unwrap_or_else(|| panic!("{wire}"));
        let meta = &entry.meta;
        assert_eq!(
            (meta.name, meta.audit_code, meta.event),
            (name, code, event)
        );
        assert_eq!(
            meta.needs,
            [Permission::Leaf(LeafAction::Publish)],
            "{wire}"
        );
        assert!(!meta.user_only, "{wire}");
        assert_eq!(
            [meta.cli, meta.mcp, meta.destructive],
            [true, true, destructive],
            "{wire}"
        );
        let keys: Vec<&str> = entry.input_schema["properties"]
            .as_object()
            .expect("properties")
            .keys()
            .map(String::as_str)
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        let mut expected = properties.clone();
        expected.sort_unstable();
        assert_eq!(sorted, expected, "{wire}");
        assert_eq!(entry.input_schema["required"], json!(required), "{wire}");
    }
    let schema = &actions.get("leaf_enable").expect("registered").input_schema;
    assert_eq!(
        schema["$defs"]["StartFrom"]["enum"],
        json!(["copy", "empty"]),
        "{schema:#}"
    );
    let commands = app.command_names();
    for command in ["oxleaf:leaf:enable", "oxleaf:leaf:disable"] {
        assert!(commands.iter().any(|name| name == command), "{command}");
    }

    let publisher = app
        .as_user("paula")
        .dispatch(oxleaf::auth::CreateToken {
            name: "Publisher".to_owned(),
            expires_in_days: Some(30),
            scopes: serde_json::from_value(json!({ "demo-en": ["view", "edit", "publish"] }))
                .expect("scopes"),
        })
        .await
        .expect("paula creates a publishing token");
    let listed = crate::mcp::names(
        &app.mcp()
            .token(&publisher.secret)
            .call("tools/list", json!({}))
            .await,
    );
    let agent = crate::mcp::names(
        &app.mcp()
            .token(oxleaf::testing::ux::FIXTURE_AGENT_TOKEN)
            .call("tools/list", json!({}))
            .await,
    );
    for tool in ["leaf_enable", "leaf_disable"] {
        assert!(listed.contains(&tool.to_owned()), "{tool}: {listed:?}");
        assert!(!agent.contains(&tool.to_owned()), "{tool}: {agent:?}");
    }
}

#[laravel::test]
async fn ac_l10n_20_a_reference_resolves_per_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let nl_origin = crate::assets_support::site_of(&app, "demo-nl")
        .origin()
        .to_owned();

    let results = app
        .scope(async move || {
            let mut tx = storage.begin().await.expect("a transaction");
            let mut results = Vec::new();
            for (name, site) in [
                ("leaf.winterSale", "demo-nl"),
                ("leaf.releaseNotes", "demo-nl"),
                ("leaf.settings", "demo-en"),
                ("leaf.bAbout", "demo-en"),
                ("leaf.oldPromo", "demo-en"),
            ] {
                results.push(
                    oxleaf::site::resolve_leaf(&mut tx, leaf(name), site)
                        .await
                        .expect("resolved"),
                );
            }
            tx.rollback().await.expect("rolled back");
            results
        })
        .await;

    use oxleaf::site::LeafOnSite;
    assert_eq!(
        results,
        [
            LeafOnSite::Enabled {
                path: "/nieuws/winteractie".to_owned(),
                url: Some(format!("{nl_origin}/nl/nieuws/winteractie")),
            },
            LeafOnSite::NotEnabled,
            LeafOnSite::Enabled {
                path: "/_data/settings".to_owned(),
                url: None,
            },
            LeafOnSite::OtherGroup,
            LeafOnSite::Gone,
        ]
    );
}

#[laravel::test]
async fn ac_l10n_25_enable_answers_not_found_for_another_group_and_trashed_in_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");

    let other = ada
        .dispatch_json(
            "leaf_enable",
            json!({ "leaf": id("leaf.about"), "site": "brand-b-en" }),
        )
        .await
        .expect_err("another group");
    let trashed = ada
        .dispatch_json(
            "leaf_enable",
            json!({ "leaf": id("leaf.oldPromo"), "site": "demo-nl" }),
        )
        .await
        .expect_err("in the trash");

    assert_eq!(other.kind, ErrorKind::NotFound, "{other}");
    assert_eq!(trashed.kind, ErrorKind::Trashed, "{trashed}");
}

#[laravel::test]
async fn ac_l10n_30_a_follower_is_enabled_as_a_copy_of_the_site_it_follows() {
    let (app, base) = crate::schemas::follow::base().await;
    let root = app.as_user("root");
    let created = root
        .dispatch_json(
            "leaf_create",
            serde_json::json!({
                "site": "hq-de", "content_type": "page", "parent": base.base,
                "fields": { "title": "Spät" },
            }),
        )
        .await
        .expect("root creates the page on hq-de");
    let leaf = created["leaf"].clone();
    root.dispatch_json(
        "leaf_enable",
        serde_json::json!({ "leaf": leaf, "site": "hq-en" }),
    )
    .await
    .expect("root enables it on hq-en");
    let en = root
        .read_json(
            "leaf_get",
            serde_json::json!({ "leaf": leaf, "site": "hq-en" }),
        )
        .await
        .expect("root reads it on hq-en");
    root.dispatch_json(
        "leaf_update",
        serde_json::json!({
            "leaf": leaf, "site": "hq-en", "base_version": en["version"],
            "fields": { "title": "Late" },
        }),
    )
    .await
    .expect("root saves the title on hq-en");

    let enabled = root
        .dispatch_json(
            "leaf_enable",
            serde_json::json!({ "leaf": leaf, "site": "shop-en" }),
        )
        .await
        .expect("root enables it on shop-en");

    assert_eq!(enabled["start_from"], "copy", "{enabled:#}");
    assert_eq!(enabled["source"], "hq-en", "{enabled:#}");
    let shop = root
        .read_json(
            "leaf_get",
            serde_json::json!({ "leaf": leaf, "site": "shop-en" }),
        )
        .await
        .expect("root reads it on shop-en");
    assert_eq!(shop["fields"]["title"], "Late", "{shop:#}");
}
