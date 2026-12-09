//! CONC: concurrency without locks. Every write of a working draft carries the version it was
//! based on; a write based on another version than the stored one is refused with what an editor
//! or an agent needs to read again and retry, on every channel, and of two writes based on the
//! same version exactly one succeeds. Presence (`presence_poll`) records a user who has a leaf open
//! and lists the others, and never blocks a write.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The check through the CLI
//! runs the `starter` binary through `TestApp::bin` on the test's database, which the gate `build`
//! builds; the check through MCP posts to `/mcp` with the fixture's agent token. The presence tests
//! without an AC ID check what the presence ACs stand on: the stored row, the order of `present`,
//! a leaf in the trash, a localization without a document, the job `auth.prune` and the reset of
//! test mode. Every test runs on both databases.

use std::time::Duration;

use laravel::time::Timestamp;
use oxleaf::action::ErrorData;
use oxleaf::editorial::UpdateLeaf;
use oxleaf::id::LeafId;
use oxleaf::storage::Version;
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::cli::{leaf_update_args, one_json_line, starter};
use crate::mcp::{agent_version, call_tool, result, structured, tool_error, update_arguments};
use crate::revision::revision_count;

/// The UUID string of a symbolic name of the UX fixture.
fn id(name: &str) -> String {
    fixture_id(name).to_string()
}

/// What `user` reads with `leaf_get` for a leaf of the UX fixture on a site.
async fn leaf_get(app: &TestApp, user: &str, name: &str, site: &str) -> Value {
    app.as_user(user)
        .read_json("leaf_get", json!({ "leaf": id(name), "site": site }))
        .await
        .unwrap_or_else(|error| panic!("{user} reads {name} on {site}: {error}"))
}

/// The working draft's version that `user` reads with `leaf_get`.
async fn version(app: &TestApp, user: &str, name: &str, site: &str) -> Version {
    let detail = leaf_get(app, user, name, site).await;
    Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1")
}

/// `UpdateLeaf` of a leaf of the UX fixture on a site with `fields`, based on `base`.
fn update(name: &str, site: &str, base: Version, fields: Value) -> UpdateLeaf {
    let leaf: LeafId = id(name).parse().expect("a leaf id");
    UpdateLeaf {
        leaf,
        site: oxleaf::action::Handle::new(site).expect("a handle"),
        base_version: base,
        fields: Some(fields.as_object().expect("an object").clone()),
        slug: None,
        autosave_run: None,
    }
}

/// The JSON form of a `StaleVersion` error: its `error` object.
fn stale(error: &Error) -> Value {
    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    error.to_json()["error"].clone()
}

#[laravel::test]
async fn ac_conc_01_a_save_based_on_an_older_version_gets_the_current_state_back() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let read = version(&app, "paula", "leaf.services", "demo-en").await;
    app.as_user("eddie")
        .dispatch(update(
            "leaf.services",
            "demo-en",
            read,
            json!({ "title": "Services 2" }),
        ))
        .await
        .expect("eddie saves first");

    let error = app
        .as_user("paula")
        .dispatch(update(
            "leaf.services",
            "demo-en",
            read,
            json!({ "title": "Paula title" }),
        ))
        .await
        .expect_err("paula's version is stale");

    let error = stale(&error);
    assert_eq!(error["current_version"], read.get() + 1, "{error:#}");
    assert_eq!(error["actor"]["name"], "Eddie Editor");
    assert_eq!(error["at"], "2026-12-01T12:00:00Z");
    let draft = leaf_get(&app, "ada", "leaf.services", "demo-en").await;
    assert_eq!(draft["fields"]["title"], "Services 2", "{draft:#}");
    assert_eq!(revision_count(&app, "leaf.services", "demo-en").await, 4);
}

