//! SHARED: shared fields, whose value is the same on every site of the group: who may change one,
//! and the sync of a changed value into the working drafts of the other sites.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: an autosave run whose synced revision joins the run, and a sync that rolls back with
//! its write; they carry no AC ID. Every test runs on both databases.

use oxleaf::action::{ErrorData, Source};
use oxleaf::schema::SchemaDescription;
use oxleaf::site::shared::changed_shared_paths;
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{Fixture, TestApp};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::mcp::{agent_version, call_tool, result, update_arguments};
use crate::publish::{
    audit_count, events_named, get, get_live, id, newest_entry, publish_now, update, version,
};
use crate::revision::revision_list;

/// `UpdateLeaf` as a user on a leaf of the UX fixture at the current version.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn save(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    fields: Value,
) -> Result<(), Error> {
    let base = version(app, name, site).await;
    app.as_user(user)
        .dispatch(update(name, site, base, fields))
        .await
        .map(|_| ())
}

/// AC-SHARED-01's When: `ada` saves `featured` false on `leaf.helloOxleaf` (`demo-en`).
async fn unfeature(app: &TestApp) {
    save(
        app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "featured": false }),
    )
    .await
    .expect("ada saves featured false");
}

#[laravel::test]
async fn ac_shared_01_a_changed_shared_value_is_synced_as_a_save_of_the_other_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl_before = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(nl_before["fields"]["featured"], true);
    assert_eq!(nl_before["status"], "published");

    unfeature(&app).await;

    let nl = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(nl["fields"]["featured"], false, "{nl:#}");
    assert_eq!(
        nl["version"],
        nl_before["version"].as_u64().expect("a version") + 1
    );
    assert_eq!(nl["status"], "changed", "{nl:#}");
}

#[laravel::test]
async fn ac_shared_02_the_sync_changes_only_the_shared_value() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = get(&app, "leaf.helloOxleaf", "demo-nl").await["fields"].clone();
    unfeature(&app).await;

    let after = get(&app, "leaf.helloOxleaf", "demo-nl").await["fields"].clone();

    assert_eq!(after["title"], "Hallo Oxleaf");
    assert_eq!(after["summary"], "Ons eerste artikel.");
    let (before, after) = (
        before.as_object().expect("fields"),
        after.as_object().expect("fields"),
    );
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (key, value) in before {
        if key != "featured" {
            assert_eq!(&after[key], value, "{key}");
        }
    }
}

#[laravel::test]
async fn ac_shared_03_the_live_version_keeps_the_old_value_until_the_site_publishes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    unfeature(&app).await;

    let live_before = get_live(&app, "leaf.helloOxleaf", "demo-nl").await;
    publish_now(&app, "paula", "leaf.helloOxleaf", "demo-nl")
        .await
        .expect("paula publishes on demo-nl");
    let live_after = get_live(&app, "leaf.helloOxleaf", "demo-nl").await;

    assert_eq!(live_before["fields"]["featured"], true, "{live_before:#}");
    assert_eq!(live_after["fields"]["featured"], false, "{live_after:#}");
    assert_eq!(live_after["status"], "published", "{live_after:#}");
}

#[laravel::test]
async fn ac_shared_04_a_save_without_a_shared_change_syncs_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl_before = get(&app, "leaf.helloOxleaf", "demo-nl").await;

    save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "summary": "Edited" }),
    )
    .await
    .expect("ada saves the summary");

    let nl = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    for key in ["version", "fields", "status"] {
        assert_eq!(nl[key], nl_before[key], "{key}");
    }
    let newest = newest_entry(&app).await;
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(newest["details"]["synced_sites"], json!([]), "{newest:#}");
}

#[laravel::test]
async fn ac_shared_05_translate_alone_may_not_change_a_shared_value() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl_before = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    let en_before = get(&app, "leaf.helloOxleaf", "demo-en").await;

    let error = save(
        &app,
        "tess",
        "leaf.helloOxleaf",
        "demo-nl",
        json!({ "title": "Hallo!", "featured": false }),
    )
    .await
    .expect_err("tess holds only translate on demo-nl");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    let nl = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    let en = get(&app, "leaf.helloOxleaf", "demo-en").await;
    for key in ["fields", "version"] {
        assert_eq!(nl[key], nl_before[key], "demo-nl {key}");
        assert_eq!(en[key], en_before[key], "demo-en {key}");
    }
}

#[laravel::test]
async fn ac_shared_06_translate_may_send_the_shared_values_unchanged() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let stored = get(&app, "leaf.helloOxleaf", "demo-nl").await["fields"].clone();
    let en_version = version(&app, "leaf.helloOxleaf", "demo-en").await;
    let mut fields = json!({ "title": "Hallo!" });
    for shared in ["published_at", "category", "featured", "hero_image"] {
        fields[shared] = stored[shared].clone();
    }

    save(&app, "tess", "leaf.helloOxleaf", "demo-nl", fields)
        .await
        .expect("the shared values equal the stored ones");

    assert_eq!(
        get(&app, "leaf.helloOxleaf", "demo-nl").await["fields"]["title"],
        "Hallo!"
    );
    assert_eq!(
        version(&app, "leaf.helloOxleaf", "demo-en").await,
        en_version
    );
}

