//! TMODE: the test-mode endpoints.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. AC-TMODE-24 is a static
//! check (`tests/harness/checks/harness.checks.ts`).

use laravel::time::Timestamp;
use oxleaf::audit::{AuditList, AuditLog};
use oxleaf::testing::faults::Fault;
use oxleaf::testing::{FIXTURE_NOW, Fixture, TestApp, TestResponse};
use serde_json::{Value, json};

use crate::schemas::harness_mini;

fn at(text: &str) -> Timestamp {
    text.parse().expect("an RFC 3339 time")
}

/// A JSON request to a test-mode endpoint on the admin origin, as a test runner sends it: no
/// session, no `Origin` header.
async fn post(app: &TestApp, path: &str, body: Value) -> TestResponse {
    app.request("POST", path).json(body).send().await
}

/// The `error.kind` of a JSON error answer.
fn kind(response: &TestResponse) -> String {
    response.json()["error"]["kind"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// `oxleaf::auth::password_forgot` inside the app.
async fn password_forgot(app: &TestApp, email: &str) {
    let email = email.to_owned();
    app.scope(async move || oxleaf::auth::password_forgot(&email).await)
        .await
        .expect("password_forgot always succeeds");
}

async fn audit_total(app: &TestApp) -> u64 {
    app.resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page")
        .total
}

/// `ada` invites a new user: one audit entry, one mail, one write-log entry, one event.
async fn invite(app: &TestApp, email: &str) {
    app.as_user("ada")
        .dispatch_json(
            "user_invite",
            json!({
                "name": "New Person",
                "email": email,
                "assignments": [{ "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }],
            }),
        )
        .await
        .expect("ada invites");
}

#[laravel::test]
async fn ac_tmode_13_the_actions_endpoint_lists_the_save_and_not_the_reads() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let contact = json!({ "leaf": app.id("leaf.contact").to_string(), "site": "demo-en" });
    let eddie = app.as_user("eddie");
    let read = eddie
        .read_json("leaf_get", contact.clone())
        .await
        .expect("eddie reads contact");
    eddie
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": app.id("leaf.contact").to_string(),
                "site": "demo-en",
                "base_version": read["version"],
                "fields": { "title": "Contact Eddie" },
            }),
        )
        .await
        .expect("eddie saves contact");
    eddie
        .read_json("leaf_get", contact.clone())
        .await
        .expect("eddie reads contact again");
    eddie
        .read_json("presence_poll", contact)
        .await
        .expect("eddie polls the presence on contact");

    let response = app.request("GET", "/__oxleaf/test/actions").send().await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.json(),
        json!([{
            "action": "UpdateLeaf",
            "actor": { "kind": "user", "user": app.id("user.eddie").to_string() },
            "source": "admin",
            "leafId": app.id("leaf.contact").to_string(),
            "site": "demo-en",
            "at": "2026-12-01T12:00:00Z",
        }])
    );
}

#[laravel::test]
async fn ac_tmode_02_only_the_value_1_switches_test_mode_on() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_TEST_MODE", "true")
        .build()
        .await;

    let response = app.request("GET", "/__oxleaf/test/actions").send().await;

    assert_eq!(response.status, 404, "{}", response.text());
}

#[laravel::test]
async fn ac_tmode_03_on_another_host_the_path_is_a_site_path() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = app
        .request("GET", "/__oxleaf/test/actions")
        .host("brand-b.localhost:8000")
        .send()
        .await;

    assert_eq!(response.status, 404, "{}", response.text());
    let body: Option<Value> = serde_json::from_slice(&response.body).ok();
    assert!(
        !body.as_ref().is_some_and(Value::is_array),
        "{}",
        response.text()
    );
    // The same path on the admin origin is the endpoint.
    let admin = app.request("GET", "/__oxleaf/test/actions").send().await;
    assert_eq!(admin.status, 200);
    assert_eq!(admin.json(), json!([]));
}

#[laravel::test]
async fn ac_tmode_08_a_reset_without_a_snapshot_is_a_conflict() {
    let app = harness_mini::builder().build().await;

    let response = post(&app, "/__oxleaf/test/reset", json!({})).await;

    assert_eq!(response.status, 409, "{}", response.text());
    assert_eq!(response.json()["error"]["reason"], "no_fixture_snapshot");
    assert_eq!(kind(&response), "conflict");
}