#[laravel::test]
async fn ac_conc_02_a_stale_leaf_update_over_mcp_carries_the_version_to_retry_with() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let read = agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;
    app.as_user("eddie")
        .dispatch(update(
            "leaf.helloOxleaf",
            "demo-en",
            Version::new(read).expect("a version"),
            json!({ "title": "Hello again" }),
        ))
        .await
        .expect("eddie saves first");
    let agent_edit = |base: u64| {
        update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            base,
            json!({ "summary": "Agent edit" }),
        )
    };

    let refused = call_tool(&app, FIXTURE_AGENT_TOKEN, "leaf_update", agent_edit(read)).await;

    let error = tool_error(&refused);
    assert_eq!(error["kind"], "stale_version", "{error:#}");
    let current = error["current_version"]
        .as_u64()
        .unwrap_or_else(|| panic!("a current_version: {error:#}"));
    assert_eq!(current, read + 1);
    let retried = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        agent_edit(current),
    )
    .await;
    assert_eq!(result(&retried)["isError"], false, "{:#}", retried.message);
    assert_eq!(structured(&retried)["version"], current + 1);
}

#[laravel::test]
async fn ac_conc_03_a_stale_leaf_update_through_the_cli_exits_6_and_keeps_the_other_value() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let read = version(&app, "ada", "leaf.contact", "demo-en").await;
    app.as_user("eddie")
        .dispatch(update(
            "leaf.contact",
            "demo-en",
            read,
            json!({ "title": "By Eddie" }),
        ))
        .await
        .expect("eddie saves first");
    let args = leaf_update_args(
        &app,
        Some("ada@oxleaf.test"),
        "leaf.contact",
        "demo-en",
        read.get(),
        r#"{"title":"By Ada"}"#,
    );

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 6, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "stale_version", "{error:#}");
    assert_eq!(error["error"]["current_version"], read.get() + 1);
    let draft = leaf_get(&app, "ada", "leaf.contact", "demo-en").await;
    assert_eq!(draft["fields"]["title"], "By Eddie", "{draft:#}");
}

#[laravel::test]
async fn ac_conc_04_a_leaf_update_without_base_version_is_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = version(&app, "ada", "leaf.contact", "demo-en").await;

    let error = app
        .as_user("ada")
        .dispatch_json(
            "leaf_update",
            json!({ "leaf": id("leaf.contact"), "site": "demo-en", "fields": { "title": "X" } }),
        )
        .await
        .expect_err("base_version is required");

    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    let issues = error.to_json()["error"]["issues"].clone();
    let issues = issues.as_array().expect("issues");
    assert!(
        issues
            .iter()
            .any(|issue| issue["pointer"] == "/base_version" && issue["code"] == "missing"),
        "{issues:#?}"
    );
    assert_eq!(
        version(&app, "ada", "leaf.contact", "demo-en").await,
        before
    );
}

#[laravel::test]
async fn ac_conc_05_of_two_concurrent_saves_on_one_version_exactly_one_succeeds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = version(&app, "ada", "leaf.contact", "demo-en").await;
    let paula = app.as_user("paula");
    let eddie = app.as_user("eddie");

    let (first, second) = tokio::join!(
        paula.dispatch(update(
            "leaf.contact",
            "demo-en",
            base,
            json!({ "title": "By Paula" })
        )),
        eddie.dispatch(update(
            "leaf.contact",
            "demo-en",
            base,
            json!({ "title": "By Eddie" })
        ))
    );

    let (succeeded, failed): (Vec<_>, Vec<_>) =
        [first, second].into_iter().partition(Result::is_ok);
    assert_eq!(succeeded.len(), 1, "{succeeded:?} {failed:?}");
    let error = failed
        .into_iter()
        .next()
        .and_then(Result::err)
        .expect("one failed");
    assert_eq!(stale(&error)["current_version"], base.get() + 1);
    assert_eq!(
        version(&app, "ada", "leaf.contact", "demo-en").await.get(),
        base.get() + 1
    );
    assert_eq!(revision_count(&app, "leaf.contact", "demo-en").await, 2);
}