#[laravel::test]
async fn ac_shared_07_edit_on_any_site_of_the_group_changes_a_shared_value_everywhere() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let en_before = version(&app, "leaf.helloOxleaf", "demo-en").await;

    save(
        &app,
        "eddie",
        "leaf.helloOxleaf",
        "demo-nl",
        json!({ "published_at": "2026-12-03T09:15:00Z" }),
    )
    .await
    .expect("eddie saves published_at on demo-nl");

    for site in ["demo-nl", "demo-en"] {
        assert_eq!(
            get(&app, "leaf.helloOxleaf", site).await["fields"]["published_at"],
            "2026-12-03T09:15:00Z",
            "{site}"
        );
    }
    assert_eq!(
        version(&app, "leaf.helloOxleaf", "demo-en").await.get(),
        en_before.get() + 1
    );
}

#[laravel::test]
async fn ac_shared_08_a_disabled_localization_is_synced_too() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.helloOxleaf"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables helloOxleaf on demo-nl");

    unfeature(&app).await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_enable",
            json!({ "leaf": id("leaf.helloOxleaf"), "site": "demo-nl" }),
        )
        .await
        .expect("paula enables helloOxleaf on demo-nl again");

    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    let update_entry = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|entry| entry["action"] == "UpdateLeaf")
        .expect("the entry of the UpdateLeaf")
        .clone();
    assert_eq!(page["items"][0]["code"], "enabled_on_site");
    assert_eq!(
        update_entry["details"]["synced_sites"],
        json!(["demo-nl"]),
        "{update_entry:#}"
    );
    assert_eq!(
        get(&app, "leaf.helloOxleaf", "demo-nl").await["fields"]["featured"],
        false
    );
}

#[laravel::test]
async fn ac_shared_09_an_absent_localization_gets_no_document() {
    let app = TestApp::fixture(Fixture::Ux).await;

    save(
        &app,
        "ada",
        "leaf.releaseNotes",
        "demo-en",
        json!({ "featured": true }),
    )
    .await
    .expect("ada saves featured on releaseNotes");

    let newest = newest_entry(&app).await;
    assert_eq!(newest["details"]["synced_sites"], json!([]), "{newest:#}");
    let detail = get(&app, "leaf.releaseNotes", "demo-en").await;
    let nl = detail["localizations"]
        .as_array()
        .expect("localizations")
        .iter()
        .find(|entry| entry["site"] == "demo-nl")
        .expect("an entry for demo-nl")
        .clone();
    assert_eq!(nl["state"], "absent", "{nl:#}");
}

#[laravel::test]
async fn ac_shared_10_the_synced_site_gets_a_revision_updated_by_the_same_actor() {
    let app = TestApp::fixture(Fixture::Ux).await;
    unfeature(&app).await;

    let items = revision_list(&app, "ada", "leaf.helloOxleaf", "demo-nl").await;

    assert_eq!(items.len(), 3, "{items:#?}");
    let newest = &items[0];
    assert_eq!(newest["number"], 3, "{newest:#}");
    assert_eq!(newest["event"], "updated", "{newest:#}");
    assert_eq!(newest["actor"]["user"], id("user.ada"), "{newest:#}");
    assert_eq!(newest["source"], "admin", "{newest:#}");
}

#[laravel::test]
async fn ac_shared_11_one_write_one_audit_entry_and_one_event() {
    let app = TestApp::fixture(Fixture::Ux).await;
    unfeature(&app).await;

    let writes = app.write_log();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].action, "UpdateLeaf");
    assert_eq!(writes[0].site.as_deref(), Some("demo-en"));
    assert_eq!(audit_count(&app).await, 11);
    let newest = newest_entry(&app).await;
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(newest["site"], "demo-en", "{newest:#}");
    assert_eq!(
        newest["details"]["synced_sites"],
        json!(["demo-nl"]),
        "{newest:#}"
    );
    let events = events_named(&app, "LeafUpdated");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(app.events().len(), 1);
    assert_eq!(events[0]["site"], "demo-en");
    assert_eq!(events[0]["synced_sites"], json!(["demo-nl"]));
}

#[laravel::test]
async fn ac_shared_12_a_restore_syncs_the_shared_value_back() {
    let app = TestApp::fixture(Fixture::Ux).await;
    unfeature(&app).await;
    let base = version(&app, "leaf.helloOxleaf", "demo-en").await;

    app.as_user("ada")
        .dispatch_json(
            "revision_restore",
            json!({
                "leaf": id("leaf.helloOxleaf"), "site": "demo-en",
                "base_version": base.get(), "revision": 3,
            }),
        )
        .await
        .expect("ada restores revision 3");

    for site in ["demo-en", "demo-nl"] {
        assert_eq!(
            get(&app, "leaf.helloOxleaf", site).await["fields"]["featured"],
            true,
            "{site}"
        );
    }
}