#[laravel::test]
async fn ac_tmode_11_a_user_who_cannot_sign_in_gets_422_and_no_session() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for email in ["ivy@oxleaf.test", "dirk@oxleaf.test", "nobody@oxleaf.test"] {
        let response = post(&app, "/__oxleaf/test/login", json!({ "email": email })).await;

        assert_eq!(response.status, 422, "{email}: {}", response.text());
        assert_eq!(response.header("set-cookie"), None, "{email}");
        assert_eq!(
            response.json(),
            json!({ "error": { "kind": "validation_failed", "message": "user cannot sign in" } }),
            "{email}"
        );
    }
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
}

#[laravel::test]
async fn ac_tmode_12_the_sign_in_rate_limit_does_not_apply_to_the_test_login() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for attempt in 1..=6 {
        let response = post(
            &app,
            "/__oxleaf/test/login",
            json!({ "email": "eddie@oxleaf.test" }),
        )
        .await;

        assert_eq!(
            response.status,
            204,
            "attempt {attempt}: {}",
            response.text()
        );
        assert!(
            response
                .header("set-cookie")
                .is_some_and(|cookie| cookie.starts_with("oxleaf_session=")),
            "attempt {attempt}: {:?}",
            response.headers
        );
    }
    assert_eq!(app.database().count("oxleaf_sessions").await, 6);
}

#[laravel::test]
async fn ac_tmode_14_an_offset_clock_time_stamps_the_next_audit_entry_in_utc() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = post(
        &app,
        "/__oxleaf/test/clock",
        json!({ "now": "2026-12-08T10:00:01+01:00" }),
    )
    .await;
    app.as_user("ada")
        .dispatch_json("folder_create", json!({ "folder": "press" }))
        .await
        .expect("ada creates the folder press");

    assert_eq!(response.status, 204, "{}", response.text());
    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada holds audit.view");
    let newest = &page["items"][0];
    assert_eq!(newest["code"], "folder_created", "{newest:#}");
    assert_eq!(newest["at"], "2026-12-08T09:00:01Z");
}

#[laravel::test]
async fn ac_tmode_15_a_clock_value_that_is_no_time_is_a_400_and_moves_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for body in [json!({ "now": "tomorrow" }), json!({})] {
        let response = post(&app, "/__oxleaf/test/clock", body.clone()).await;

        assert_eq!(response.status, 400, "{body}: {}", response.text());
        assert_eq!(kind(&response), "invalid_input", "{body}");
    }
    assert_eq!(app.clock().now(), at(FIXTURE_NOW));
}

#[laravel::test]
async fn ac_tmode_17_the_mail_endpoint_lists_the_captured_reset_mail() {
    let app = TestApp::fixture(Fixture::Ux).await;
    password_forgot(&app, "eddie@oxleaf.test").await;

    let response = app.request("GET", "/__oxleaf/test/mail").send().await;

    assert_eq!(response.status, 200, "{}", response.text());
    let mails = response.json();
    let mails = mails.as_array().expect("an array");
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0]["to"], "eddie@oxleaf.test");
    assert_eq!(mails[0]["subject"], "Reset your Oxleaf password");
    let links = mails[0]["links"].as_array().expect("an array of links");
    assert_eq!(links.len(), 1, "{links:?}");
    assert!(
        links[0]
            .as_str()
            .is_some_and(|link| link.contains("/admin/reset-password/")),
        "{links:?}"
    );
}

#[laravel::test]
async fn ac_tmode_18_a_fault_is_taken_count_times() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = post(
        &app,
        "/__oxleaf/test/faults",
        json!({ "target": "panel.load", "status": 500, "count": 2 }),
    )
    .await;

    assert_eq!(response.status, 204, "{}", response.text());
    for _ in 0..2 {
        assert_eq!(
            app.faults()
                .take("panel.load")
                .and_then(|fault| fault.status),
            Some(500)
        );
    }
    assert_eq!(app.faults().take("panel.load"), None);
    assert_eq!(app.faults().take("leaf.load"), None);
}