#[laravel::test]
async fn ac_conc_07_a_synced_write_makes_the_other_sites_version_stale() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let read = version(&app, "tess", "leaf.helloOxleaf", "demo-nl").await;
    let english = version(&app, "eddie", "leaf.helloOxleaf", "demo-en").await;
    app.as_user("eddie")
        .dispatch(update(
            "leaf.helloOxleaf",
            "demo-en",
            english,
            json!({ "featured": false }),
        ))
        .await
        .expect("eddie saves the shared field");

    let error = app
        .as_user("tess")
        .dispatch(update(
            "leaf.helloOxleaf",
            "demo-nl",
            read,
            json!({ "title": "Hallo" }),
        ))
        .await
        .expect_err("the synced write grew the Dutch version");

    let error = stale(&error);
    assert_eq!(error["actor"]["name"], "Eddie Editor", "{error:#}");
    assert_eq!(error["current_version"], read.get() + 1);
}

// Presence: who else has a leaf open.

/// What `user` gets from `presence_poll` for a leaf of the UX fixture on a site.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn try_poll(app: &TestApp, user: &str, name: &str, site: &str) -> Result<Value, Error> {
    app.as_user(user)
        .read_json("presence_poll", json!({ "leaf": id(name), "site": site }))
        .await
}

/// What `user` gets from `presence_poll` for a leaf of the UX fixture on a site; it must succeed.
async fn poll(app: &TestApp, user: &str, name: &str, site: &str) -> Value {
    try_poll(app, user, name, site)
        .await
        .unwrap_or_else(|error| panic!("{user} polls {name} on {site}: {error}"))
}

/// The names in `present` of an answer of `presence_poll`, in order.
fn present(answer: &Value) -> Vec<String> {
    answer["present"]
        .as_array()
        .unwrap_or_else(|| panic!("no present: {answer:#}"))
        .iter()
        .map(|user| user["name"].as_str().expect("a name").to_owned())
        .collect()
}

/// The audit count: the `total` that `ada` gets from `audit_list` without filters.
async fn audit_count(app: &TestApp) -> u64 {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log")["total"]
        .as_u64()
        .expect("a total")
}

/// The stored presence row of a user of the UX fixture for a leaf: `{ site, beat, observed }`, or
/// `None` without a row.
async fn presence_row(app: &TestApp, user: &str, name: &str) -> Option<Value> {
    let rows = app
        .database()
        .query(
            "SELECT site, beat, CAST(observed AS TEXT) AS observed FROM oxleaf_presence \
             WHERE user_id = $1 AND leaf_id = $2",
            &[json!(id(&format!("user.{user}"))), json!(id(name))],
        )
        .await;
    assert!(rows.len() <= 1, "{rows:?}");
    rows.into_iter().next().map(|row| {
        let observed: Value =
            serde_json::from_str(row["observed"].as_str().expect("JSON text")).expect("JSON");
        json!({ "site": row["site"], "beat": row["beat"], "observed": observed })
    })
}

/// The number of presence rows of a user of the UX fixture.
async fn presence_rows_of(app: &TestApp, user: &str) -> usize {
    app.database()
        .query(
            "SELECT leaf_id FROM oxleaf_presence WHERE user_id = $1",
            &[json!(id(&format!("user.{user}")))],
        )
        .await
        .len()
}

fn at(text: &str) -> Timestamp {
    text.parse().expect("an RFC 3339 time")
}

#[laravel::test]
async fn ac_conc_08_presence_is_not_a_lock() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "eddie", "leaf.services", "demo-en").await;
    assert!(presence_row(&app, "eddie", "leaf.services").await.is_some());
    let base = version(&app, "paula", "leaf.services", "demo-en").await;

    let saved = app
        .as_user("paula")
        .dispatch(update(
            "leaf.services",
            "demo-en",
            base,
            json!({ "title": "Services by Paula" }),
        ))
        .await
        .expect("eddie's presence does not block paula's save");

    assert_eq!(saved.version.get(), base.get() + 1);
    let draft = leaf_get(&app, "ada", "leaf.services", "demo-en").await;
    assert_eq!(draft["fields"]["title"], "Services by Paula");
}