#[laravel::test]
async fn ac_shared_13_a_shared_field_of_a_data_leaf_is_synced() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl_before = get(&app, "leaf.settings", "demo-nl").await;

    save(
        &app,
        "ada",
        "leaf.settings",
        "demo-en",
        json!({ "contact_email": "info@oxleaf.test" }),
    )
    .await
    .expect("ada saves the contact email");

    let nl = get(&app, "leaf.settings", "demo-nl").await;
    assert_eq!(nl["fields"]["contact_email"], "info@oxleaf.test", "{nl:#}");
    assert_eq!(nl["fields"]["site_name"], nl_before["fields"]["site_name"]);
    assert_eq!(nl["status"], "changed", "{nl:#}");
}

#[laravel::test]
async fn ac_shared_14_an_editor_of_the_synced_site_holding_the_old_version_is_stale() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = app
        .as_user("tess")
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.helloOxleaf"), "site": "demo-nl" }),
        )
        .await
        .expect("tess reads helloOxleaf on demo-nl")["version"]
        .as_u64()
        .expect("a version");

    unfeature(&app).await;
    let error = app
        .as_user("tess")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": id("leaf.helloOxleaf"), "site": "demo-nl", "base_version": v,
                "fields": { "title": "Hallo!" },
            }),
        )
        .await
        .expect_err("the synced write came first");

    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    match &error.data {
        ErrorData::StaleVersion {
            current_version, ..
        } => assert_eq!(current_version.get(), v + 1),
        other => panic!("not a stale_version payload: {other:?}"),
    }
}

#[laravel::test]
async fn ac_shared_15_changed_shared_paths_lists_the_changed_shared_paths_in_schema_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let schema = app.resolve::<SchemaDescription>();
    let before = get(&app, "leaf.helloOxleaf", "demo-en").await["fields"]
        .as_object()
        .expect("fields")
        .clone();
    let mut after = before.clone();
    after.insert("title".to_owned(), json!("New"));
    after.insert("featured".to_owned(), json!(false));
    after.insert("published_at".to_owned(), json!("2026-12-03T09:15:00Z"));

    let paths = changed_shared_paths(&schema, "article", &before, &after);

    let paths: Vec<&str> = paths.iter().map(|path| path.as_str()).collect();
    assert_eq!(paths, ["published_at", "featured"]);
}

#[laravel::test]
async fn ac_shared_16_the_agent_changes_a_shared_value_through_leaf_update() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;

    let response = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            v,
            json!({ "featured": false }),
        ),
    )
    .await;

    assert_eq!(
        result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    assert_eq!(
        get(&app, "leaf.helloOxleaf", "demo-nl").await["fields"]["featured"],
        false
    );
    let newest = newest_entry(&app).await;
    assert_eq!(newest["actor"]["kind"], "token", "{newest:#}");
    assert_eq!(
        newest["actor"]["token"],
        id("token.contentAgent"),
        "{newest:#}"
    );
    assert_eq!(newest["source"], "mcp", "{newest:#}");
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(
        newest["details"]["synced_sites"],
        json!(["demo-nl"]),
        "{newest:#}"
    );
    let writes = app.write_log();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].source, Source::Mcp);
}

#[laravel::test]
async fn an_autosave_run_joins_its_revision_on_the_synced_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = "6f1c1f0e-3a55-4f0b-8b1d-0d4b7c2a9e11";
    for featured in [false, true, false] {
        let base = version(&app, "leaf.helloOxleaf", "demo-en").await;
        app.as_user("ada")
            .dispatch_json(
                "leaf_update",
                json!({
                    "leaf": id("leaf.helloOxleaf"), "site": "demo-en", "base_version": base.get(),
                    "fields": { "featured": featured }, "autosave_run": run,
                }),
            )
            .await
            .expect("ada autosaves featured");
    }

    let nl = revision_list(&app, "ada", "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(nl.len(), 3, "one synced revision for the run: {nl:#?}");
    assert_eq!(nl[0]["detail"], json!({ "synced_from": "demo-en" }));
    let draft = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(draft["fields"]["featured"], false, "{draft:#}");
}

#[laravel::test]
async fn a_shared_change_that_fails_validation_writes_no_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl_before = get(&app, "leaf.helloOxleaf", "demo-nl").await;

    let error = save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "featured": false, "title": "x".repeat(10_000) }),
    )
    .await
    .expect_err("the title is too long");

    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    let nl = get(&app, "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(nl["version"], nl_before["version"]);
    assert_eq!(nl["fields"], nl_before["fields"]);
}