#[laravel::test]
async fn ac_tmode_19_each_fault_that_breaks_a_rule_answers_400_and_registers_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let bodies = [
        json!({ "target": "nope", "status": 500 }),
        json!({ "target": "panel.load" }),
        json!({ "target": "panel.load", "status": 200 }),
        json!({ "target": "panel.load", "delayMs": 60001 }),
        json!({ "target": "search", "validationError": { "field": "title", "key": "validation.maxLength" } }),
        json!({ "target": "leaf.save", "status": 500, "validationError": { "field": "title", "key": "validation.maxLength" } }),
    ];

    for body in bodies {
        let response = post(&app, "/__oxleaf/test/faults", body.clone()).await;
        assert_eq!(response.status, 400, "{body}: {}", response.text());
    }

    for target in ["panel.load", "search", "leaf.save"] {
        assert_eq!(app.faults().take(target), None, "{target}");
    }
}

#[laravel::test]
async fn ac_tmode_20_a_new_fault_replaces_the_one_of_its_target() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let given = post(
        &app,
        "/__oxleaf/test/faults",
        json!({ "target": "panel.load", "status": 500 }),
    )
    .await;
    assert_eq!(given.status, 204, "{}", given.text());

    let response = post(
        &app,
        "/__oxleaf/test/faults",
        json!({ "target": "panel.load", "delayMs": 50 }),
    )
    .await;
    let fault = app.faults().take("panel.load");

    assert_eq!(response.status, 204, "{}", response.text());
    let fault = fault.expect("a fault");
    assert_eq!(fault.delay_ms, Some(50));
    assert_eq!(fault.status, None);
}

#[laravel::test]
async fn ac_tmode_21_delete_clears_every_fault() {
    let app = TestApp::fixture(Fixture::Ux).await;
    for body in [
        json!({ "target": "panel.load", "status": 500 }),
        json!({ "target": "leaf.save", "validationError": { "field": "title", "key": "validation.maxLength" } }),
    ] {
        let given = post(&app, "/__oxleaf/test/faults", body).await;
        assert_eq!(given.status, 204, "{}", given.text());
    }

    let response = app.request("DELETE", "/__oxleaf/test/faults").send().await;

    assert_eq!(response.status, 204, "{}", response.text());
    assert_eq!(app.faults().take("panel.load"), None);
    assert_eq!(app.faults().take("leaf.save"), None);
}

#[laravel::test]
async fn a_reset_restores_the_ux_seed_and_empties_what_test_mode_keeps() {
    let app = TestApp::fixture(Fixture::Ux).await;
    invite(&app, "new@oxleaf.test").await;
    post(
        &app,
        "/__oxleaf/test/login",
        json!({ "email": "eddie@oxleaf.test" }),
    )
    .await;
    password_forgot(&app, "paula@oxleaf.test").await;
    app.faults()
        .set(
            "panel.load",
            Fault {
                status: Some(500),
                ..Fault::default()
            },
            1,
        )
        .expect("a valid fault");
    app.clock().set(at("2027-01-01T00:00:00Z"));
    assert_eq!(audit_total(&app).await, 11);
    assert_eq!(app.mailbox().len(), 2);
    assert_eq!(app.write_log().len(), 1);
    assert_eq!(app.events().len(), 1);

    let response = post(&app, "/__oxleaf/test/reset", json!({})).await;

    assert_eq!(response.status, 204, "{}", response.text());
    assert!(response.body.is_empty());
    assert_eq!(audit_total(&app).await, 10);
    assert_eq!(app.database().count("oxleaf_users").await, 8);
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
    assert_eq!(app.database().count("oxleaf_throttles").await, 0);
    assert!(app.mailbox().is_empty());
    assert!(app.write_log().is_empty());
    assert!(app.events().is_empty());
    assert_eq!(app.faults().take("panel.load"), None);
    assert_eq!(app.clock().now(), at(FIXTURE_NOW));
    let mail = app.request("GET", "/__oxleaf/test/mail").send().await;
    assert_eq!(mail.json(), json!([]));

    // The counters are set back: the next audit entry has the sequence number 11 again.
    invite(&app, "new@oxleaf.test").await;
    let newest = app
        .resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page");
    assert_eq!(newest.total, 11);
    assert_eq!(newest.items[0].seq, 11);

    // A second reset restores the seed again.
    let again = post(&app, "/__oxleaf/test/reset", json!({})).await;
    assert_eq!(again.status, 204, "{}", again.text());
    assert_eq!(audit_total(&app).await, 10);
}