#[laravel::test]
async fn ac_conc_10_two_users_on_one_leaf_see_each_other_and_never_themselves() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let paula_first = poll(&app, "paula", "leaf.services", "demo-en").await;
    let eddie_first = poll(&app, "eddie", "leaf.services", "demo-en").await;
    let paula_second = poll(&app, "paula", "leaf.services", "demo-en").await;
    let eddie_second = poll(&app, "eddie", "leaf.services", "demo-en").await;

    assert_eq!(
        paula_second["present"],
        json!([{ "user": id("user.eddie"), "name": "Eddie Editor", "site": "demo-en" }]),
        "{paula_second:#}"
    );
    assert_eq!(
        eddie_second["present"],
        json!([{ "user": id("user.paula"), "name": "Paula Publisher", "site": "demo-en" }]),
        "{eddie_second:#}"
    );
    for (caller, answer) in [
        ("Paula Publisher", &paula_first),
        ("Eddie Editor", &eddie_first),
        ("Paula Publisher", &paula_second),
        ("Eddie Editor", &eddie_second),
    ] {
        assert!(
            !present(answer).iter().any(|name| name == caller),
            "{caller}: {answer:#}"
        );
    }
}

#[laravel::test]
async fn ac_conc_11_present_lists_a_user_on_another_site_of_the_group_with_that_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "tess", "leaf.about", "demo-nl").await;

    let answer = poll(&app, "ada", "leaf.about", "demo-en").await;

    assert_eq!(
        answer["present"],
        json!([{ "user": id("user.tess"), "name": "Tess Translator", "site": "demo-nl" }]),
        "{answer:#}"
    );
}

#[laravel::test]
async fn ac_conc_12_a_user_who_stops_polling_is_gone_at_the_fourth_poll_after() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "eddie", "leaf.services", "demo-en").await;

    let mut answers = Vec::new();
    for _ in 0..4 {
        answers.push(present(
            &poll(&app, "paula", "leaf.services", "demo-en").await,
        ));
    }

    let eddie = vec!["Eddie Editor".to_owned()];
    assert_eq!(
        answers,
        [eddie.clone(), eddie.clone(), eddie, Vec::<String>::new()]
    );
}

#[laravel::test]
async fn ac_conc_13_three_poll_intervals_after_the_last_poll_a_user_is_not_present() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_ADMIN_POLL_INTERVAL_MS", "15000")
        .build()
        .await;
    assert_eq!(app.config().poll_interval_ms, 15_000);
    poll(&app, "eddie", "leaf.services", "demo-en").await;

    app.clock().advance(Duration::from_secs(45));
    let answer = poll(&app, "paula", "leaf.services", "demo-en").await;

    assert_eq!(answer["present"], json!([]), "{answer:#}");
}

#[laravel::test]
async fn ac_conc_14_a_poll_returns_the_version_last_writer_and_status_of_the_working_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let first = poll(&app, "paula", "leaf.services", "demo-en").await;
    let base = version(&app, "eddie", "leaf.services", "demo-en").await;
    assert_eq!(first["version"], base.get(), "{first:#}");
    app.as_user("eddie")
        .dispatch(update(
            "leaf.services",
            "demo-en",
            base,
            json!({ "title": "Services 2" }),
        ))
        .await
        .expect("eddie saves");

    let second = poll(&app, "paula", "leaf.services", "demo-en").await;

    assert_eq!(
        second["version"].as_u64(),
        first["version"].as_u64().map(|version| version + 1),
        "{second:#}"
    );
    assert_eq!(second["updated_by"]["name"], "Eddie Editor", "{second:#}");
    assert_eq!(second["updated_by"]["kind"], "user");
    assert_eq!(second["updated_at"], "2026-12-01T12:00:00Z");
    assert_eq!(second["status"], "changed");
    assert_eq!(second["trashed"], Value::Null);
}