#[laravel::test]
async fn fixture_ids_answer_the_map_of_the_loaded_seed_or_an_empty_object() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = app
        .request("GET", "/__oxleaf/test/fixture-ids")
        .send()
        .await;

    assert_eq!(response.status, 200);
    assert_eq!(response.text(), oxleaf::testing::ux::fixture_ids_json());
    let committed: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/e2e/fixture-ids.json"
        ))
        .expect("the committed map"),
    )
    .expect("JSON");
    assert_eq!(response.json(), committed);
    assert_eq!(
        response.json()["leaf.about"],
        app.id("leaf.about").to_string()
    );

    let empty = harness_mini::builder().build().await;
    let response = empty
        .request("GET", "/__oxleaf/test/fixture-ids")
        .send()
        .await;
    assert_eq!(response.status, 200);
    assert_eq!(response.json(), json!({}));
}

#[laravel::test]
async fn the_scheduler_endpoint_runs_the_runner_at_the_app_clock() {
    let app = TestApp::fixture(Fixture::Ux).await;
    password_forgot(&app, "eddie@oxleaf.test").await;

    let early = post(&app, "/__oxleaf/test/scheduler/run", json!({})).await;
    assert_eq!(early.status, 200, "{}", early.text());
    assert_eq!(early.json(), json!([]));
    assert_eq!(app.database().count("oxleaf_password_resets").await, 1);

    let moved = post(
        &app,
        "/__oxleaf/test/clock",
        json!({ "now": "2026-12-02T14:00:01+01:00" }),
    )
    .await;
    assert_eq!(moved.status, 204, "{}", moved.text());
    assert_eq!(app.clock().now(), at("2026-12-02T13:00:01Z"));

    let late = app
        .request("POST", "/__oxleaf/test/scheduler/run")
        .send()
        .await;
    assert_eq!(late.status, 200, "{}", late.text());
    assert_eq!(late.json(), json!([]));
    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn the_framework_scheduler_runs_each_job_as_its_own_task_on_one_runner() {
    let app = TestApp::fixture(Fixture::Ux).await;
    password_forgot(&app, "eddie@oxleaf.test").await;
    app.clock().set(at("2026-12-02T13:00:01Z"));

    let listed = app.command(&["schedule:list", "--json"]).await;
    assert_eq!(listed.exit_code, 0, "{}", listed.stderr);
    let tasks: Value = serde_json::from_str(&listed.stdout).expect("the task list as JSON");
    let task = tasks
        .as_array()
        .and_then(|tasks| {
            tasks
                .iter()
                .find(|task| task["description"] == "oxleaf:auth.prune")
        })
        .unwrap_or_else(|| panic!("no task oxleaf:auth.prune in {tasks}"));
    // Minutes 0 to 2 of every hour (D-COST-02); 13:00:01 is in that window.
    assert_eq!(task["expression"], "0-2 * * * *");
    assert_eq!(task["on_one_server"], true);

    let ran = app.command(&["schedule:run"]).await;

    assert_eq!(ran.exit_code, 0, "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
}

#[laravel::test]
async fn the_actions_endpoint_lists_the_write_log_in_its_json_form() {
    let app = TestApp::fixture(Fixture::Ux).await;
    invite(&app, "new@oxleaf.test").await;

    let response = app.request("GET", "/__oxleaf/test/actions").send().await;

    assert_eq!(response.status, 200);
    let entries = response.json();
    assert_eq!(
        entries,
        json!([{
            "action": "InviteUser",
            "actor": { "kind": "user", "user": app.id("user.ada").to_string() },
            "source": "admin",
            "at": "2026-12-01T12:00:00Z",
        }])
    );
}

#[laravel::test]
async fn a_body_that_breaks_the_json_rule_is_a_400_and_changes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let cases: [(&str, &str, &[u8]); 5] = [
        ("/__oxleaf/test/clock", "application/json", b"{\"now\": "),
        (
            "/__oxleaf/test/clock",
            "application/json",
            b"[\"2027-01-01T00:00:00Z\"]",
        ),
        ("/__oxleaf/test/clock", "application/json", b"{\"now\": 5}"),
        (
            "/__oxleaf/test/login",
            "application/json",
            b"{\"email\": [\"ada@oxleaf.test\"]}",
        ),
        ("/__oxleaf/test/faults", "text/plain", b"target=panel.load"),
    ];
    for (path, content_type, body) in cases {
        let response = app
            .request("POST", path)
            .body(content_type, body.to_vec())
            .send()
            .await;

        assert_eq!(response.status, 400, "{path}: {}", response.text());
        assert_eq!(kind(&response), "invalid_input", "{path}");
        assert!(
            response.json()["error"]["message"].is_string(),
            "{path}: {}",
            response.text()
        );
    }
    assert_eq!(app.clock().now(), at(FIXTURE_NOW));
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
    assert_eq!(app.faults().take("panel.load"), None);
}

#[laravel::test]
async fn a_fault_that_breaks_a_rule_is_a_400_and_registers_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let bodies = [
        json!({ "target": "nope", "status": 500 }),
        json!({ "target": "panel.load" }),
        json!({ "target": "panel.load", "status": 200 }),
        json!({ "target": "panel.load", "status": 70000 }),
        json!({ "target": "panel.load", "delayMs": 60001 }),
        json!({ "target": "panel.load", "status": 500, "count": 0 }),
        json!({ "target": "panel.load", "status": 500, "count": -1 }),
        json!({ "target": "search", "validationError": { "field": "title", "key": "validation.maxLength" } }),
        json!({ "target": "leaf.save", "status": 500, "validationError": { "field": "title", "key": "validation.maxLength" } }),
        json!({ "target": "leaf.save", "validationError": { "field": "title" } }),
    ];
    for body in bodies {
        let response = post(&app, "/__oxleaf/test/faults", body.clone()).await;

        assert_eq!(response.status, 400, "{body}: {}", response.text());
        assert_eq!(kind(&response), "invalid_input", "{body}");
    }
    for target in ["panel.load", "search", "leaf.save"] {
        assert_eq!(app.faults().take(target), None, "{target}");
    }

    let save = post(
        &app,
        "/__oxleaf/test/faults",
        json!({ "target": "leaf.save", "validationError": { "field": "title", "key": "validation.maxLength", "args": { "max": 120 } } }),
    )
    .await;
    assert_eq!(save.status, 204, "{}", save.text());
    let fault = app.faults().take("leaf.save").expect("the save fault");
    let error = fault.validation_error.expect("a validation error");
    assert_eq!(
        (error.field.as_str(), error.key.as_str()),
        ("title", "validation.maxLength")
    );
    assert_eq!(Value::Object(error.args), json!({ "max": 120 }));
}

#[laravel::test]
async fn the_endpoints_exist_only_in_test_mode_and_only_on_the_admin_origin() {
    let off = harness_mini::builder()
        .env("OXLEAF_TEST_MODE", "0")
        .build()
        .await;
    for (method, path) in [
        ("POST", "/__oxleaf/test/reset"),
        ("POST", "/__oxleaf/test/login"),
        ("POST", "/__oxleaf/test/clock"),
        ("POST", "/__oxleaf/test/scheduler/run"),
        ("GET", "/__oxleaf/test/mail"),
        ("POST", "/__oxleaf/test/faults"),
        ("DELETE", "/__oxleaf/test/faults"),
        ("GET", "/__oxleaf/test/fixture-ids"),
    ] {
        let response = off.request(method, path).json(json!({})).send().await;
        assert_eq!(response.status, 404, "{method} {path}");
    }

    // On another host name the path is a site path, and the framework answers a `POST` there with
    // its 404 before the `web` group runs, cross-site or same-origin; the clock stays.
    let on = TestApp::fixture(Fixture::Ux).await;
    let response = on
        .request("POST", "/__oxleaf/test/clock")
        .host("brand-b.localhost:8000")
        .json(json!({ "now": "2027-01-01T00:00:00Z" }))
        .send()
        .await;
    assert_eq!(response.status, 404, "{}", response.text());
    let same_origin = on
        .request("POST", "/__oxleaf/test/clock")
        .host("brand-b.localhost:8000")
        .header("sec-fetch-site", "same-origin")
        .json(json!({ "now": "2027-01-01T00:00:00Z" }))
        .send()
        .await;
    assert_eq!(same_origin.status, 404, "{}", same_origin.text());
    assert_eq!(on.clock().now(), at(FIXTURE_NOW));
}