#[laravel::test]
async fn ac_conc_16_a_token_gets_the_answer_and_is_never_recorded_or_listed() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let token = app
        .as_token("token.contentAgent")
        .read_json(
            "presence_poll",
            json!({ "leaf": id("leaf.helloOxleaf"), "site": "demo-en" }),
        )
        .await
        .expect("the token views the leaf");
    let first = poll(&app, "ada", "leaf.helloOxleaf", "demo-en").await;
    let second = poll(&app, "ada", "leaf.helloOxleaf", "demo-en").await;

    let expected = version(&app, "ada", "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(token["version"], expected.get(), "{token:#}");
    assert_eq!(first["present"], json!([]), "{first:#}");
    assert_eq!(second["present"], json!([]), "{second:#}");
    // Only ada's poll is stored; the token's owner has no row.
    assert_eq!(presence_rows_of(&app, "paula").await, 0);
    assert_eq!(app.database().count("oxleaf_presence").await, 1);
}

#[laravel::test]
async fn ac_conc_17_polls_write_no_write_log_entry_and_no_audit_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for _ in 0..3 {
        poll(&app, "paula", "leaf.services", "demo-en").await;
        poll(&app, "eddie", "leaf.services", "demo-en").await;
    }

    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert_eq!(audit_count(&app).await, 10);
    assert!(app.events().is_empty());
    // The polls were recorded: presence is state, not content.
    assert_eq!(app.database().count("oxleaf_presence").await, 2);
}

#[laravel::test]
async fn ac_conc_18_a_user_who_may_not_view_the_leaf_is_denied_and_not_recorded() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = try_poll(&app, "bob", "leaf.about", "demo-en")
        .await
        .expect_err("bob holds nothing on demo");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(presence_rows_of(&app, "bob").await, 0);
}

#[laravel::test]
async fn a_poll_stores_the_callers_beat_site_and_what_it_saw_of_the_others() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "paula", "leaf.about", "demo-en").await;
    poll(&app, "eddie", "leaf.about", "demo-en").await;
    poll(&app, "eddie", "leaf.about", "demo-en").await;
    poll(&app, "eddie", "leaf.about", "demo-nl").await;

    assert_eq!(
        presence_row(&app, "eddie", "leaf.about").await,
        Some(json!({
            "site": "demo-nl",
            "beat": 3,
            "observed": { id("user.paula"): { "beat": 1, "misses": 2 } },
        }))
    );
    assert_eq!(
        presence_row(&app, "paula", "leaf.about").await,
        Some(json!({ "site": "demo-en", "beat": 1, "observed": {} }))
    );
    // paula still sees eddie at his latest site.
    let answer = poll(&app, "paula", "leaf.about", "demo-en").await;
    assert_eq!(
        answer["present"],
        json!([{ "user": id("user.eddie"), "name": "Eddie Editor", "site": "demo-nl" }])
    );
}

#[laravel::test]
async fn present_is_ordered_by_name_and_then_by_email_key() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // paula takes eddie's name, so two users share it; they are polled in the reverse order of
    // their email keys, and of the names.
    app.as_user("paula")
        .dispatch(oxleaf::auth::UpdateAccount {
            name: Some("Eddie Editor".to_owned()),
            ..oxleaf::auth::UpdateAccount::default()
        })
        .await
        .expect("paula renames herself");
    poll(&app, "tess", "leaf.about", "demo-nl").await;
    poll(&app, "paula", "leaf.about", "demo-en").await;
    poll(&app, "eddie", "leaf.about", "demo-en").await;

    let answer = poll(&app, "ada", "leaf.about", "demo-en").await;

    let users: Vec<(String, String)> = answer["present"]
        .as_array()
        .expect("present")
        .iter()
        .map(|user| {
            (
                user["name"].as_str().expect("a name").to_owned(),
                user["user"].as_str().expect("a user").to_owned(),
            )
        })
        .collect();
    assert_eq!(
        users,
        [
            ("Eddie Editor".to_owned(), id("user.eddie")),
            ("Eddie Editor".to_owned(), id("user.paula")),
            ("Tess Translator".to_owned(), id("user.tess")),
        ]
    );
}

#[laravel::test]
async fn a_user_present_on_two_leaves_is_listed_only_for_the_polled_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "eddie", "leaf.about", "demo-en").await;
    poll(&app, "eddie", "leaf.services", "demo-en").await;

    let contact = poll(&app, "paula", "leaf.contact", "demo-en").await;
    let about = poll(&app, "paula", "leaf.about", "demo-en").await;

    assert_eq!(contact["present"], json!([]), "{contact:#}");
    assert_eq!(present(&about), ["Eddie Editor"], "{about:#}");
    assert_eq!(presence_rows_of(&app, "eddie").await, 2);
}