#[laravel::test]
async fn run_queue_runs_nothing_while_no_job_is_held() {
    let app = TestApp::fixture(Fixture::Ux).await;

    assert_eq!(app.run_queue().await, 0);
}

#[laravel::test]
async fn ac_tmode_16_the_scheduler_endpoint_runs_the_scheduled_publish_once_its_time_has_come() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let early = post(&app, "/__oxleaf/test/scheduler/run", json!({})).await;
    let moved = post(
        &app,
        "/__oxleaf/test/clock",
        json!({ "now": "2026-12-08T09:00:01Z" }),
    )
    .await;
    let due = post(&app, "/__oxleaf/test/scheduler/run", json!({})).await;
    let actions = app.request("GET", "/__oxleaf/test/actions").send().await;

    assert_eq!(early.status, 200, "{}", early.text());
    assert_eq!(early.json(), json!([]));
    assert_eq!(moved.status, 204, "{}", moved.text());
    assert_eq!(due.status, 200, "{}", due.text());
    let executed = due.json();
    let items = executed.as_array().expect("an array");
    assert_eq!(items.len(), 1, "{executed:#}");
    assert_eq!(items[0]["operation"], "PublishScheduled");
    assert_eq!(items[0]["leaf"], app.id("leaf.spring").to_string());
    assert_eq!(items[0]["site"], "demo-en");
    assert_eq!(items[0]["outcome"], "done");
    assert_eq!(actions.status, 200, "{}", actions.text());
    let entries = actions.json();
    let entries = entries.as_array().expect("an array");
    assert_eq!(entries.len(), 1, "{entries:#?}");
    assert_eq!(entries[0]["action"], "PublishScheduled");
    assert_eq!(entries[0]["source"], "scheduler");
}

#[laravel::test]
async fn ac_tmode_01_without_test_mode_every_endpoint_answers_404_and_changes_nothing() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_TEST_MODE", "0")
        .build()
        .await;
    // Outside test mode the app reads the system clock, which follows the framework clock. The UX
    // fixture's content is as of its now; at the real date its schedules may be due, and every
    // request runs the catch-up (editorial-access.md 6.6), which would execute them. The
    // framework clock stands at the fixture's now, so what changed could only be an endpoint's.
    app.app().travel_to(at(FIXTURE_NOW));
    let requests = [
        ("POST", "/__oxleaf/test/reset", json!({})),
        (
            "POST",
            "/__oxleaf/test/login",
            json!({ "email": "ada@oxleaf.test" }),
        ),
        ("GET", "/__oxleaf/test/actions", Value::Null),
        (
            "POST",
            "/__oxleaf/test/clock",
            json!({ "now": "2027-01-01T00:00:00Z" }),
        ),
        ("POST", "/__oxleaf/test/scheduler/run", json!({})),
        ("GET", "/__oxleaf/test/mail", Value::Null),
        (
            "POST",
            "/__oxleaf/test/faults",
            json!({ "target": "panel.load", "status": 500 }),
        ),
        ("DELETE", "/__oxleaf/test/faults", Value::Null),
        ("GET", "/__oxleaf/test/fixture-ids", Value::Null),
    ];

    for (method, path, body) in requests {
        let request = app.request(method, path);
        let response = if body.is_null() {
            request.send().await
        } else {
            request.json(body).send().await
        };
        assert_eq!(response.status, 404, "{method} {path}: {}", response.text());
    }
    let audit = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    assert_eq!(
        audit["items"].as_array().map(Vec::len),
        Some(10),
        "{audit:#}"
    );
}

/// `leaf_get` for `leaf.contact` (`demo-en`) as `ada`.
async fn contact_detail(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": app.id("leaf.contact").to_string(), "site": "demo-en" }),
        )
        .await
        .expect("ada reads contact")
}

/// The folder paths `folder_list` returns to `ada`.
async fn folder_paths(app: &TestApp) -> Vec<String> {
    let list = app
        .as_user("ada")
        .read_json("folder_list", json!({}))
        .await
        .expect("ada lists the folders");
    list["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {list}"))
        .iter()
        .map(|item| {
            item["path"]
                .as_str()
                .unwrap_or_else(|| panic!("no path: {item}"))
                .to_owned()
        })
        .collect()
}

/// `ada` creates the folder `press`.
async fn create_press(app: &TestApp) {
    app.as_user("ada")
        .dispatch_json("folder_create", json!({ "folder": "press" }))
        .await
        .expect("ada creates the folder press");
}

/// The audit entries as `ada` reads them, newest first.
async fn audit_page(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log")
}

/// The steps of AC-TMODE-04 up to the reset: a save by `eddie`, a folder by `ada`, a fault, a
/// moved clock and a password reset mail; returns the seed version of `leaf.contact` (`demo-en`).
async fn change_then_reset(app: &TestApp) -> (Value, TestResponse) {
    let before = contact_detail(app).await;
    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": app.id("leaf.contact").to_string(),
                "site": "demo-en",
                "base_version": before["version"],
                "fields": { "title": "Contact Eddie" },
            }),
        )
        .await
        .expect("eddie saves contact");
    create_press(app).await;
    app.faults()
        .set(
            "panel.load",
            Fault {
                status: Some(500),
                ..Fault::default()
            },
            1,
        )
        .expect("a valid fault");
    app.clock().set(at("2027-01-01T00:00:00Z"));
    password_forgot(app, "eddie@oxleaf.test").await;
    assert_eq!(
        contact_detail(app).await["fields"]["title"],
        "Contact Eddie"
    );
    assert!(folder_paths(app).await.contains(&"press".to_owned()));
    assert_eq!(app.mailbox().len(), 1);

    let response = post(app, "/__oxleaf/test/reset", json!({})).await;
    (before["version"].clone(), response)
}

#[laravel::test]
async fn ac_tmode_04_a_reset_restores_the_seed_and_empties_what_test_mode_keeps() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let (seed_version, response) = change_then_reset(&app).await;

    assert_eq!(response.status, 204, "{}", response.text());
    let contact = contact_detail(&app).await;
    assert_eq!(contact["fields"]["title"], "Contact");
    assert_eq!(contact["version"], seed_version);
    let folders = folder_paths(&app).await;
    assert!(!folders.contains(&"press".to_owned()), "{folders:?}");
    let actions = app.request("GET", "/__oxleaf/test/actions").send().await;
    assert_eq!(actions.json(), json!([]));
    let mail = app.request("GET", "/__oxleaf/test/mail").send().await;
    assert_eq!(mail.json(), json!([]));
    assert_eq!(app.faults().take("panel.load"), None);
    assert_eq!(app.clock().now(), at(FIXTURE_NOW));
    let audit = audit_page(&app).await;
    assert_eq!(
        audit["items"].as_array().map(Vec::len),
        Some(10),
        "{audit:#}"
    );
    assert_eq!(audit["total"], 10, "{audit:#}");
}

#[laravel::test]
async fn ac_tmode_05_after_a_reset_the_next_audit_entry_is_number_11() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let (_, response) = change_then_reset(&app).await;
    assert_eq!(response.status, 204, "{}", response.text());

    create_press(&app).await;

    let audit = audit_page(&app).await;
    assert_eq!(audit["items"][0]["seq"], 11, "{audit:#}");
    assert_eq!(audit["items"][0]["code"], "folder_created", "{audit:#}");
}

/// Every file under a directory: its path relative to the directory and its size.
fn files_of(root: &std::path::Path) -> std::collections::BTreeMap<String, u64> {
    let mut files = std::collections::BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("a readable directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .expect("below the root")
                    .to_string_lossy()
                    .into_owned();
                files.insert(relative, std::fs::metadata(&path).expect("metadata").len());
            }
        }
    }
    files
}