#[laravel::test]
async fn a_user_who_polled_less_than_three_intervals_ago_is_present() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_ADMIN_POLL_INTERVAL_MS", "15000")
        .build()
        .await;
    poll(&app, "eddie", "leaf.services", "demo-en").await;

    app.clock().advance(Duration::from_millis(44_999));
    let answer = poll(&app, "paula", "leaf.services", "demo-en").await;

    assert_eq!(present(&answer), ["Eddie Editor"], "{answer:#}");
}

#[laravel::test]
async fn a_poll_on_a_leaf_in_the_trash_records_nothing_and_says_who_trashed_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "eddie", "leaf.services", "demo-en").await;

    // Who trashed the leaf and when comes from its trash item.
    let answer = try_poll(&app, "ada", "leaf.oldPromo", "demo-en")
        .await
        .expect("leaf.oldPromo is in the trash");
    assert_eq!(
        answer,
        json!({
            "version": null,
            "status": null,
            "updated_at": null,
            "updated_by": null,
            "trashed": {
                "by": {
                    "kind": "user",
                    "user": fixture_id("user.paula").to_string(),
                    "name": "Paula Publisher",
                },
                "at": "2026-11-12T10:00:00Z",
            },
            "present": [],
        })
    );
    // The view check comes first: a user who may not view the leaf learns nothing of the trash.
    let denied = try_poll(&app, "bob", "leaf.oldPromo", "demo-en")
        .await
        .expect_err("bob holds nothing on demo");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(presence_rows_of(&app, "ada").await, 0);
    assert_eq!(app.database().count("oxleaf_presence").await, 1);
}

#[laravel::test]
async fn a_poll_on_a_localization_without_a_document_answers_null_and_disabled() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let answer = poll(&app, "ada", "leaf.team", "demo-nl").await;

    assert_eq!(
        answer,
        json!({
            "version": null,
            "status": "disabled",
            "updated_at": null,
            "updated_by": null,
            "trashed": null,
            "present": [],
        })
    );
    assert_eq!(
        presence_row(&app, "ada", "leaf.team").await,
        Some(json!({ "site": "demo-nl", "beat": 1, "observed": {} }))
    );
}

#[laravel::test]
async fn unknown_targets_are_not_found_and_write_no_row() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let site = app
        .as_user("ada")
        .read_json(
            "presence_poll",
            json!({ "leaf": id("leaf.about"), "site": "no-such-site" }),
        )
        .await
        .expect_err("an unknown site");
    let leaf = app
        .as_user("ada")
        .read_json(
            "presence_poll",
            json!({ "leaf": "00000000-0000-4000-8000-00000000abcd", "site": "demo-en" }),
        )
        .await
        .expect_err("an unknown leaf");
    let group = try_poll(&app, "ada", "leaf.about", "brand-b-en")
        .await
        .expect_err("a site of another group");

    for (error, resource) in [(site, "site"), (leaf, "leaf"), (group, "leaf")] {
        assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
        assert!(
            matches!(&error.data, ErrorData::NotFound { resource: r, .. } if r == resource),
            "{error:?}"
        );
    }
    assert_eq!(app.database().count("oxleaf_presence").await, 0);
}