#[laravel::test]
async fn ac_tmode_07_a_reset_restores_the_asset_library_and_its_disk() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let built = files_of(app.asset_root());
    let photo = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ux/assets/images/team/ada.jpg"),
    )
    .expect("a fixture photo");
    app.seed()
        .asset(
            "asset.tmodeUpload",
            "images/upload.jpg",
            &photo,
            (50, 50),
            &[],
            oxleaf::testing::seed::By::User("user.ada"),
        )
        .await;
    app.as_user("ada")
        .dispatch_json(
            "asset_delete",
            json!({ "asset": app.id("asset.office").to_string() }),
        )
        .await
        .expect("ada moves the office to the trash");
    let listed = app
        .as_user("ada")
        .read_json("asset_list", json!({}))
        .await
        .expect("asset_list");
    assert_eq!(
        listed["total"], 5,
        "the upload and the trash change the library: {listed:#}"
    );
    assert_ne!(files_of(app.asset_root()), built);

    let response = post(&app, "/__oxleaf/test/reset", json!({})).await;

    assert_eq!(response.status, 204, "{}", response.text());
    let listed = app
        .as_user("ada")
        .read_json("asset_list", json!({}))
        .await
        .expect("asset_list");
    assert_eq!(listed["total"], 5, "{listed:#}");
    let ids: Vec<&Value> = listed["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| &item["id"])
        .collect();
    assert!(!ids.contains(&&json!(app.id("asset.tmodeUpload").to_string())));
    app.as_user("ada")
        .read_json(
            "asset_get",
            json!({ "asset": app.id("asset.office").to_string() }),
        )
        .await
        .expect("the office is back in the library");
    assert_eq!(files_of(app.asset_root()), built);
}

#[laravel::test]
async fn ac_tmode_23_the_fixture_ids_endpoint_answers_the_committed_map() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let response = app
        .request("GET", "/__oxleaf/test/fixture-ids")
        .send()
        .await;

    assert_eq!(response.status, 200, "{}", response.text());
    let committed: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/e2e/fixture-ids.json"
        ))
        .expect("the committed map"),
    )
    .expect("JSON");
    assert_eq!(response.json(), committed);
    assert_eq!(
        response.json()["leaf.about"],
        app.id("leaf.about").to_string()
    );
}

/// The `oxleaf_session` cookie that `POST /__oxleaf/test/login` sets.
async fn test_login(app: &TestApp, email: &str) -> (TestResponse, String) {
    let response = post(app, "/__oxleaf/test/login", json!({ "email": email })).await;
    let cookie = response
        .header("set-cookie")
        .and_then(|value| value.split(';').next())
        .unwrap_or_default()
        .to_owned();
    (response, cookie)
}

/// `session_get` through the admin transport with a session cookie.
async fn session_get(app: &TestApp, cookie: &str) -> TestResponse {
    app.request("POST", "/admin/api/reads/session_get")
        .header("cookie", cookie)
        .header("origin", "http://localhost:8000")
        .json(json!({}))
        .send()
        .await
}

#[laravel::test]
async fn ac_tmode_06_a_reset_ends_the_sessions() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let (_, cookie) = test_login(&app, "ada@oxleaf.test").await;
    assert_eq!(session_get(&app, &cookie).await.status, 200);

    let reset = post(&app, "/__oxleaf/test/reset", json!({})).await;
    assert_eq!(reset.status, 204, "{}", reset.text());
    let after = session_get(&app, &cookie).await;

    assert_eq!(after.status, 401, "{}", after.text());
}

#[laravel::test]
async fn ac_tmode_10_the_test_login_cookie_signs_in_on_the_admin_transport() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let (login, cookie) = test_login(&app, " EDDIE@oxleaf.test ").await;
    let session = session_get(&app, &cookie).await;

    assert_eq!(login.status, 204, "{}", login.text());
    assert!(cookie.starts_with("oxleaf_session="), "{cookie}");
    assert_eq!(session.status, 200, "{}", session.text());
    assert_eq!(session.json()["data"]["user"]["name"], "Eddie Editor");
}

#[laravel::test]
async fn ac_tmode_22_a_validation_fault_rejects_one_save_through_the_transport() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults()
        .set("leaf.save", crate::adata::max_length_fault(), 1)
        .expect("a fault");
    let doc = crate::admin_support::leaf(&app, "leaf.helloOxleaf", "demo-en").await;
    let input = json!({
        "leaf": app.id("leaf.helloOxleaf").to_string(),
        "site": "demo-en",
        "base_version": doc["version"],
        "fields": doc["fields"],
    });

    let first = crate::admin_support::post(
        &app,
        Some("ada"),
        "/admin/api/actions/leaf_update",
        input.clone(),
    )
    .await;
    crate::adata::assert_max_length_problem(&first);
    assert_eq!(
        crate::admin_support::leaf(&app, "leaf.helloOxleaf", "demo-en").await["version"],
        doc["version"]
    );
    let second =
        crate::admin_support::post(&app, Some("ada"), "/admin/api/actions/leaf_update", input)
            .await;

    assert_eq!(second.status, 200, "{}", second.text());
}