#[laravel::test]
async fn auth_prune_removes_presence_rows_whose_last_poll_is_more_than_an_hour_ago() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "eddie", "leaf.about", "demo-en").await;
    app.clock().set(at("2026-12-01T12:30:00Z"));
    poll(&app, "paula", "leaf.about", "demo-en").await;

    app.clock().set(at("2026-12-01T13:00:00Z"));
    let executed = app.run_scheduler().await;
    assert!(executed.is_empty(), "{executed:?}");
    assert_eq!(
        app.database().count("oxleaf_presence").await,
        2,
        "eddie's poll is exactly an hour old"
    );

    app.clock().set(at("2026-12-01T13:00:00.001Z"));
    app.run_scheduler().await;
    assert!(presence_row(&app, "eddie", "leaf.about").await.is_none());
    assert!(presence_row(&app, "paula", "leaf.about").await.is_some());
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn the_reset_of_test_mode_leaves_no_presence_row() {
    let app = TestApp::fixture(Fixture::Ux).await;
    poll(&app, "eddie", "leaf.about", "demo-en").await;
    poll(&app, "paula", "leaf.services", "demo-en").await;
    assert_eq!(app.database().count("oxleaf_presence").await, 2);

    let response = app
        .request("POST", "/__oxleaf/test/reset")
        .json(json!({}))
        .send()
        .await;

    assert_eq!(response.status, 204, "{}", response.text());
    assert_eq!(app.database().count("oxleaf_presence").await, 0);
    // A poll after the reset starts again at beat 1.
    poll(&app, "eddie", "leaf.about", "demo-en").await;
    assert_eq!(
        presence_row(&app, "eddie", "leaf.about").await,
        Some(json!({ "site": "demo-en", "beat": 1, "observed": {} }))
    );
}

#[laravel::test]
async fn ac_conc_06_the_publishing_actions_and_a_restore_check_the_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let services = version(&app, "paula", "leaf.services", "demo-en").await;
    let winter = version(&app, "paula", "leaf.winterSale", "demo-en").await;
    let spring = version(&app, "paula", "leaf.spring", "demo-en").await;
    for (name, base) in [
        ("leaf.services", services),
        ("leaf.winterSale", winter),
        ("leaf.spring", spring),
    ] {
        app.as_user("eddie")
            .dispatch(update(
                name,
                "demo-en",
                base,
                json!({ "title": "By Eddie" }),
            ))
            .await
            .unwrap_or_else(|error| panic!("eddie saves {name}: {error}"));
    }
    let paula = app.as_user("paula");

    let errors = [
        paula
            .dispatch(crate::publish::publish(
                "leaf.services",
                "demo-en",
                services,
            ))
            .await
            .expect_err("stale"),
        paula
            .dispatch(crate::publish::unpublish(
                "leaf.winterSale",
                "demo-en",
                winter,
            ))
            .await
            .expect_err("stale"),
        paula
            .dispatch(crate::publish::schedule(
                "leaf.services",
                "demo-en",
                services,
                Some("2026-12-10T09:00:00Z"),
                None,
            ))
            .await
            .expect_err("stale"),
        paula
            .dispatch(crate::publish::unschedule("leaf.spring", "demo-en", spring))
            .await
            .expect_err("stale"),
        paula
            .dispatch(oxleaf::editorial::RestoreRevision {
                leaf: crate::publish::leaf("leaf.services"),
                site: oxleaf::action::Handle::new("demo-en").expect("a handle"),
                base_version: services,
                revision: 1,
            })
            .await
            .expect_err("stale"),
    ];

    for error in &errors {
        assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    }
    let mut statuses = Vec::new();
    for name in ["leaf.services", "leaf.winterSale", "leaf.spring"] {
        statuses.push(leaf_get(&app, "ada", name, "demo-en").await["status"].clone());
    }
    assert_eq!(statuses, ["changed", "changed", "scheduled"]);
}

#[laravel::test]
async fn ac_conc_09_a_stale_version_wins_over_a_publish_validation_problem() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let current = version(&app, "paula", "leaf.releaseNotes", "demo-en").await;
    let base = Version::new(current.get() + 5).expect("at least 1");

    let error = app
        .as_user("paula")
        .dispatch(crate::publish::publish(
            "leaf.releaseNotes",
            "demo-en",
            base,
        ))
        .await
        .expect_err("the version is stale");

    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
}

#[laravel::test]
async fn ac_conc_15_a_poll_on_a_leaf_in_the_trash_says_who_trashed_it_and_when() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("deleted");

    let answer = poll(&app, "ada", "leaf.spring", "demo-en").await;

    assert_eq!(
        answer["trashed"]["by"]["name"], "Paula Publisher",
        "{answer:#}"
    );
    assert_eq!(
        answer["trashed"]["at"], "2026-12-01T12:00:00Z",
        "{answer:#}"
    );
    assert_eq!(answer["version"], Value::Null);
    assert_eq!(answer["present"], json!([]));
}
