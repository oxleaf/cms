//! ACTION: the action layer: principals, the dispatcher, the error model, the input schemas, events
//! and the write log.
//!
//! The ACs that test the dispatcher use the schema `ActionLab` and its test action `TouchNote`.
//! AC-ACTION-18 is a static check (`tests/harness/checks/actions.checks.ts`) and AC-ACTION-01 a
//! compile-fail case (`tests/compile-fail/`). The tests without an AC ID check what the ACs stand
//! on: the pipeline's steps, its atomicity and cancellation, the registry, the decoding, events and
//! the write log. Every test runs on both databases.

use std::time::Duration;

use oxleaf::action::events::LeafUpdated;
use oxleaf::action::{
    ActionRegistry, Actor, ContentEvent, Dispatcher, ErrorData, Handle, Principal, ReadRegistry,
    Source, WriteLog,
};
use oxleaf::audit::{AuditEntry, AuditList, AuditLog};
use oxleaf::editorial::UpdateLeaf;
use oxleaf::storage::Version;
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{CapturedEvent, Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::cli::{leaf_update_args, one_json_line};
use crate::mcp::{call_tool, result, structured, tool_error, update_arguments};
use crate::schemas::action_lab::{
    self, LabClash, LabNoteJob, LateNote, LeafState, NoteTouched, ProbeNote, QueueNote, TouchMode,
    touch,
};
use crate::schemas::action_lab_ext::{self, Kit, RefundStamp, StampMode};

/// The number of audit entries `audit_list` returns to `lab-editor`, who holds `audit.view`.
async fn audit_total(app: &TestApp) -> u64 {
    app.as_user("lab-editor")
        .read_json("audit_list", json!({}))
        .await
        .expect("audit_list")["total"]
        .as_u64()
        .expect("a total")
}

/// The newest audit entry, through the audit log itself.
async fn newest(app: &TestApp) -> AuditEntry {
    app.resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page")
        .items
        .into_iter()
        .next()
        .expect("an entry")
}

/// The first issue of an `InvalidInput` error, as (pointer, code).
fn first_issue(error: &Error) -> (String, String) {
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    match &error.data {
        ErrorData::InvalidInput { issues } => {
            let issue = issues.first().expect("at least one issue");
            (issue.pointer.clone(), issue.code.clone())
        }
        other => panic!("not an invalid_input payload: {other:?}"),
    }
}

fn names(events: &[CapturedEvent]) -> Vec<&'static str> {
    events.iter().map(ContentEvent::name).collect()
}

/// Compiles `schema` with a JSON Schema 2020-12 validator; `Err` with the validator's message.
fn compile(name: &str, schema: &Value) -> Result<(), String> {
    let url = format!("urn:oxleaf:schema:{name}");
    let mut compiler = boon::Compiler::new();
    let mut schemas = boon::Schemas::new();
    compiler
        .add_resource(&url, schema.clone())
        .map_err(|error| error.to_string())?;
    compiler
        .compile(&url, &mut schemas)
        .map(|_| ())
        .map_err(|error| format!("{error:#}"))
}

/// The checks of AC-ACTION-27 on one input schema.
fn assert_input_schema(name: &str, schema: &Value) {
    assert_eq!(
        schema["$schema"], "https://json-schema.org/draft/2020-12/schema",
        "{name}"
    );
    assert_eq!(schema["type"], "object", "{name}");
    assert_eq!(schema["additionalProperties"], false, "{name}");
    assert_eq!(schema["title"], name, "{name}");
    if let Err(error) = compile(name, schema) {
        panic!("the input schema of {name} does not compile: {error}");
    }
}

#[laravel::test]
async fn ac_action_11_a_no_op_returns_the_version_and_records_nothing() {
    let app = action_lab::app().await;
    let v = action_lab::version(&app).await;
    let audit_before = audit_total(&app).await;
    let log_before = app.write_log().len();
    let events_before = app.events().len();

    let output = app
        .as_user("lab-editor")
        .dispatch(touch(TouchMode::Unchanged))
        .await
        .expect("a no-op is Ok");

    assert_eq!(output.version, v);
    assert_eq!(action_lab::version(&app).await, v);
    assert_eq!(audit_total(&app).await, audit_before);
    assert_eq!(app.events().len(), events_before, "no event was emitted");
    assert_eq!(app.write_log().len(), log_before);
}

#[laravel::test]
async fn ac_action_26_an_internal_error_says_only_internal_error() {
    let app = action_lab::app().await;

    let error = app
        .as_user("lab-editor")
        .dispatch(touch(TouchMode::FailAfterWrite))
        .await
        .expect_err("the action fails after its write");

    assert_eq!(error.kind, ErrorKind::Internal);
    assert_eq!(
        error.to_json(),
        json!({ "error": { "kind": "internal", "message": "Internal error." } })
    );
}

#[test]
fn ac_action_20_every_error_kind_has_its_wire_form_status_and_exit_code() {
    let rows = [
        (ErrorKind::InvalidInput, "invalid_input", 400, 2),
        (ErrorKind::Unauthenticated, "unauthenticated", 401, 3),
        (ErrorKind::PermissionDenied, "permission_denied", 403, 4),
        (ErrorKind::NotFound, "not_found", 404, 5),
        (ErrorKind::StaleVersion, "stale_version", 409, 6),
        (ErrorKind::InUse, "in_use", 409, 6),
        (ErrorKind::Conflict, "conflict", 409, 6),
        (ErrorKind::Trashed, "trashed", 410, 6),
        (ErrorKind::ValidationFailed, "validation_failed", 422, 7),
        (ErrorKind::NotAllowedHere, "not_allowed_here", 422, 7),
        (ErrorKind::RateLimited, "rate_limited", 429, 8),
        (ErrorKind::Unavailable, "unavailable", 503, 1),
        (ErrorKind::Internal, "internal", 500, 1),
    ];

    for (kind, wire, status, exit) in rows {
        assert_eq!(
            (kind.wire(), kind.http_status(), kind.exit_code()),
            (wire, status, exit),
            "{kind:?}"
        );
    }
}

#[laravel::test]
async fn ac_action_27_every_input_schema_is_a_draft_2020_12_object_that_compiles() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();
    let reads = app.resolve::<ReadRegistry>();

    // Reads exist, so the check below cannot pass on empty registries.
    assert!(!reads.all().is_empty());
    for entry in actions.all() {
        assert_input_schema(entry.meta.name, &entry.input_schema);
    }
    for entry in reads.all() {
        assert_input_schema(entry.meta.struct_name, &entry.input_schema);
    }
}

#[laravel::test]
async fn a_change_is_written_audited_emitted_and_recorded_once() {
    let app = action_lab::app().await;
    let v = action_lab::version(&app).await;

    let output: LeafState = app
        .as_user("lab-editor")
        .dispatch(touch(TouchMode::Ok))
        .await
        .expect("a change");

    let next = v.get() + 1;
    assert_eq!(output.version.get(), next);
    assert_eq!(output.leaf, action_lab::note());
    assert_eq!(output.site, "lab-en");
    assert_eq!(output.status, "draft");
    assert_eq!(action_lab::version(&app).await.get(), next);

    // Step 8: one audit entry with the actor's current names.
    assert_eq!(audit_total(&app).await, 1);
    let entry = serde_json::to_value(newest(&app).await).expect("serializes");
    let lab = fixture_id("user.lab").to_string();
    let note = action_lab::note().to_string();
    assert_eq!(entry["code"], "updated");
    assert_eq!(entry["action"], "TouchNote");
    assert_eq!(
        entry["actor"],
        json!({ "kind": "user", "user": lab, "name": "Lab Editor" })
    );
    assert_eq!(entry["source"], "admin");
    assert_eq!(entry["at"], "2026-12-01T12:00:00Z");
    assert_eq!(
        entry["target"],
        json!({ "kind": "leaf", "id": note, "label": "Note", "state": "exists" })
    );
    assert_eq!(entry["site"], "lab-en");
    assert_eq!(entry["site_group"], "lab");
    assert_eq!(entry["details"], json!({ "mode": "ok" }));

    // Step 10: one event, then one write log entry.
    let events = app.events();
    assert_eq!(names(&events), ["NoteTouched"]);
    assert_eq!(
        events[0].to_json(),
        json!({
            "event": "NoteTouched",
            "action": "TouchNote",
            "actor": { "kind": "user", "user": lab },
            "source": "admin",
            "at": "2026-12-01T12:00:00Z",
            "leaf": note,
            "site": "lab-en",
            "version": next
        })
    );
    let log = app.write_log();
    assert_eq!(log.len(), 1);
    assert_eq!(
        serde_json::to_value(&log[0]).expect("serializes"),
        json!({
            "action": "TouchNote",
            "actor": { "kind": "user", "user": lab },
            "source": "admin",
            "leafId": note,
            "site": "lab-en",
            "at": "2026-12-01T12:00:00Z"
        })
    );
}

#[laravel::test]
async fn a_failure_after_the_write_rolls_everything_back() {
    let app = action_lab::app().await;
    let v = action_lab::version(&app).await;

    let error = app
        .as_user("lab-editor")
        .dispatch(touch(TouchMode::FailAfterWrite))
        .await
        .expect_err("it fails");

    assert_eq!(error.kind, ErrorKind::Internal);
    assert_eq!(error.message, "Internal error.");
    assert_eq!(action_lab::version(&app).await, v);
    assert_eq!(audit_total(&app).await, 0);
    assert!(app.events().is_empty());
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn a_dispatch_dropped_before_its_commit_rolls_back() {
    let app = action_lab::app().await;
    let v = action_lab::version(&app).await;
    let editor = app.as_user("lab-editor");

    // `sleep` writes, then waits 2000 ms before it returns: the caller gives up after 200 ms.
    let dropped = tokio::time::timeout(
        Duration::from_millis(200),
        editor.dispatch(touch(TouchMode::Sleep)),
    )
    .await;

    assert!(dropped.is_err(), "the dispatch was still running");
    assert_eq!(action_lab::version(&app).await, v);
    assert_eq!(audit_total(&app).await, 0);
    assert!(app.events().is_empty());
    assert!(app.write_log().is_empty());
    // The transaction is gone: the next dispatch writes.
    editor
        .dispatch(touch(TouchMode::Ok))
        .await
        .expect("the next dispatch");
    assert_eq!(action_lab::version(&app).await.get(), v.get() + 1);
}

#[laravel::test]
async fn the_dynamic_path_decodes_and_runs_the_same_pipeline() {
    let app = action_lab::app().await;
    let editor = app.as_user("lab-editor");
    let note = action_lab::note().to_string();

    let output = editor
        .dispatch_json("note_touch", json!({ "leaf": note, "site": "lab-en" }))
        .await
        .expect("a change");
    assert_eq!(output["leaf"], note.as_str());
    assert_eq!(output["version"], 2);
    assert_eq!(app.write_log().len(), 1);

    let unknown = editor
        .dispatch_json("no_such_action", json!({}))
        .await
        .expect_err("an unknown wire name");
    assert_eq!(unknown.kind, ErrorKind::NotFound);
    assert_eq!(
        unknown.to_json()["error"]["resource"],
        "action",
        "{unknown}"
    );

    let cases = [
        (json!({ "leaf": note }), ("/site", "missing")),
        (
            json!({ "leaf": note, "site": "lab-en", "colour": "blue" }),
            ("/colour", "unknown_field"),
        ),
        (json!({ "leaf": 7, "site": "lab-en" }), ("/leaf", "type")),
        (
            json!({ "leaf": "person-1", "site": "lab-en" }),
            ("/leaf", "format"),
        ),
        (
            json!({ "leaf": note, "site": "Lab EN" }),
            ("/site", "format"),
        ),
        (
            json!({ "leaf": note, "site": "lab-en", "mode": "loud" }),
            ("/mode", "enum"),
        ),
        (
            json!({ "leaf": note, "site": "lab-en", "mode": null }),
            ("/mode", "type"),
        ),
    ];
    for (input, (pointer, code)) in cases {
        let error = editor
            .dispatch_json("note_touch", input.clone())
            .await
            .expect_err("refused");
        assert_eq!(
            first_issue(&error),
            (pointer.to_owned(), code.to_owned()),
            "{input}"
        );
    }
    // Nothing of the refused inputs was written.
    assert_eq!(action_lab::version(&app).await.get(), 2);
    assert_eq!(app.write_log().len(), 1);
}

#[laravel::test]
async fn an_unknown_site_or_leaf_is_not_found_and_a_principal_without_edit_is_denied() {
    let app = action_lab::app().await;
    let editor = app.as_user("lab-editor");
    let note = action_lab::note().to_string();

    let site = editor
        .dispatch_json(
            "note_touch",
            json!({ "leaf": note, "site": "no-such-site" }),
        )
        .await
        .expect_err("an unknown site");
    assert_eq!(site.to_json()["error"]["resource"], "site");

    let leaf = editor
        .dispatch_json(
            "note_touch",
            json!({ "leaf": "00000000-0000-4000-8000-00000000abcd", "site": "lab-en" }),
        )
        .await
        .expect_err("an unknown leaf");
    assert_eq!(leaf.to_json()["error"]["resource"], "leaf");

    // A token of `lab-editor` whose scopes hold only `view` on `lab-en` is denied `edit`.
    let mut seed = app.seed();
    seed.token(
        "lab.viewToken",
        "user.lab",
        "View only",
        "oxl_viewOnlyViewOnlyViewOnlyViewOnlyViewOnlyVie",
        json!({ "lab-en": ["view"] }),
        "2027-12-01T12:00:00Z",
        None,
    )
    .await;
    drop(seed);
    let denied = app
        .as_token("lab.viewToken")
        .dispatch(touch(TouchMode::Ok))
        .await
        .expect_err("denied");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(denied.to_json()["error"]["permission"], "edit");
    // A token that does not exist (never created, or revoked) is not authenticated, although its
    // owner is active.
    let token = oxleaf::id::TokenId::new();
    let owner = oxleaf::id::UserId::from_uuid(fixture_id("user.lab")).expect("never nil");
    let gone = app
        .as_principal(Principal::mcp(token, owner))
        .dispatch(touch(TouchMode::Ok))
        .await
        .expect_err("not authenticated");
    assert_eq!(gone.kind, ErrorKind::Unauthenticated, "{gone}");
    assert_eq!(audit_total(&app).await, 0);
}

#[laravel::test]
async fn the_system_actor_passes_and_is_recorded_as_the_system() {
    let app = action_lab::app().await;

    app.as_system()
        .dispatch(touch(TouchMode::Ok))
        .await
        .expect("the system actor passes every check");

    let entry = newest(&app).await;
    assert_eq!(
        serde_json::to_value(&entry.actor).expect("serializes"),
        json!({ "kind": "system" })
    );
    assert_eq!(entry.source, Source::Cli);
    let log = app.write_log();
    assert_eq!(log[0].actor, Actor::System);
    assert_eq!(log[0].source, Source::Cli);
}

#[laravel::test]
async fn a_listener_sees_each_event_and_a_panicking_one_changes_nothing() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&seen);
    let app = action_lab::app_from(
        action_lab::builder()
            .listener(|event: &dyn ContentEvent| panic!("a listener of {} panics", event.name()))
            .listener(move |event: &dyn ContentEvent| {
                recorded
                    .lock()
                    .expect("not poisoned")
                    .push(event.to_json()["version"].clone());
            }),
    )
    .await;

    let output = app
        .as_user("lab-editor")
        .dispatch(touch(TouchMode::Ok))
        .await
        .expect("the dispatch is Ok whatever its listeners do");

    assert_eq!(output.version.get(), 2);
    assert_eq!(*seen.lock().expect("not poisoned"), [json!(2)]);
    assert_eq!(names(&app.events()), ["NoteTouched"]);
    assert_eq!(audit_total(&app).await, 1);
}

/// Whether [`touch_again`] has dispatched its one action.
static TOUCHED_AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A listener of the app that is not queued and dispatches an action itself, once.
async fn touch_again(
    _event: laravel::event::Event<NoteTouched>,
    dispatcher: laravel::container::Inject<Dispatcher>,
) -> laravel::Result<()> {
    if TOUCHED_AGAIN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Ok(());
    }
    let lab = oxleaf::id::UserId::from_uuid(fixture_id("user.lab")).expect("never nil");
    dispatcher
        .dispatch(&Principal::admin(lab), touch(TouchMode::Ok))
        .await?;
    Ok(())
}

/// A listener runs once the commit is done, also of the write lock on SQLite: the framework's
/// commit returns only after its after-commit work, so a listener's dispatch that waited for the
/// lock would never end, nor would the dispatch that emitted its event.
#[laravel::test]
async fn a_listener_that_is_not_queued_can_dispatch_an_action() {
    let app = action_lab::app_from(action_lab::builder().events(|events| {
        events.listen(touch_again);
    }))
    .await;
    let v = action_lab::version(&app).await;

    let output = tokio::time::timeout(
        Duration::from_secs(30),
        app.as_user("lab-editor").dispatch(touch(TouchMode::Ok)),
    )
    .await
    .expect("the dispatch and its listener's dispatch end")
    .expect("TouchNote");

    assert_eq!(output.version.get(), v.get() + 1);
    assert_eq!(
        action_lab::version(&app).await.get(),
        v.get() + 2,
        "the listener's dispatch committed"
    );
    assert_eq!(names(&app.events()), ["NoteTouched", "NoteTouched"]);
    assert_eq!(app.write_log().len(), 2);
    assert_eq!(audit_total(&app).await, 2);
}

#[laravel::test]
async fn the_futures_of_dispatch_and_read_can_move_between_threads() {
    fn assert_send<T: Send>(_: &T) {}
    let app = action_lab::builder().build().await;
    let editor = app.as_user("lab-editor");

    // Never polled: the futures only have to be `Send`.
    assert_send(&editor.dispatch(touch(TouchMode::Ok)));
    assert_send(&editor.dispatch_json("note_touch", json!({})));
    assert_send(&editor.read_json("audit_list", json!({})));
}

#[laravel::test]
async fn the_registry_holds_the_registered_test_action_with_its_schemas() {
    let app = action_lab::app().await;
    let registry = app.resolve::<ActionRegistry>();

    let entry = registry
        .get("note_touch")
        .expect("note_touch is registered");
    assert_eq!(
        registry
            .by_name("TouchNote")
            .map(|entry| entry.meta.wire_name),
        Some("note_touch")
    );
    assert!(registry.get("no_such").is_none());
    let wire_names: Vec<&str> = registry.all().iter().map(|e| e.meta.wire_name).collect();
    let mut sorted = wire_names.clone();
    sorted.sort_unstable();
    assert_eq!(wire_names, sorted);

    let schema = &entry.input_schema;
    assert_input_schema("TouchNote", schema);
    assert_eq!(
        schema["description"],
        "Writes the working draft of a note back unchanged, or fails or waits as `mode` says. \
         A test action of the schema ActionLab."
    );
    assert_eq!(schema["required"], json!(["leaf", "site"]));
    let properties: Vec<&str> = schema["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(properties, ["leaf", "site", "mode"]);
    assert_eq!(schema["properties"]["leaf"]["format"], "uuid");
    assert_eq!(schema["properties"]["site"]["maxLength"], 64);
    assert_eq!(
        compile("LeafState", &entry.output_schema),
        Ok(()),
        "the output schema compiles"
    );
    assert_eq!(entry.output_schema["properties"]["version"]["minimum"], 1);
}

#[laravel::test]
async fn the_schemas_are_byte_identical_on_every_boot() {
    let first = action_lab::builder().build().await;
    let second = action_lab::builder().build().await;

    let text = |app: &TestApp| {
        let actions = app.resolve::<ActionRegistry>();
        let reads = app.resolve::<ReadRegistry>();
        let mut texts: Vec<String> = Vec::new();
        for entry in actions.all() {
            texts.push(serde_json::to_string(&entry.input_schema).expect("serializes"));
            texts.push(serde_json::to_string(&entry.output_schema).expect("serializes"));
        }
        for entry in reads.all() {
            texts.push(serde_json::to_string(&entry.input_schema).expect("serializes"));
            texts.push(serde_json::to_string(&entry.output_schema).expect("serializes"));
        }
        texts
    };

    assert_eq!(text(&first), text(&second));
}

#[laravel::test]
async fn an_action_registered_twice_stops_the_boot() {
    let failure = TestApp::builder()
        .configure(|ox| {
            action_lab::configure(ox);
            ox.action::<LabClash>();
            ox.action::<LabClash>();
        })
        .try_build()
        .await
        .err()
        .expect("the boot fails");

    assert!(
        failure
            .message
            .contains("duplicate action wire name: leaf_update"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn a_user_who_is_not_active_is_unauthenticated_before_anything_else() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for name in ["dirk", "ivy"] {
        let acting = app.as_user(name);
        let dispatch = acting
            .dispatch_json("no_such_action", json!({}))
            .await
            .expect_err("refused");
        assert_eq!(dispatch.kind, ErrorKind::Unauthenticated, "{name}");
        assert_eq!(
            dispatch.to_json(),
            json!({ "error": { "kind": "unauthenticated", "message": "The principal is not authenticated." } })
        );
        let read = acting
            .read_json("audit_list", json!({}))
            .await
            .expect_err("refused");
        assert_eq!(read.kind, ErrorKind::Unauthenticated, "{name}");
    }
    // An active user gets the next error in line.
    let ada = app
        .as_user("ada")
        .dispatch_json("no_such_action", json!({}))
        .await
        .expect_err("refused");
    assert_eq!(ada.kind, ErrorKind::NotFound);
}

#[laravel::test]
async fn a_read_that_does_not_exist_is_not_found_with_resource_read() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .read_json("no_such_read", json!({}))
        .await
        .expect_err("an unknown read");

    assert_eq!(error.kind, ErrorKind::NotFound);
    assert_eq!(error.to_json()["error"]["resource"], "read");
}

/// `schema_describe` as a user of the UX fixture.
async fn describe(app: &TestApp, name: &str) -> Value {
    app.as_user(name)
        .read_json("schema_describe", json!({}))
        .await
        .unwrap_or_else(|error| panic!("{name} describes the schema: {error}"))
}

/// The handles of a JSON array of objects.
fn handles(items: &Value) -> Vec<&str> {
    items
        .as_array()
        .expect("an array")
        .iter()
        .map(|item| item["handle"].as_str().expect("a handle"))
        .collect()
}

#[laravel::test]
async fn ac_action_59_bob_sees_brand_b_with_its_panels_and_the_whole_schema() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let view = describe(&app, "bob").await;

    let groups = &view["site_groups"];
    assert_eq!(handles(groups), ["brand-b"]);
    assert_eq!(handles(&groups[0]["sites"]), ["brand-b-en"]);
    assert_eq!(handles(&groups[0]["panels"]), ["pages", "news", "settings"]);
    let mut can: Vec<&str> = groups[0]["sites"][0]["can"]
        .as_array()
        .expect("can")
        .iter()
        .map(|action| action.as_str().expect("a leaf action"))
        .collect();
    can.sort_unstable();
    let mut expected = ["view", "edit", "publish", "delete", "move"];
    expected.sort_unstable();
    assert_eq!(can, expected);
    // The content model, unfiltered: the canonical JSON form, member order included.
    let description = app.resolve::<oxleaf::schema::SchemaDescription>();
    let canonical: Value = serde_json::from_str(&description.to_json()).expect("JSON");
    assert_eq!(view["schema"], canonical);
    assert_eq!(
        format!(
            "{}\n",
            serde_json::to_string_pretty(&view["schema"]).expect("JSON")
        ),
        description.to_json()
    );
    // Brand B's panels are the description's own panel objects.
    let brand_b_panels = canonical["panels"]
        .as_array()
        .expect("panels")
        .iter()
        .find(|group| group["site_group"] == "brand-b")
        .expect("brand-b")["sections"][0]["panels"]
        .clone();
    assert_eq!(groups[0]["panels"], brand_b_panels);
}

#[laravel::test]
async fn ac_action_60_nora_sees_only_the_news_panel_of_demo() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let view = describe(&app, "nora").await;

    assert_eq!(handles(&view["site_groups"]), ["demo"]);
    assert_eq!(handles(&view["site_groups"][0]["panels"]), ["news"]);
    assert_eq!(
        handles(&view["site_groups"][0]["sites"]),
        ["demo-en", "demo-nl"]
    );
    assert_eq!(
        view["site_groups"][0]["sites"][0]["can"],
        json!(["view", "edit"])
    );
    assert_eq!(
        view["site_groups"][0]["sites"][0]["capabilities"],
        json!(["redirects.view"])
    );
    assert_eq!(
        view["capabilities"],
        json!(["assets.view", "assets.upload", "assets.edit"])
    );
}

#[laravel::test]
async fn ac_action_62_capability_gated_reads_name_the_missing_capability() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let audit = app
        .as_user("paula")
        .read_json("audit_list", json!({}))
        .await
        .expect_err("paula lacks audit.view");
    let users = app
        .as_user("eddie")
        .read_json("user_list", json!({}))
        .await
        .expect_err("eddie lacks users.manage");

    for (error, permission) in [(audit, "audit.view"), (users, "users.manage")] {
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
        assert_eq!(
            error.data,
            ErrorData::PermissionDenied {
                permission: Some(permission.to_owned()),
                site: None,
                reason: None
            }
        );
    }
}

#[laravel::test]
async fn ac_action_64_move_preview_returns_the_changes_and_redirects_of_the_move() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let team = fixture_id("leaf.team").to_string();

    let preview = app
        .as_user("paula")
        .read_json(
            "move_preview",
            json!({ "leaf": team, "parent": fixture_id("leaf.services").to_string() }),
        )
        .await
        .expect("paula previews the move");

    assert_eq!(
        preview,
        json!({
            "changes": [
                { "site": "demo-en", "leaf": team, "from": "/about/team", "to": "/services/team" }
            ],
            "redirects": 1
        })
    );
    let read = app
        .as_user("ada")
        .read_json("leaf_get", json!({ "leaf": team, "site": "demo-en" }))
        .await
        .expect("ada reads team");
    assert_eq!(read["path"], "/about/team");
}

#[laravel::test]
async fn ac_action_69_the_automatic_redirect_event_follows_the_action_event() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let seen = app.events().len();

    app.as_user("paula")
        .dispatch_json(
            "leaf_move",
            json!({
                "leaf": fixture_id("leaf.team").to_string(),
                "parent": fixture_id("leaf.services").to_string(),
            }),
        )
        .await
        .expect("paula moves team");

    let emitted: Vec<Value> = app.events()[seen..]
        .iter()
        .map(ContentEvent::to_json)
        .collect();
    let names: Vec<&str> = emitted
        .iter()
        .map(|event| event["event"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["LeafMoved", "RedirectCreated"], "{emitted:#?}");
    assert_eq!(emitted[1]["site"], "demo-en");
    assert_eq!(emitted[1]["from"], "/about/team");
    assert_eq!(emitted[1]["origin"], "automatic");
    let audit = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    assert_eq!(audit["total"], 11, "{audit:#}");
    assert_eq!(audit["items"][0]["code"], "moved");
}

#[laravel::test]
async fn ac_action_65_a_token_may_not_read_token_list_or_session_get() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = app.as_token("token.contentAgent");

    let tokens = agent
        .read_json("token_list", json!({}))
        .await
        .expect_err("token_list is for users only");
    let session = agent
        .read_json("session_get", json!({}))
        .await
        .expect_err("session_get is for users only");

    for error in [tokens, session] {
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
        assert_eq!(
            error.data,
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: Some("user_only".to_owned())
            }
        );
    }
}

// What the ACs above stand on (no AC ID).

#[laravel::test]
async fn the_reads_of_the_slice_are_in_the_registry_with_their_meta() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let reads = app.resolve::<ReadRegistry>();

    let rows: Vec<(&str, bool, bool, bool)> = reads
        .all()
        .iter()
        .map(|entry| {
            (
                entry.meta.name,
                entry.meta.user_only,
                entry.meta.cli,
                entry.meta.mcp,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("asset_get", false, true, true),
            ("asset_list", false, true, true),
            ("asset_usages", false, true, false),
            ("audit_get", false, true, false),
            ("audit_list", false, true, false),
            ("embed_resolve", false, true, true),
            ("extension_list", false, true, true),
            ("folder_list", false, true, false),
            ("leaf_delete_check", false, false, false),
            ("leaf_get", false, true, true),
            ("leaf_list", false, true, false),
            ("leaf_search", false, true, true),
            ("leaf_usages", false, true, false),
            ("move_preview", false, true, false),
            ("presence_poll", false, false, false),
            ("preview_url", false, false, false),
            ("redirect_list", false, true, true),
            ("refs_resolve", false, false, false),
            ("revision_get", false, true, false),
            ("revision_list", false, true, false),
            ("role_get", true, true, false),
            ("role_list", true, true, false),
            ("schema_describe", false, true, true),
            ("session_get", true, false, false),
            ("strings_missing", false, true, true),
            ("token_list", true, true, false),
            ("trash_list", false, true, false),
            ("tree_list", false, true, true),
            ("upload_url", false, true, false),
            ("user_get", true, true, false),
            ("user_list", true, true, false),
        ]
    );
    let tree_list = reads.get("tree_list").expect("tree_list");
    assert_eq!(
        tree_list.input_schema["properties"]["per_page"]["maximum"],
        200
    );
    assert_eq!(tree_list.input_schema["required"], json!(["site"]));
    let root = &tree_list.input_schema["properties"]["root"];
    let root = match root["$ref"].as_str() {
        Some(reference) => {
            let name = reference.trim_start_matches("#/$defs/");
            &tree_list.input_schema["$defs"][name]
        }
        None => root,
    };
    assert_eq!(root["enum"], json!(["routable", "data"]), "{root}");
    let leaf_get = reads.get("leaf_get").expect("leaf_get");
    assert_eq!(leaf_get.input_schema["required"], json!(["leaf", "site"]));
    let leaf = &leaf_get.input_schema["properties"]["leaf"];
    assert_eq!(leaf["type"], "string", "{leaf}");
    assert_eq!(leaf["format"], "uuid", "{leaf}");
    assert_eq!(
        reads.get("leaf_usages").expect("leaf_usages").input_schema["required"],
        json!(["leaf"])
    );
    assert_eq!(
        reads
            .get("revision_list")
            .expect("revision_list")
            .input_schema["required"],
        json!(["leaf", "site"])
    );
    let revision_get = reads.get("revision_get").expect("revision_get");
    assert_eq!(
        revision_get.input_schema["required"],
        json!(["leaf", "site", "revision"])
    );
    assert_eq!(
        reads
            .get("presence_poll")
            .expect("presence_poll")
            .input_schema["required"],
        json!(["leaf", "site"])
    );
    assert_eq!(
        revision_get.input_schema["properties"]["revision"]["minimum"],
        1
    );
    let leaf_search = reads.get("leaf_search").expect("leaf_search");
    assert_eq!(
        leaf_search.input_schema["properties"]["per_page"]["maximum"],
        200
    );
    assert_eq!(
        leaf_search.input_schema["properties"]["q"]["maxLength"],
        200
    );
    assert!(
        leaf_search
            .input_schema
            .get("required")
            .is_none_or(|required| required == &json!([])),
        "{}",
        leaf_search.input_schema
    );
    let mut keys = property_keys(&leaf_search.input_schema);
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "content_types",
            "page",
            "per_page",
            "q",
            "scope",
            "site",
            "sort",
            "status"
        ]
    );
    let enum_of = |schema: &Value, key: &str| -> Value {
        let property = &schema["properties"][key];
        match property["$ref"].as_str() {
            Some(reference) => {
                let name = reference.trim_start_matches("#/$defs/");
                schema["$defs"][name]["enum"].clone()
            }
            None => property["enum"].clone(),
        }
    };
    assert_eq!(
        enum_of(&leaf_search.input_schema, "scope"),
        json!(["accessible", "picker"])
    );
    assert_eq!(
        enum_of(&leaf_search.input_schema, "sort"),
        json!(["relevance", "title"])
    );
    let leaf_list = reads.get("leaf_list").expect("leaf_list");
    assert_eq!(
        leaf_list.input_schema["properties"]["per_page"]["maximum"],
        100
    );
    assert_eq!(leaf_list.input_schema["required"], json!(["site", "panel"]));
    let mut keys = property_keys(&leaf_list.input_schema);
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "filters", "page", "panel", "per_page", "q", "site", "sort", "status"
        ]
    );
    for name in [
        "leaf_get",
        "tree_list",
        "leaf_usages",
        "revision_list",
        "revision_get",
        "presence_poll",
        "leaf_search",
        "leaf_list",
    ] {
        let entry = reads.get(name).expect("registered");
        assert_eq!(
            entry.meta.needs,
            [oxleaf::action::Permission::Leaf(
                oxleaf::auth::LeafAction::View
            )],
            "{name}"
        );
        assert_input_schema(entry.meta.struct_name, &entry.input_schema);
    }
    let user_list = reads.get("user_list").expect("user_list");
    assert_eq!(
        user_list.input_schema["properties"]["per_page"]["maximum"],
        100
    );
    assert_eq!(
        reads
            .get("schema_describe")
            .expect("schema_describe")
            .input_schema["properties"],
        json!({})
    );
}

#[laravel::test]
async fn schema_describe_shows_the_system_actor_everything_and_a_viewer_what_it_holds() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let system = app
        .as_system()
        .read_json("schema_describe", json!({}))
        .await
        .expect("any principal");
    assert_eq!(handles(&system["site_groups"]), ["demo", "brand-b"]);
    assert_eq!(
        handles(&system["site_groups"][0]["panels"]),
        ["pages", "news", "categories", "main-menu", "settings"]
    );
    assert_eq!(
        system["site_groups"][0]["sites"][0]["can"],
        json!(["view", "edit", "translate", "publish", "delete", "move"])
    );
    // The member `assets` of the asset library comes last.
    let keys: Vec<&str> = system
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["schema", "site_groups", "capabilities", "assets"]);

    let tess = describe(&app, "tess").await;
    assert_eq!(handles(&tess["site_groups"]), ["demo"]);
    assert_eq!(
        tess["site_groups"][0]["sites"][1]["can"],
        json!(["view", "translate"])
    );
    assert_eq!(tess["capabilities"], json!(["assets.view", "assets.edit"]));
}

/// Validates `instance` against `schema` with a JSON Schema 2020-12 validator; `Err` with the
/// validator's message.
fn validate(name: &str, schema: &Value, instance: &Value) -> Result<(), String> {
    let url = format!("urn:oxleaf:output:{name}");
    let mut compiler = boon::Compiler::new();
    let mut schemas = boon::Schemas::new();
    compiler
        .add_resource(&url, schema.clone())
        .map_err(|error| error.to_string())?;
    let index = compiler
        .compile(&url, &mut schemas)
        .map_err(|error| format!("{error:#}"))?;
    schemas
        .validate(instance, index)
        .map_err(|error| format!("{error:#}"))
}

#[laravel::test]
async fn the_outputs_of_the_reads_fit_their_output_schemas() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let reads = app.resolve::<ReadRegistry>();
    let ada = fixture_id("user.ada").to_string();
    let input = oxleaf::auth::SignIn {
        email: "ada@oxleaf.test".to_owned(),
        password: oxleaf::testing::FIXTURE_PASSWORD.into(),
    };
    let started = app
        .scope(async move || oxleaf::auth::sign_in(input).await)
        .await
        .expect("ada signs in");

    // eddie has leaf.helloOxleaf open, so ada's poll lists him.
    app.as_user("eddie")
        .read_json(
            "presence_poll",
            json!({ "leaf": fixture_id("leaf.helloOxleaf").to_string(), "site": "demo-en" }),
        )
        .await
        .expect("eddie polls");

    let _http = crate::embed::provider(&app).await;
    let mut checked = Vec::new();
    for (name, input) in [
        ("embed_resolve", json!({ "url": crate::embed::YOUTUBE })),
        ("schema_describe", json!({})),
        ("user_list", json!({})),
        ("user_get", json!({ "user": ada })),
        (
            "user_get",
            json!({ "user": fixture_id("user.ivy").to_string() }),
        ),
        ("role_list", json!({})),
        ("role_get", json!({ "role": "editor" })),
        ("session_get", json!({})),
        ("audit_list", json!({})),
        ("audit_get", json!({ "seq": 7 })),
        (
            "token_list",
            json!({ "user": fixture_id("user.paula").to_string() }),
        ),
        (
            "leaf_get",
            json!({ "leaf": fixture_id("leaf.helloOxleaf").to_string(), "site": "demo-en" }),
        ),
        (
            "leaf_get",
            json!({
                "leaf": fixture_id("leaf.helloOxleaf").to_string(),
                "site": "demo-en",
                "variant": "live"
            }),
        ),
        (
            "leaf_get",
            json!({ "leaf": fixture_id("leaf.team").to_string(), "site": "demo-nl" }),
        ),
        (
            "leaf_get",
            json!({ "leaf": fixture_id("leaf.settings").to_string(), "site": "demo-nl" }),
        ),
        (
            "tree_list",
            json!({ "site": "demo-nl", "parent": fixture_id("leaf.home").to_string() }),
        ),
        ("tree_list", json!({ "site": "demo-en", "root": "data" })),
        (
            "tree_list",
            json!({
                "site": "demo-en",
                "panel": "pages",
                "parent": fixture_id("leaf.home").to_string()
            }),
        ),
        (
            "tree_list",
            json!({ "site": "demo-en", "panel": "pages", "q": "team" }),
        ),
        (
            "leaf_usages",
            json!({ "leaf": fixture_id("leaf.contact").to_string() }),
        ),
        (
            "revision_list",
            json!({ "leaf": fixture_id("leaf.spring").to_string(), "site": "demo-en" }),
        ),
        (
            "revision_list",
            json!({ "leaf": fixture_id("leaf.team").to_string(), "site": "demo-nl" }),
        ),
        (
            "revision_get",
            json!({
                "leaf": fixture_id("leaf.services").to_string(),
                "site": "demo-en",
                "revision": 2
            }),
        ),
        (
            "revision_get",
            json!({
                "leaf": fixture_id("leaf.helloOxleaf").to_string(),
                "site": "demo-en",
                "revision": 3
            }),
        ),
        (
            "presence_poll",
            json!({ "leaf": fixture_id("leaf.helloOxleaf").to_string(), "site": "demo-en" }),
        ),
        (
            "presence_poll",
            json!({ "leaf": fixture_id("leaf.team").to_string(), "site": "demo-nl" }),
        ),
        ("leaf_search", json!({ "q": "hello" })),
        (
            "leaf_search",
            json!({ "site": "demo-nl", "scope": "picker", "content_types": ["category"] }),
        ),
        (
            "leaf_search",
            json!({ "content_types": ["category"], "sort": "title", "status": "published" }),
        ),
        ("leaf_list", json!({ "site": "demo-en", "panel": "news" })),
        (
            "leaf_list",
            json!({ "site": "demo-nl", "panel": "news", "page": 2 }),
        ),
        (
            "leaf_list",
            json!({ "site": "demo-en", "panel": "categories" }),
        ),
        ("asset_list", json!({})),
        ("asset_list", json!({ "type": "document", "per_page": 1 })),
        (
            "asset_get",
            json!({ "asset": fixture_id("asset.heroMountains").to_string() }),
        ),
        (
            "asset_get",
            json!({ "asset": fixture_id("asset.priceList").to_string() }),
        ),
        (
            "asset_usages",
            json!({ "asset": fixture_id("asset.heroMountains").to_string() }),
        ),
        ("folder_list", json!({})),
        ("extension_list", json!({})),
        (
            "move_preview",
            json!({
                "leaf": fixture_id("leaf.about").to_string(),
                "parent": fixture_id("leaf.services").to_string(),
            }),
        ),
        ("redirect_list", json!({ "site": "demo-en" })),
        (
            "redirect_list",
            json!({ "site": "demo-en", "q": "about", "origin": "automatic" }),
        ),
        (
            "upload_url",
            json!({ "filename": "notes.pdf", "size": 10, "folder": "documents" }),
        ),
        (
            "preview_url",
            json!({ "leaf": fixture_id("leaf.about").to_string(), "site": "demo-en" }),
        ),
        (
            "preview_url",
            json!({ "leaf": fixture_id("leaf.mainMenu").to_string(), "site": "demo-en" }),
        ),
        (
            "refs_resolve",
            json!({
                "site": "demo-en",
                "leaves": [fixture_id("leaf.catEngineering").to_string()],
                "assets": [fixture_id("asset.teamAda").to_string()],
            }),
        ),
        (
            "leaf_delete_check",
            json!({ "leaf": fixture_id("leaf.contact").to_string() }),
        ),
        ("strings_missing", json!({ "site": "demo-en" })),
        ("trash_list", json!({})),
    ] {
        let actor = app.with_session(&started);
        let output = crate::embed::offline(actor.read_json(name, input))
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let entry = reads.get(name).expect("a read of the registry");
        if let Err(error) = validate(name, &entry.output_schema, &output) {
            panic!("the output of {name} does not fit its output schema: {error}\n{output:#}");
        }
        checked.push(name);
    }
    // Every read of the registry was checked.
    let mut names: Vec<&str> = reads.all().iter().map(|entry| entry.meta.name).collect();
    checked.sort_unstable();
    checked.dedup();
    names.sort_unstable();
    assert_eq!(checked, names);
}

#[laravel::test]
async fn ac_action_40_a_token_secret_appears_in_no_audit_entry_event_write_log_or_list() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let created = app
        .as_user("eddie")
        .dispatch_json(
            "token_create",
            json!({
                "name": "Secret check",
                "expires_in_days": 30,
                "scopes": { "demo-en": ["view"] },
            }),
        )
        .await
        .expect("eddie holds view on demo-en");

    let secret = created["secret"].as_str().expect("a secret").to_owned();
    assert!(secret.starts_with("oxl_"), "{secret}");
    let audit = serde_json::to_string(&newest(&app).await).expect("serializes");
    assert!(
        audit.contains("Secret check"),
        "the entry of the token: {audit}"
    );
    assert!(!audit.contains(&secret), "{audit}");
    let events = app.events();
    assert_eq!(names(&events), ["TokenCreated"]);
    let event = events[0].to_json().to_string();
    assert!(!event.contains(&secret), "{event}");
    let write_log = serde_json::to_string(&app.write_log()).expect("serializes");
    assert!(write_log.contains("CreateToken"), "{write_log}");
    assert!(!write_log.contains(&secret), "{write_log}");
    let list = app
        .as_user("eddie")
        .read_json("token_list", json!({}))
        .await
        .expect("eddie lists his tokens")
        .to_string();
    assert!(list.contains("Secret check"), "{list}");
    assert!(!list.contains(&secret), "{list}");
}

#[laravel::test]
async fn ac_action_14_a_token_through_the_cli_may_not_invite_a_user() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = oxleaf::id::UserId::from_uuid(fixture_id("user.ada")).expect("never nil");
    let all = json!(["view", "edit", "publish", "delete"]);
    // The token of AC-ACTION-13.
    let bot = app
        .as_user("ada")
        .dispatch(oxleaf::auth::CreateToken {
            name: "Cleanup bot".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(
                json!({ "demo-en": all, "demo-nl": all, "brand-b-en": all }),
            )
            .expect("scopes"),
        })
        .await
        .expect("ada creates the cleanup bot");

    let error = app
        .as_principal(Principal::cli_token(bot.token, ada))
        .dispatch(oxleaf::auth::InviteUser {
            name: "Mallory".to_owned(),
            email: "mallory@oxleaf.test".to_owned(),
            admin_language: oxleaf::auth::AdminLanguage::En,
            assignments: vec![oxleaf::auth::AssignmentInput {
                role: "administrator".to_owned(),
                scope: oxleaf::auth::Scope::SiteGroup("demo".to_owned()),
                panels: oxleaf::auth::PanelLimit::All,
            }],
        })
        .await
        .expect_err("user only");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(
        error.data,
        ErrorData::PermissionDenied {
            permission: None,
            site: None,
            reason: Some("user_only".to_owned()),
        }
    );
    let users = app
        .as_user("ada")
        .read_json("user_list", json!({}))
        .await
        .expect("ada lists the users");
    assert_eq!(users["total"], 8);
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
}

#[laravel::test]
async fn ac_action_41_a_new_password_appears_in_no_audit_entry_event_or_write_log() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let secret = "correct horse battery 42";

    let output = app
        .as_user("eddie")
        .dispatch(oxleaf::auth::ChangePassword {
            current_password: oxleaf::testing::FIXTURE_PASSWORD.into(),
            new_password: secret.into(),
        })
        .await
        .expect("eddie changes his password");

    assert_eq!(output.user.as_uuid(), fixture_id("user.eddie"));
    let audit = serde_json::to_string(&newest(&app).await).expect("serializes");
    assert!(
        audit.contains("password"),
        "the entry of the change: {audit}"
    );
    assert!(!audit.contains(secret), "{audit}");
    let events = app.events();
    assert_eq!(names(&events), ["PasswordChanged"]);
    let event = events[0].to_json().to_string();
    assert!(!event.contains(secret), "{event}");
    let write_log = serde_json::to_string(&app.write_log()).expect("serializes");
    assert!(write_log.contains("ChangePassword"), "{write_log}");
    assert!(!write_log.contains(secret), "{write_log}");
    // The new password works.
    let input = oxleaf::auth::SignIn {
        email: "eddie@oxleaf.test".to_owned(),
        password: secret.into(),
    };
    app.scope(async move || oxleaf::auth::sign_in(input).await)
        .await
        .expect("the new password signs eddie in");
}

/// The keys of the `properties` of a schema, in order.
fn property_keys(schema: &Value) -> Vec<&str> {
    schema["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .map(String::as_str)
        .collect()
}

/// What the registry holds for one user or account action.
struct Expected {
    name: &'static str,
    wire: &'static str,
    code: &'static str,
    event: &'static str,
    needs: &'static [oxleaf::action::Permission],
    /// `cli`, `mcp`, `destructive`.
    flags: [bool; 3],
    properties: &'static [&'static str],
    required: &'static [&'static str],
}

const USERS_MANAGE: &[oxleaf::action::Permission] = &[oxleaf::action::Permission::Capability(
    oxleaf::auth::Capability::UsersManage,
)];
const SELF_SERVICE: &[oxleaf::action::Permission] = &[oxleaf::action::Permission::SelfService];

/// What `RevokeToken` needs to be listed.
const REVOKE_NEEDS: &[oxleaf::action::Permission] = &[
    oxleaf::action::Permission::SelfService,
    oxleaf::action::Permission::Capability(oxleaf::auth::Capability::TokensManageAll),
];

/// What `EmptyTrash` needs to be listed.
const TRASH_EMPTY: &[oxleaf::action::Permission] = &[oxleaf::action::Permission::Capability(
    oxleaf::auth::Capability::TrashEmpty,
)];

/// The leaf actions; [`the_leaf_actions_are_in_the_registry_with_the_meta_and_inputs`]
/// checks their entries.
const LEAF_ACTIONS: [&str; 14] = [
    "leaf_create",
    "leaf_delete",
    "leaf_disable",
    "leaf_enable",
    "leaf_move",
    "leaf_publish",
    "leaf_reorder",
    "leaf_restore",
    "leaf_schedule",
    "leaf_translate",
    "leaf_unpublish",
    "leaf_unschedule",
    "leaf_update",
    "revision_restore",
];

/// The asset actions.
const ASSET_ACTIONS: [&str; 7] = [
    "asset_create",
    "asset_delete",
    "asset_move",
    "asset_restore",
    "asset_update",
    "folder_create",
    "folder_delete",
];

/// The redirect actions.
const REDIRECT_ACTIONS: [&str; 3] = ["redirect_create", "redirect_delete", "redirect_update"];

/// The ten user-only actions in wire-name order.
const USER_ACTIONS: [Expected; 10] = [
    Expected {
        name: "UpdateAccount",
        wire: "account_update",
        code: "user_updated",
        event: "AccountUpdated",
        needs: SELF_SERVICE,
        flags: [true, true, false],
        properties: &["name", "admin_language", "theme"],
        required: &[],
    },
    Expected {
        name: "ResendInvitation",
        wire: "invitation_resend",
        code: "user_invited",
        event: "InvitationResent",
        needs: USERS_MANAGE,
        flags: [true, true, false],
        properties: &["user"],
        required: &["user"],
    },
    Expected {
        name: "ChangePassword",
        wire: "password_change",
        code: "user_updated",
        event: "PasswordChanged",
        needs: SELF_SERVICE,
        flags: [false, false, false],
        properties: &["current_password", "new_password"],
        required: &["current_password", "new_password"],
    },
    Expected {
        name: "CreateToken",
        wire: "token_create",
        code: "token_created",
        event: "TokenCreated",
        needs: SELF_SERVICE,
        flags: [true, true, false],
        properties: &["name", "expires_in_days", "scopes"],
        required: &["name", "scopes"],
    },
    Expected {
        name: "RevokeToken",
        wire: "token_revoke",
        code: "token_revoked",
        event: "TokenRevoked",
        needs: REVOKE_NEEDS,
        flags: [true, true, true],
        properties: &["token"],
        required: &["token"],
    },
    Expected {
        name: "EmptyTrash",
        wire: "trash_empty",
        code: "trash_emptied",
        event: "TrashEmptied",
        needs: TRASH_EMPTY,
        flags: [true, true, true],
        properties: &[],
        required: &[],
    },
    Expected {
        name: "DeactivateUser",
        wire: "user_deactivate",
        code: "user_deactivated",
        event: "UserDeactivated",
        needs: USERS_MANAGE,
        flags: [true, true, true],
        properties: &["user"],
        required: &["user"],
    },
    Expected {
        name: "InviteUser",
        wire: "user_invite",
        code: "user_invited",
        event: "UserInvited",
        needs: USERS_MANAGE,
        flags: [true, true, false],
        properties: &["name", "email", "admin_language", "assignments"],
        required: &["name", "email", "assignments"],
    },
    Expected {
        name: "ReactivateUser",
        wire: "user_reactivate",
        code: "user_reactivated",
        event: "UserReactivated",
        needs: USERS_MANAGE,
        flags: [true, true, false],
        properties: &["user"],
        required: &["user"],
    },
    Expected {
        name: "UpdateUser",
        wire: "user_update",
        code: "user_updated",
        event: "UserUpdated",
        needs: USERS_MANAGE,
        flags: [true, true, false],
        properties: &[
            "user",
            "base_version",
            "name",
            "admin_language",
            "assignments",
        ],
        required: &["user", "base_version"],
    },
];

#[laravel::test]
async fn the_user_account_and_token_actions_are_in_the_registry_with_the_meta_and_inputs() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    let wire_names: Vec<&str> = actions.all().iter().map(|e| e.meta.wire_name).collect();
    let mut expected: Vec<&str> = USER_ACTIONS
        .iter()
        .map(|row| row.wire)
        .chain(LEAF_ACTIONS)
        .chain(ASSET_ACTIONS)
        .chain(REDIRECT_ACTIONS)
        .collect();
    expected.sort_unstable();
    assert_eq!(wire_names, expected, "the registry is sorted by wire name");
    for row in &USER_ACTIONS {
        let wire = row.wire;
        let entry = actions.get(wire).expect("registered");
        let meta = &entry.meta;
        assert_eq!(
            (meta.name, meta.audit_code, meta.event, meta.needs),
            (row.name, row.code, row.event, row.needs),
            "{wire}"
        );
        assert!(meta.user_only, "{wire} is for users only");
        assert_eq!([meta.cli, meta.mcp, meta.destructive], row.flags, "{wire}");
        assert_eq!(property_keys(&entry.input_schema), row.properties, "{wire}");
        let mut listed: Vec<&str> = entry.input_schema["required"]
            .as_array()
            .map(|required| required.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        listed.sort_unstable();
        let mut expected = row.required.to_vec();
        expected.sort_unstable();
        assert_eq!(listed, expected, "{wire}");
        assert_eq!(
            actions.by_name(row.name).map(|e| e.meta.wire_name),
            Some(wire)
        );
    }
    let invite = actions.get("user_invite").expect("registered");
    assert_eq!(
        invite.input_schema["properties"]["admin_language"]["default"],
        "en"
    );
    let update = actions.get("user_update").expect("registered");
    assert_eq!(
        update.input_schema["properties"]["base_version"]["minimum"],
        1
    );
    assert_eq!(update.input_schema["properties"]["user"]["format"], "uuid");
    // `expires_in_days` is an enumeration with the default 30, and a token's scopes hold only the
    // four leaf actions.
    let create = actions.get("token_create").expect("registered");
    let properties = &create.input_schema["properties"];
    assert_eq!(
        properties["expires_in_days"]["enum"],
        json!([7, 30, 90, 365])
    );
    assert_eq!(properties["expires_in_days"]["default"], 30);
    for key in ["name", "expires_in_days", "scopes"] {
        assert!(
            properties[key]["description"].is_string(),
            "{key}: {properties:#}"
        );
    }
    assert_eq!(
        properties["scopes"]["additionalProperties"]["items"]["enum"],
        json!(["view", "edit", "publish", "delete"])
    );
    let revoke = actions.get("token_revoke").expect("registered");
    assert_eq!(revoke.input_schema["properties"]["token"]["format"], "uuid");
}

#[laravel::test]
async fn the_outputs_of_the_user_account_and_token_actions_fit_their_output_schemas() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();
    let ada = app.as_user("ada");
    let ivy = fixture_id("user.ivy").to_string();
    let paula = fixture_id("user.paula").to_string();
    let content_agent = fixture_id("token.contentAgent").to_string();
    let demo_viewer =
        json!([{ "role": "viewer", "scope": { "site_group": "demo" }, "panels": "all" }]);
    let contact_version = ada
        .read_json(
            "leaf_get",
            json!({ "leaf": uid("leaf.contact"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads leaf.contact")["version"]
        .clone();
    let services_version = ada
        .read_json(
            "leaf_get",
            json!({ "leaf": uid("leaf.services"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads leaf.services")["version"]
        .clone();
    let about_nl_version = ada
        .read_json(
            "leaf_get",
            json!({ "leaf": uid("leaf.about"), "site": "demo-nl" }),
        )
        .await
        .expect("ada reads leaf.about on demo-nl")["version"]
        .clone();
    let mut versions = std::collections::HashMap::new();
    for name in ["leaf.home", "leaf.winterSale", "leaf.about", "leaf.spring"] {
        let version = ada
            .read_json("leaf_get", json!({ "leaf": uid(name), "site": "demo-en" }))
            .await
            .unwrap_or_else(|error| panic!("ada reads {name}: {error}"))["version"]
            .clone();
        versions.insert(name, version);
    }
    let staged = app
        .scope(async || {
            oxleaf::asset::stage_upload(
                ada.principal(),
                "quad.png",
                "",
                crate::assets_support::file("quad.png").into(),
            )
            .await
        })
        .await
        .expect("ada stages quad.png");
    let office = uid("asset.office");
    let office_version = ada
        .read_json("asset_get", json!({ "asset": office }))
        .await
        .expect("ada reads asset.office")["version"]
        .clone();

    let mut checked = Vec::new();
    for (wire, input) in [
        (
            "user_invite",
            json!({ "name": "New Person", "email": "new@oxleaf.test", "assignments": demo_viewer }),
        ),
        ("invitation_resend", json!({ "user": ivy })),
        (
            "user_update",
            json!({ "user": paula, "base_version": 1, "assignments": demo_viewer }),
        ),
        ("user_deactivate", json!({ "user": paula })),
        ("user_reactivate", json!({ "user": paula })),
        ("account_update", json!({ "theme": "dark" })),
        (
            "password_change",
            json!({
                "current_password": oxleaf::testing::FIXTURE_PASSWORD,
                "new_password": "a new password 1",
            }),
        ),
        (
            "token_create",
            json!({ "name": "Schema bot", "scopes": { "demo-en": ["view", "edit"] } }),
        ),
        ("token_revoke", json!({ "token": content_agent })),
        (
            "leaf_create",
            json!({
                "site": "demo-en", "content_type": "article", "parent": uid("leaf.news"),
                "fields": { "title": "Schema check" },
            }),
        ),
        (
            "leaf_update",
            json!({
                "leaf": uid("leaf.contact"), "site": "demo-en", "base_version": contact_version,
                "fields": { "title": "Schema check" },
            }),
        ),
        (
            "revision_restore",
            json!({
                "leaf": uid("leaf.services"), "site": "demo-en",
                "base_version": services_version, "revision": 2,
            }),
        ),
        (
            "leaf_publish",
            json!({
                "leaf": uid("leaf.home"), "site": "demo-en",
                "base_version": versions["leaf.home"],
            }),
        ),
        (
            "leaf_unpublish",
            json!({
                "leaf": uid("leaf.winterSale"), "site": "demo-en",
                "base_version": versions["leaf.winterSale"],
            }),
        ),
        (
            "leaf_schedule",
            json!({
                "leaf": uid("leaf.about"), "site": "demo-en",
                "base_version": versions["leaf.about"], "publish_at": "2026-12-10T09:00:00Z",
            }),
        ),
        (
            "leaf_unschedule",
            json!({
                "leaf": uid("leaf.spring"), "site": "demo-en",
                "base_version": versions["leaf.spring"],
            }),
        ),
        (
            "leaf_move",
            json!({ "leaf": uid("leaf.team"), "parent": uid("leaf.home") }),
        ),
        (
            "leaf_reorder",
            json!({ "leaf": uid("leaf.contact"), "position": "first" }),
        ),
        (
            "leaf_enable",
            json!({ "leaf": uid("leaf.team"), "site": "demo-nl" }),
        ),
        (
            "leaf_disable",
            json!({ "leaf": uid("leaf.services"), "site": "demo-nl" }),
        ),
        (
            "leaf_translate",
            json!({
                "leaf": uid("leaf.about"), "site": "demo-nl", "source": "demo-en",
                "mode": "replace", "base_version": about_nl_version,
            }),
        ),
        ("asset_create", json!({ "upload": staged })),
        (
            "asset_update",
            json!({ "asset": office, "base_version": office_version, "credit": "Schema" }),
        ),
        (
            "asset_move",
            json!({ "asset": office, "folder": "archive" }),
        ),
        ("folder_create", json!({ "folder": "press" })),
        ("folder_delete", json!({ "folder": "press" })),
        (
            "redirect_create",
            json!({ "site": "demo-en", "from": "/schema", "to": { "leaf": uid("leaf.about") } }),
        ),
        (
            "redirect_update",
            json!({ "redirect": uid("redirect.oldContact"), "type": 302 }),
        ),
        (
            "redirect_delete",
            json!({ "redirect": uid("redirect.aboutUs") }),
        ),
        ("leaf_delete", json!({ "leaf": uid("leaf.generated05") })),
        ("leaf_restore", json!({ "leaf": uid("leaf.generated05") })),
        (
            "asset_delete",
            json!({ "asset": uid("asset.unusedBanner") }),
        ),
        (
            "asset_restore",
            json!({ "asset": uid("asset.unusedBanner") }),
        ),
        ("trash_empty", json!({})),
    ] {
        let output = ada
            .dispatch_json(wire, input)
            .await
            .unwrap_or_else(|error| panic!("{wire}: {error}"));
        let entry = actions.get(wire).expect("registered");
        if let Err(error) = validate(wire, &entry.output_schema, &output) {
            panic!("the output of {wire} does not fit its output schema: {error}\n{output:#}");
        }
        checked.push(wire);
    }
    assert_eq!(checked.len(), actions.all().len());
    // Every change wrote one audit entry, emitted its own event and recorded one write; the move
    // also emitted one `RedirectCreated` for the automatic redirect it wrote.
    let events = app.events();
    assert_eq!(events.len(), 35);
    let automatic: Vec<Value> = events
        .iter()
        .map(ContentEvent::to_json)
        .filter(|event| event["event"] == "RedirectCreated" && event["origin"] == "automatic")
        .collect();
    assert_eq!(automatic.len(), 1, "{automatic:#?}");
    assert_eq!(automatic[0]["action"], "MoveLeaf");
    assert_eq!(automatic[0]["from"], "/about/team");
    assert_eq!(app.write_log().len(), 34);
}

#[laravel::test]
async fn the_leaf_actions_are_in_the_registry_with_the_meta_and_inputs() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    let create = actions.get("leaf_create").expect("registered");
    let meta = &create.meta;
    assert_eq!(
        (meta.name, meta.audit_code, meta.event, meta.title),
        ("CreateLeaf", "created", "LeafCreated", "Create a leaf")
    );
    assert_eq!(
        meta.needs,
        [oxleaf::action::Permission::Leaf(
            oxleaf::auth::LeafAction::Edit
        )]
    );
    assert!(!meta.user_only);
    assert_eq!([meta.cli, meta.mcp, meta.destructive], [true, true, false]);
    assert_eq!(
        actions
            .by_name("CreateLeaf")
            .map(|entry| entry.meta.wire_name),
        Some("leaf_create")
    );
    let schema = &create.input_schema;
    assert_eq!(
        property_keys(schema),
        [
            "site",
            "content_type",
            "parent",
            "position",
            "slug",
            "fields"
        ]
    );
    assert_eq!(schema["required"], json!(["site", "content_type"]));
    let properties = &schema["properties"];
    for handle in ["site", "content_type"] {
        assert_eq!(
            properties[handle]["maxLength"], 64,
            "{handle}: {properties:#}"
        );
        assert!(properties[handle]["pattern"].is_string(), "{handle}");
    }
    assert!(
        properties["parent"].to_string().contains("null"),
        "parent takes null: {properties:#}"
    );
    assert!(
        !properties["slug"].to_string().contains("null"),
        "slug takes no null: {properties:#}"
    );
    assert_eq!(properties["position"]["default"], "last", "{properties:#}");
    assert_eq!(properties["fields"]["type"], "object", "{properties:#}");
    assert_eq!(
        properties["fields"]["description"],
        "Field handle to stored value. The fields of each content type are in schema_describe."
    );
    // JSON `null` for `parent` is the root that fits the content type; for `slug` it is refused.
    let ada = app.as_user("ada");
    let root = ada
        .dispatch_json(
            "leaf_create",
            json!({ "site": "demo-en", "content_type": "settings", "parent": null }),
        )
        .await
        .expect("a settings leaf under /_data");
    assert_eq!(root["path"], "/_data/settings-2", "{root}");
    let error = ada
        .dispatch_json(
            "leaf_create",
            json!({ "site": "demo-en", "content_type": "settings", "slug": null }),
        )
        .await
        .expect_err("slug is not nullable");
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");

    let update = actions.get("leaf_update").expect("registered");
    let meta = &update.meta;
    assert_eq!(
        (meta.name, meta.audit_code, meta.event, meta.title),
        ("UpdateLeaf", "updated", "LeafUpdated", "Update a leaf")
    );
    assert_eq!(
        meta.needs,
        [
            oxleaf::action::Permission::Leaf(oxleaf::auth::LeafAction::Edit),
            oxleaf::action::Permission::Leaf(oxleaf::auth::LeafAction::Translate),
        ]
    );
    assert!(!meta.user_only);
    assert_eq!([meta.cli, meta.mcp, meta.destructive], [true, true, false]);
    let schema = &update.input_schema;
    assert_eq!(
        property_keys(schema),
        [
            "leaf",
            "site",
            "base_version",
            "fields",
            "slug",
            "autosave_run"
        ]
    );
    assert_eq!(schema["required"], json!(["leaf", "site", "base_version"]));
    let properties = &schema["properties"];
    assert_eq!(properties["leaf"]["format"], "uuid", "{properties:#}");
    assert_eq!(
        properties["autosave_run"]["format"], "uuid",
        "{properties:#}"
    );
    assert_eq!(properties["base_version"]["minimum"], 1, "{properties:#}");
    assert_eq!(properties["fields"]["type"], "object", "{properties:#}");
    assert_eq!(
        properties["fields"]["description"],
        "Field handle to stored value. The fields of each content type are in schema_describe."
    );
    for optional in ["fields", "slug", "autosave_run"] {
        assert!(
            !properties[optional].to_string().contains("null"),
            "{optional} takes no null: {properties:#}"
        );
    }

    let restore = actions.get("revision_restore").expect("registered");
    let meta = &restore.meta;
    assert_eq!(
        (meta.name, meta.audit_code, meta.event, meta.title),
        (
            "RestoreRevision",
            "restored",
            "RevisionRestored",
            "Restore a revision"
        )
    );
    assert_eq!(
        meta.needs,
        [oxleaf::action::Permission::Leaf(
            oxleaf::auth::LeafAction::Edit
        )]
    );
    assert!(!meta.user_only);
    assert_eq!([meta.cli, meta.mcp, meta.destructive], [true, true, false]);
    assert_eq!(
        actions
            .by_name("RestoreRevision")
            .map(|entry| entry.meta.wire_name),
        Some("revision_restore")
    );
    let schema = &restore.input_schema;
    assert_eq!(
        property_keys(schema),
        ["leaf", "site", "base_version", "revision"]
    );
    let mut required: Vec<&str> = schema["required"]
        .as_array()
        .expect("a required list")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    required.sort_unstable();
    assert_eq!(required, ["base_version", "leaf", "revision", "site"]);
    let properties = &schema["properties"];
    assert_eq!(properties["leaf"]["format"], "uuid", "{properties:#}");
    assert_eq!(properties["base_version"]["type"], "integer");
    assert_eq!(properties["base_version"]["minimum"], 1, "{properties:#}");
    assert_eq!(properties["revision"]["type"], "integer");
    assert_eq!(properties["revision"]["minimum"], 1, "{properties:#}");
    assert_eq!(properties["site"]["maxLength"], 64, "{properties:#}");
}

/// The `StaleVersion` error of AC-ACTION-77: version 8, by Eddie Editor, at the fixtures' now.
fn stale_by_eddie() -> Error {
    Error::new(
        ErrorKind::StaleVersion,
        "The working draft changed since version 7.",
        ErrorData::StaleVersion {
            current_version: oxleaf::storage::Version::new(8).expect("a version"),
            actor: oxleaf::audit::ActorRef {
                namespace: None,
                kind: oxleaf::audit::ActorKind::User,
                user: Some(oxleaf::id::UserId::from_uuid(fixture_id("user.eddie")).expect("an id")),
                name: Some("Eddie Editor".to_owned()),
                token: None,
                token_name: None,
            },
            at: "2026-12-01T12:00:00Z".parse().expect("a time"),
        },
    )
}

/// An `internal` error whose message names its cause, which no response may show.
fn broken() -> Error {
    Error::new(
        ErrorKind::Internal,
        "the database connection was refused",
        ErrorData::None,
    )
}

/// What the app reported, in order: the message of every error that reached the framework's
/// reporters, which is every failure the framework logs.
#[derive(Clone, Default)]
pub(crate) struct Reports(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl Reports {
    /// The messages reported since the last call.
    pub(crate) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().expect("the reports"))
    }

    /// The app's configuration of the error handler that records here every error the app
    /// reports (`Errors::report_all`): `builder.errors(reports.record())`.
    pub(crate) fn record(
        &self,
    ) -> impl Fn(&mut laravel::errors::Errors) + Send + Sync + 'static + use<> {
        let recorded = self.clone();
        move |errors| {
            let recorded = recorded.clone();
            errors.report_all(move |error| {
                recorded
                    .0
                    .lock()
                    .expect("the reports")
                    .push(error.to_string());
            });
        }
    }
}

/// `HarnessMini` with routes that fail with Oxleaf errors: through `into_http`, and for `/bare`
/// and `/bare-broken` through a bare `?`. `reports` records what the app reports. Debug mode is
/// off, so a page is the one a production app answers.
async fn failing_routes(reports: &Reports) -> TestApp {
    let app = crate::schemas::harness_mini::builder()
        .env("APP_DEBUG", "false")
        .routing(|routing| {
            routing.routes(|router| {
                router.get("/stale", || async {
                    Err::<&'static str, _>(stale_by_eddie().into_http())
                });
                router.get("/broken", || async {
                    Err::<&'static str, _>(broken().into_http())
                });
                router.get("/limited", || async {
                    let limited = Error::new(
                        ErrorKind::RateLimited,
                        "Too many calls; try again in 12 seconds.",
                        ErrorData::RateLimited {
                            retry_after_seconds: 12,
                        },
                    );
                    Err::<&'static str, _>(limited.into_http())
                });
                router.get("/bare", || async {
                    let failed: Result<&'static str, Error> = Err(stale_by_eddie());
                    Ok::<_, laravel::Error>(failed?)
                });
                router.get("/bare-broken", || async {
                    let failed: Result<&'static str, Error> = Err(broken());
                    Ok::<_, laravel::Error>(failed?)
                });
            });
        })
        .errors(reports.record())
        .build()
        .await;
    reports.take();
    app
}

/// The one line Oxleaf logs for the cause of [`broken`].
const BROKEN_CAUSE: &str = "oxleaf: internal error: the database connection was refused";

#[laravel::test]
async fn ac_action_77_into_http_gives_an_oxleaf_error_its_status_and_json_form() {
    use laravel::testing::MakesHttpRequests as _;
    let reports = Reports::default();
    let app = failing_routes(&reports).await;

    let stale = app
        .app()
        .get("/stale")
        .header("accept", "application/json")
        .await;
    stale.assert_status(409).assert_nothing_reported();
    assert_eq!(stale.json(), stale_by_eddie().to_json());
    assert_eq!(stale.header("content-type"), Some("application/json"));
    assert_eq!(reports.take(), Vec::<String>::new());

    // The cause is logged once, by Oxleaf; the framework reports no `oxleaf::Error`.
    let internal = app
        .app()
        .get("/broken")
        .header("accept", "application/json")
        .await;
    internal.assert_status(500).assert_not_reported::<Error>();
    assert_eq!(
        internal.json(),
        json!({ "error": { "kind": "internal", "message": "Internal error." } })
    );
    assert_eq!(reports.take(), vec![BROKEN_CAUSE.to_owned()]);

    // A request that does not expect JSON gets the framework's error page, without the payload.
    let page = app.app().get("/stale").header("accept", "text/html").await;
    page.assert_status(409).assert_nothing_reported();
    let body = page.text();
    assert!(!body.contains("stale_version"), "{body}");
    assert!(!body.contains("Eddie Editor"), "{body}");
    assert_eq!(reports.take(), Vec::<String>::new());
}

#[laravel::test]
async fn a_rate_limited_error_carries_retry_after_and_a_bare_question_mark_keeps_the_json_form() {
    use laravel::testing::MakesHttpRequests as _;
    let reports = Reports::default();
    let app = failing_routes(&reports).await;

    let limited = app
        .app()
        .get("/limited")
        .header("accept", "application/json")
        .await;
    limited.assert_status(429).assert_nothing_reported();
    assert_eq!(limited.header("retry-after"), Some("12"));
    assert_eq!(limited.json()["error"]["retry_after_seconds"], 12);
    // The header comes with the error whatever renders it.
    let page = app
        .app()
        .get("/limited")
        .header("accept", "text/html")
        .await;
    page.assert_status(429);
    assert_eq!(page.header("retry-after"), Some("12"));

    // A bare `?` gives the error no status of its own: the renderer still answers JSON with the
    // kind's status, and nothing is reported.
    let bare = app
        .app()
        .get("/bare")
        .header("accept", "application/json")
        .await;
    bare.assert_status(409).assert_nothing_reported();
    assert_eq!(bare.json(), stale_by_eddie().to_json());
    assert_eq!(reports.take(), Vec::<String>::new());

    // A page is the framework's 500, which Oxleaf logs once; the framework reports no
    // `oxleaf::Error`.
    let page = app.app().get("/bare").header("accept", "text/html").await;
    page.assert_status(500).assert_not_reported::<Error>();
    assert!(!page.text().contains("Eddie Editor"), "{}", page.text());
    let logged = reports.take();
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(
        logged[0].starts_with("oxleaf: an error reached the error handler without into_http()")
            && logged[0].contains("stale_version"),
        "{logged:?}"
    );

    // An `internal` error that a bare `?` brings unconcealed: its cause is logged once, by Oxleaf,
    // whether the answer is JSON or a page, and never reaches the client.
    let bare = app
        .app()
        .get("/bare-broken")
        .header("accept", "application/json")
        .await;
    bare.assert_status(500).assert_not_reported::<Error>();
    assert_eq!(
        bare.json(),
        json!({ "error": { "kind": "internal", "message": "Internal error." } })
    );
    assert_eq!(reports.take(), vec![BROKEN_CAUSE.to_owned()]);
    let page = app
        .app()
        .get("/bare-broken")
        .header("accept", "text/html")
        .await;
    page.assert_status(500).assert_not_reported::<Error>();
    assert!(!page.text().contains("refused"), "{}", page.text());
    assert_eq!(reports.take(), vec![BROKEN_CAUSE.to_owned()]);
}

/// A queued listener of the app on `AccountUpdated`. The queue fake records its job, so it never
/// runs.
#[laravel::event::listener(queued)]
pub async fn account_webhook(
    _event: laravel::event::Event<oxleaf::action::events::AccountUpdated>,
) {
}

#[laravel::test]
async fn ac_action_78_a_queued_listener_on_an_oxleaf_event_gets_one_job_that_carries_it() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .events(|events| {
            events.listen(account_webhook);
        })
        .build()
        .await;
    let queue = app.scope(async || laravel::queue::fake()).await;

    app.as_user("ada")
        .dispatch(oxleaf::auth::UpdateAccount {
            name: Some("Ada Lovelace".to_owned()),
            ..oxleaf::auth::UpdateAccount::default()
        })
        .await
        .expect("UpdateAccount");

    // `pushed` decodes each job as a worker decodes it.
    let jobs = queue.pushed::<laravel::event::Queued<account_webhook>>();
    assert_eq!(jobs.len(), 1, "one job of the queued listener");
    let ada = oxleaf::id::UserId::from_uuid(app.id("user.ada")).expect("an id");
    let event: &oxleaf::action::events::AccountUpdated = &jobs[0];
    assert_eq!(event.user, ada);
    assert_eq!(
        event.meta,
        oxleaf::action::EventMeta {
            action: "UpdateAccount".to_owned(),
            actor: Actor::User { user: ada },
            source: Source::Admin,
            at: "2026-12-01T12:00:00Z".parse().expect("a time"),
        }
    );
    assert_eq!(
        serde_json::to_value(event.meta.actor).expect("serializes"),
        json!({ "kind": "user", "user": ada })
    );
}

/// `ActionLab` with one more of its test actions registered.
async fn lab_with(register: fn(&mut oxleaf::Oxleaf)) -> TestApp {
    action_lab::app_from(
        TestApp::builder()
            .configure(move |ox| {
                action_lab::configure(ox);
                register(ox);
            })
            .user(action_lab::lab_editor()),
    )
    .await
}

#[laravel::test]
async fn ac_action_79_a_queued_job_of_a_failed_action_is_never_pushed() {
    let app = lab_with(|ox| {
        ox.action::<QueueNote>();
    })
    .await;
    let queue = app.scope(async || laravel::queue::fake()).await;

    let error = app
        .as_user("lab-editor")
        .dispatch(action_lab::queue(TouchMode::FailAfterWrite))
        .await
        .expect_err("QueueNote fails after its write");

    assert_eq!(error.kind, ErrorKind::Internal);
    queue.assert_nothing_pushed();

    app.as_user("lab-editor")
        .dispatch(action_lab::queue(TouchMode::Ok))
        .await
        .expect("QueueNote");

    let jobs = queue.pushed::<LabNoteJob>();
    assert_eq!(jobs.len(), 1, "one job, pushed after the commit");
    assert_eq!(jobs[0].leaf, action_lab::note());
}

#[laravel::test]
async fn ac_action_80_a_plain_query_in_the_steps_sees_the_actions_write() {
    let app = lab_with(|ox| {
        ox.action::<ProbeNote>();
    })
    .await;
    let v = action_lab::version(&app).await;
    let editor = app.as_user("lab-editor");

    let output = editor
        .dispatch(action_lab::probe_note(TouchMode::Ok))
        .await
        .expect("ProbeNote");
    let error = editor
        .dispatch(action_lab::probe_note(TouchMode::FailAfterWrite))
        .await
        .expect_err("ProbeNote fails after its write");

    let grown = |by: u64| v.get() + by;
    assert_eq!(output.version.get(), grown(1));
    assert_eq!(error.kind, ErrorKind::Internal);
    let probed: Vec<u64> = action_lab::PROBED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|read| u64::try_from(*read).expect("a version is positive"))
        .collect();
    assert_eq!(
        probed,
        [grown(1), grown(2)],
        "each query saw its action's write"
    );
    assert_eq!(
        action_lab::version(&app).await.get(),
        grown(1),
        "the failed write rolled back"
    );
}

/// Another package's after-commit work that fails once the action committed does not fail the
/// action: the framework's commit returns an `AfterCommitError`, which the dispatcher reports, and
/// the dispatch returns its success, because the data is committed. A client that got an error
/// would retry a committed action.
#[laravel::test]
async fn failing_after_commit_work_of_another_package_leaves_the_action_committed_and_successful() {
    let app = lab_with(|ox| {
        ox.action::<LateNote>();
    })
    .await;
    let v = action_lab::version(&app).await;

    let output = app
        .as_user("lab-editor")
        .dispatch(action_lab::late_note())
        .await
        .expect("the dispatch succeeds");

    assert_eq!(
        action_lab::LATE_RAN.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the failing after-commit work ran"
    );
    assert_eq!(output.version.get(), v.get() + 1);
    assert_eq!(
        action_lab::version(&app).await.get(),
        v.get() + 1,
        "the write is committed"
    );
}

/// The UUID string of a symbolic name.
fn uid(name: &str) -> String {
    fixture_id(name).to_string()
}

/// `leaf_get` as a user, with more input members.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn leaf_get(
    app: &TestApp,
    user: &str,
    leaf: &str,
    site: &str,
    more: Value,
) -> Result<Value, Error> {
    let mut input = json!({ "leaf": uid(leaf), "site": site });
    if let (Some(input), Some(more)) = (input.as_object_mut(), more.as_object()) {
        input.extend(more.clone());
    }
    app.as_user(user).read_json("leaf_get", input).await
}

/// `tree_list` as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn tree_list(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user).read_json("tree_list", input).await
}

/// `leaf_search` as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn leaf_search(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user).read_json("leaf_search", input).await
}

/// `leaf_list` as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn leaf_list(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user).read_json("leaf_list", input).await
}

/// The items of a page.
fn items(page: &Value) -> &Vec<Value> {
    page["items"].as_array().expect("items")
}

/// The titles of the items of a page, in order.
fn titles(page: &Value) -> Vec<&str> {
    items(page)
        .iter()
        .map(|item| item["title"].as_str().expect("a title"))
        .collect()
}

/// The items of a page as (title, site), in order.
fn titles_and_sites(page: &Value) -> Vec<(&str, &str)> {
    items(page)
        .iter()
        .map(|item| {
            (
                item["title"].as_str().expect("a title"),
                item["site"].as_str().expect("a site"),
            )
        })
        .collect()
}

/// The issues of an `InvalidInput` error, as (pointer, code).
fn issues_of(error: &Error) -> Vec<(String, String)> {
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    match &error.data {
        ErrorData::InvalidInput { issues } => issues
            .iter()
            .map(|issue| (issue.pointer.clone(), issue.code.clone()))
            .collect(),
        other => panic!("not an invalid_input payload: {other:?}"),
    }
}

/// The items of a page whose `leaf` is one of `names`, as those names; any other item panics.
fn item_names<'a>(page: &Value, names: &[&'a str]) -> Vec<&'a str> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            names
                .iter()
                .copied()
                .find(|name| item["leaf"] == uid(name))
                .unwrap_or_else(|| panic!("an unexpected item: {item}"))
        })
        .collect()
}

/// The payload of a `PermissionDenied` error: its permission and site.
fn denied(error: &Error) -> (Option<String>, Option<String>) {
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    match &error.data {
        ErrorData::PermissionDenied {
            permission, site, ..
        } => (permission.clone(), site.clone()),
        other => panic!("not a permission_denied payload: {other:?}"),
    }
}

/// The `resource` of a `NotFound` error.
fn not_found(error: &Error) -> String {
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    match &error.data {
        ErrorData::NotFound { resource, .. } => resource.clone(),
        other => panic!("not a not_found payload: {other:?}"),
    }
}

#[laravel::test]
async fn ac_action_10_a_failure_after_the_write_leaves_version_audit_events_and_log_unchanged() {
    let app = action_lab::app().await;
    let read = async || {
        app.as_user("lab-editor")
            .read_json(
                "leaf_get",
                json!({ "leaf": action_lab::note(), "site": action_lab::SITE }),
            )
            .await
            .expect("lab-editor may view the note")["version"]
            .clone()
    };
    let v = read().await;
    let audit_before = audit_total(&app).await;
    let log_before = app.write_log().len();

    let error = app
        .as_user("lab-editor")
        .dispatch(touch(TouchMode::FailAfterWrite))
        .await
        .expect_err("it fails after the write");

    assert_eq!(error.kind, ErrorKind::Internal, "{error}");
    assert_eq!(read().await, v);
    assert_eq!(audit_total(&app).await, audit_before);
    assert!(app.events().is_empty(), "{:?}", names(&app.events()));
    assert_eq!(app.write_log().len(), log_before);
}

#[laravel::test]
async fn ac_action_45_the_reads_write_no_audit_entry_event_or_log_entry_and_change_no_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = leaf_get(&app, "ada", "leaf.about", "demo-en", json!({}))
        .await
        .expect("ada may view it");

    for (name, input) in [
        ("schema_describe", json!({})),
        (
            "leaf_get",
            json!({ "leaf": uid("leaf.about"), "site": "demo-en" }),
        ),
        ("leaf_search", json!({ "q": "hello" })),
        ("tree_list", json!({ "site": "demo-en" })),
        ("leaf_list", json!({ "site": "demo-en", "panel": "news" })),
    ] {
        app.as_user("eddie")
            .read_json(name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }

    let audit = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada holds audit.view");
    assert_eq!(audit["total"], 10, "{audit:#}");
    assert_eq!(items(&audit).len(), 10);
    assert!(app.events().is_empty(), "{:?}", names(&app.events()));
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    // The app is in test mode, and the write log its endpoint serves is empty.
    let actions = app.request("GET", "/__oxleaf/test/actions").send().await;
    assert_eq!(actions.status, 200, "{}", actions.text());
    assert_eq!(actions.json(), json!([]));
    let after = leaf_get(&app, "ada", "leaf.about", "demo-en", json!({}))
        .await
        .expect("ada may view it");
    assert!(before["version"].is_u64(), "{before:#}");
    assert_eq!(after["version"], before["version"]);
}

#[laravel::test]
async fn ac_action_46_leaf_get_returns_the_draft_or_the_live_version_and_the_localizations() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let draft = leaf_get(
        &app,
        "eddie",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "variant": "draft" }),
    )
    .await
    .expect("eddie may view it");
    let live = leaf_get(
        &app,
        "eddie",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "variant": "live" }),
    )
    .await
    .expect("eddie may view it");

    assert_eq!(draft["fields"]["summary"], "Updated by the content agent.");
    assert_eq!(draft["status"], "changed");
    assert_eq!(live["fields"]["summary"], "Our first article.");
    assert!(draft["version"].is_u64(), "{draft:#}");
    assert_eq!(draft["version"], live["version"]);
    for detail in [&draft, &live] {
        let entries: Vec<(&Value, &Value)> = detail["localizations"]
            .as_array()
            .expect("localizations")
            .iter()
            .map(|entry| (&entry["site"], &entry["path"]))
            .collect();
        assert_eq!(
            entries,
            [
                (&json!("demo-en"), &json!("/news/hello-oxleaf")),
                (&json!("demo-nl"), &json!("/nieuws/hallo-oxleaf")),
            ]
        );
    }
}

#[laravel::test]
async fn ac_action_47_a_leaf_outside_the_readers_panels_or_sites_is_denied() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let nora = leaf_get(&app, "nora", "leaf.about", "demo-en", json!({}))
        .await
        .expect_err("About us is outside the News panel");
    let bob = leaf_get(&app, "bob", "leaf.helloOxleaf", "demo-en", json!({}))
        .await
        .expect_err("bob holds nothing on demo-en");

    denied(&nora);
    assert_eq!(denied(&bob).1.as_deref(), Some("demo-en"));
}

#[laravel::test]
async fn ac_action_49_a_leaf_without_a_document_on_the_site_is_returned_disabled() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let team = leaf_get(&app, "ada", "leaf.team", "demo-nl", json!({}))
        .await
        .expect("a leaf without a document is returned");

    assert_eq!(team["status"], "disabled");
    assert_eq!(team["fields"], Value::Null);
    assert_eq!(team["version"], Value::Null);
    assert_eq!(team["title"], "Team");
    assert_eq!(team["title_site"], "demo-en");
    assert_eq!(team["path"], Value::Null);
    assert_eq!(team["problems"], json!([]));
}

#[laravel::test]
async fn ac_action_50_leaf_get_lists_the_publish_problems_and_what_the_reader_may_do() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let notes = leaf_get(&app, "ada", "leaf.releaseNotes", "demo-en", json!({}))
        .await
        .expect("ada may view it");

    let problems = notes["problems"].as_array().expect("problems");
    assert!(
        problems.iter().any(|problem| problem["path"] == "category"
            && problem["key"] == "validation.required"
            && problem["tier"] == "publish"),
        "{problems:#?}"
    );
    let can = notes["can"].as_array().expect("can");
    assert!(can.contains(&json!("publish")), "{can:?}");
}

#[laravel::test]
async fn ac_action_51_nora_finds_what_her_panel_includes_and_not_about_us() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let about = leaf_search(&app, "nora", json!({ "site": "demo-en", "q": "about" }))
        .await
        .expect("nora may search demo-en");
    let hello = leaf_search(&app, "nora", json!({ "site": "demo-en", "q": "hello" }))
        .await
        .expect("nora may search demo-en");

    assert_eq!(about["total"], 0, "{about:#}");
    assert!(items(&about).is_empty(), "{about:#}");
    let item = items(&hello)
        .iter()
        .find(|item| item["leaf"] == uid("leaf.helloOxleaf"))
        .unwrap_or_else(|| panic!("no item for Hello Oxleaf: {hello:#}"));
    assert_eq!(item["site"], "demo-en");
    assert_eq!(item["path"], "/news/hello-oxleaf");
    assert_eq!(item["status"], "changed");
}

#[laravel::test]
async fn ac_action_52_the_category_picker_lists_every_category_by_title_for_nora() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = leaf_search(
        &app,
        "nora",
        json!({
            "site": "demo-en",
            "scope": "picker",
            "content_types": ["category"],
            "q": ""
        }),
    )
    .await
    .expect("nora may reference the leaves of demo");

    assert_eq!(page["total"], 3, "{page:#}");
    assert_eq!(titles(&page), ["Community", "Engineering", "Product"]);
}

#[laravel::test]
async fn ac_action_54_without_a_site_the_search_covers_every_site_the_reader_may_view() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let tess = leaf_search(&app, "tess", json!({ "q": "hallo" }))
        .await
        .expect("tess may search");
    let bob = leaf_search(&app, "bob", json!({ "q": "hello" }))
        .await
        .expect("bob may search");

    assert!(
        items(&tess)
            .iter()
            .any(|item| item["leaf"] == uid("leaf.helloOxleaf") && item["site"] == "demo-nl"),
        "{tess:#}"
    );
    assert_eq!(bob["total"], 0, "{bob:#}");
    assert!(items(&bob).is_empty(), "{bob:#}");
}

#[laravel::test]
async fn ac_action_55_the_children_of_home_in_order_with_has_children() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = tree_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "parent": uid("leaf.home") }),
    )
    .await
    .expect("ada may list the children");

    let titles: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["title"].as_str().expect("a title"))
        .collect();
    assert_eq!(
        titles,
        [
            "About us",
            "Services",
            "Contact",
            "Spring campaign",
            "Long page",
            "News",
            "Categories"
        ]
    );
    let item = |title: &str| {
        page["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|item| item["title"] == title)
            .cloned()
            .expect("an item")
    };
    assert_eq!(item("About us")["has_children"], true);
    assert_eq!(item("Contact")["has_children"], false);
}

#[laravel::test]
async fn ac_action_56_without_a_parent_the_tree_lists_the_home_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = tree_list(&app, "ada", json!({ "site": "demo-en" }))
        .await
        .expect("ada may list the tree");

    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["leaf"], uid("leaf.home"));
    assert_eq!(page["items"][0]["path"], "/");
}

#[laravel::test]
async fn ac_action_57_the_data_root_lists_the_menu_and_the_settings_without_urls() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = tree_list(&app, "ada", json!({ "site": "demo-en", "root": "data" }))
        .await
        .expect("ada may list the tree");

    assert_eq!(
        item_names(&page, &["leaf.mainMenu", "leaf.settings"]),
        ["leaf.mainMenu", "leaf.settings"]
    );
    for item in page["items"].as_array().expect("items") {
        assert_eq!(item["url"], Value::Null, "{item}");
    }
}

#[laravel::test]
async fn ac_action_58_a_parent_on_a_site_the_reader_cannot_see_or_of_another_group() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let demo = tree_list(
        &app,
        "bob",
        json!({ "site": "demo-en", "parent": uid("leaf.home") }),
    )
    .await
    .expect_err("bob holds nothing on demo-en");
    let brand_b = tree_list(
        &app,
        "bob",
        json!({ "site": "brand-b-en", "parent": uid("leaf.home") }),
    )
    .await
    .expect_err("leaf.home is not in the group of brand-b-en");

    assert_eq!(denied(&demo).1.as_deref(), Some("demo-en"));
    assert_eq!(not_found(&brand_b), "leaf");
}

#[laravel::test]
async fn ac_action_61_a_page_of_more_than_200_is_invalid_input_at_per_page() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = leaf_search(&app, "ada", json!({ "q": "a", "per_page": 201 }))
        .await
        .expect_err("per_page is at most 200");

    assert!(
        issues_of(&error).contains(&("/per_page".to_owned(), "range".to_owned())),
        "{error:?}"
    );
}

#[laravel::test]
async fn ac_action_76_run_json_runs_a_read_by_name_and_decodes_its_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let reads = app.resolve::<ReadRegistry>();
    let ada = app.as_user("ada").principal().clone();
    let about = uid("leaf.about");

    let found = reads
        .run_json(
            &ada,
            "leaf_get",
            json!({ "leaf": about, "site": "demo-en" }),
        )
        .await
        .expect("ada may view it");
    let unknown = reads
        .run_json(&ada, "no_such_read", json!({}))
        .await
        .expect_err("no such read");
    let extra = reads
        .run_json(
            &ada,
            "leaf_get",
            json!({ "leaf": about, "site": "demo-en", "foo": 1 }),
        )
        .await
        .expect_err("an unknown input field");

    assert!(found.is_object(), "{found}");
    assert_eq!(found["leaf"], about);
    assert_eq!(found["site"], "demo-en");
    assert_eq!(found["variant"], "draft");
    assert_eq!(found["status"], "published");
    assert_eq!(not_found(&unknown), "read");
    assert_eq!(
        first_issue(&extra),
        ("/foo".to_owned(), "unknown_field".to_owned())
    );
}

// What the read ACs stand on (no AC ID).

#[laravel::test]
async fn leaf_get_of_a_trashed_unknown_or_foreign_leaf_or_site_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let trashed = leaf_get(&app, "ada", "leaf.oldPromo", "demo-en", json!({}))
        .await
        .expect_err("in the trash");
    let unknown = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": "00000000-0000-4000-8000-00000000abcd", "site": "demo-en" }),
        )
        .await
        .expect_err("no such leaf");
    let site = leaf_get(&app, "ada", "leaf.about", "no-such-site", json!({}))
        .await
        .expect_err("no such site");

    assert_eq!(not_found(&trashed), "leaf");
    assert_eq!(not_found(&unknown), "leaf");
    assert_eq!(not_found(&site), "site");
}

#[laravel::test]
async fn leaf_get_returns_the_lifecycle_of_the_working_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let hello = leaf_get(&app, "ada", "leaf.helloOxleaf", "demo-en", json!({}))
        .await
        .expect("ada may view it");

    assert_eq!(hello["enabled"], true);
    assert_eq!(hello["variant"], "draft");
    assert_eq!(hello["slug"], "hello-oxleaf");
    assert!(
        hello["draft"]["revision"].as_u64().is_some_and(|n| n >= 1),
        "{hello:#}"
    );
    assert_eq!(hello["draft"]["updated_by"]["kind"], "token");
    assert!(hello["live"]["revision"].as_u64().is_some(), "{hello:#}");
    assert_eq!(hello["schedule"], Value::Null);
    assert_eq!(
        (&hello["publish_at"], &hello["unpublish_at"]),
        (&Value::Null, &Value::Null)
    );
    // The Administrator role allows every leaf action but `translate`.
    assert_eq!(
        hello["can"],
        json!(["view", "edit", "publish", "delete", "move"])
    );
    assert_eq!(
        hello["url"],
        format!(
            "{}/news/hello-oxleaf",
            app.resolve::<oxleaf::site::SiteRegistry>()
                .site("demo-en")
                .expect("demo-en")
                .origin()
        )
    );
    // The read form: every field of the content type, defaults filled.
    assert!(hello["fields"].get("seo").is_some(), "{hello:#}");
    let entry = &hello["localizations"][0];
    let keys: Vec<&str> = entry
        .as_object()
        .expect("an entry")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "site",
            "state",
            "slug",
            "path",
            "url",
            "disabled_via",
            "status"
        ]
    );
    assert_eq!(entry["state"], "enabled");

    // The live variant has no problems; `tess` translates on demo-nl only.
    let live = leaf_get(
        &app,
        "ada",
        "leaf.releaseNotes",
        "demo-en",
        json!({ "variant": "live" }),
    )
    .await
    .expect("ada may view it");
    assert_eq!(
        (&live["fields"], &live["problems"]),
        (&Value::Null, &json!([]))
    );
    let tess = leaf_get(&app, "tess", "leaf.about", "demo-nl", json!({}))
        .await
        .expect("tess may view it");
    assert_eq!(tess["can"], json!(["view", "translate"]));
}

#[laravel::test]
async fn reads_change_nothing_and_record_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = leaf_get(&app, "ada", "leaf.about", "demo-en", json!({}))
        .await
        .expect("ada may view it");

    for (name, input) in [
        (
            "leaf_get",
            json!({ "leaf": uid("leaf.about"), "site": "demo-en" }),
        ),
        (
            "tree_list",
            json!({ "site": "demo-en", "parent": uid("leaf.home") }),
        ),
        ("leaf_usages", json!({ "leaf": uid("leaf.contact") })),
        (
            "revision_list",
            json!({ "leaf": uid("leaf.about"), "site": "demo-en" }),
        ),
        (
            "revision_get",
            json!({ "leaf": uid("leaf.about"), "site": "demo-en", "revision": 1 }),
        ),
        (
            "presence_poll",
            json!({ "leaf": uid("leaf.about"), "site": "demo-en" }),
        ),
        ("leaf_search", json!({ "q": "hello" })),
        (
            "leaf_search",
            json!({ "site": "demo-nl", "scope": "picker", "status": "disabled" }),
        ),
        (
            "leaf_list",
            json!({ "site": "demo-en", "panel": "news", "q": "winter" }),
        ),
    ] {
        app.as_user("eddie")
            .read_json(name, input)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }

    assert!(app.events().is_empty());
    assert!(app.write_log().is_empty());
    let after = leaf_get(&app, "ada", "leaf.about", "demo-en", json!({}))
        .await
        .expect("ada may view it");
    assert_eq!(before["version"], after["version"]);
    let entries = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada holds audit.view")["total"]
        .clone();
    assert_eq!(entries, 10);
}

// What the search and the list panel read stand on (no AC ID).

#[laravel::test]
async fn leaf_search_ranks_by_tier_or_orders_by_title_as_sort_says() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let ranked = leaf_search(&app, "ada", json!({ "site": "demo-en", "q": "p" }))
        .await
        .expect("ada may search");
    let by_title = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "q": "p", "sort": "title" }),
    )
    .await
    .expect("ada may search");
    let everything = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "q": "", "per_page": 200 }),
    )
    .await
    .expect("ada may search");

    // "Product" starts with the query, "Long page" only has a word that does.
    assert_eq!(titles(&ranked), ["Product", "Long page"]);
    assert_eq!(ranked["total"], 2);
    assert_eq!(titles(&by_title), ["Long page", "Product"]);
    assert_eq!(by_title["total"], 2);
    // Without a query: every leaf of the site by title, and no `/_data` node.
    let all = titles(&everything);
    assert_eq!(everything["total"], json!(all.len()));
    let mut sorted = all.clone();
    sorted.sort_by_key(|title| oxleaf::search::key(title));
    assert_eq!(all, sorted);
    assert!(all.contains(&"Main menu") && all.contains(&"Generated article 22"));
    assert!(
        items(&everything)
            .iter()
            .all(|item| item["path"] != "/_data" && item["site"] == "demo-en"),
        "{everything:#}"
    );
}

#[laravel::test]
async fn leaf_search_filters_by_status_inside_the_statement() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let both = leaf_search(&app, "ada", json!({ "q": "oxleaf" }))
        .await
        .expect("ada may search");
    let published = leaf_search(&app, "ada", json!({ "q": "oxleaf", "status": "published" }))
        .await
        .expect("ada may search");
    let changed = leaf_search(
        &app,
        "ada",
        json!({ "q": "oxleaf", "status": "changed", "per_page": 1 }),
    )
    .await
    .expect("ada may search");
    let drafts = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "q": "", "status": "draft" }),
    )
    .await
    .expect("ada may search");
    let paged = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "q": "", "status": "draft", "per_page": 1, "page": 2 }),
    )
    .await
    .expect("ada may search");

    assert_eq!(both["total"], 2, "{both:#}");
    assert_eq!(titles_and_sites(&published), [("Hallo Oxleaf", "demo-nl")]);
    assert_eq!(published["total"], 1);
    assert_eq!(titles_and_sites(&changed), [("Hello Oxleaf", "demo-en")]);
    assert_eq!(changed["total"], 1);
    assert_eq!(titles(&drafts), ["Contact", "Release notes 0.1"]);
    assert_eq!(drafts["total"], 2);
    // The total counts the matches of the status, not a page cut after the fact.
    assert_eq!(titles(&paged), ["Release notes 0.1"]);
    assert_eq!(paged["total"], 2);
}

#[laravel::test]
async fn leaf_search_limits_the_hits_to_the_content_types() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let categories = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "content_types": ["category"] }),
    )
    .await
    .expect("ada may search");
    let pages = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "q": "p", "content_types": ["page"] }),
    )
    .await
    .expect("ada may search");
    let none = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "content_types": [] }),
    )
    .await
    .expect("ada may search");
    let unknown = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-en", "content_types": ["page", "newsletter"] }),
    )
    .await
    .expect_err("there is no content type newsletter");

    assert_eq!(titles(&categories), ["Community", "Engineering", "Product"]);
    assert!(
        items(&categories)
            .iter()
            .all(|item| item["content_type"] == "category"),
        "{categories:#}"
    );
    assert_eq!(titles(&pages), ["Long page"]);
    assert_eq!(pages["total"], 1);
    assert_eq!(none["total"], 0);
    assert_eq!(
        issues_of(&unknown),
        [(
            "/content_types/1".to_owned(),
            "unknown_content_type".to_owned()
        )]
    );
}

#[laravel::test]
async fn leaf_search_pages_through_a_ranked_result_without_gaps_or_repeats() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let search = async |page: u32, per_page: u32| {
        leaf_search(
            &app,
            "ada",
            json!({ "site": "demo-en", "q": "generated", "page": page, "per_page": per_page }),
        )
        .await
        .expect("ada may search")
    };

    let whole = search(1, 50).await;
    let second = search(2, 10).await;
    let third = search(3, 10).await;
    let past = search(4, 10).await;

    assert_eq!(whole["total"], 22);
    assert_eq!(items(&whole).len(), 22);
    for page in [&second, &third, &past] {
        assert_eq!(page["total"], 22, "{page:#}");
        assert_eq!(page["per_page"], 10);
    }
    assert_eq!(second["page"], 2);
    assert_eq!(items(&second)[..], items(&whole)[10..20]);
    assert_eq!(items(&third)[..], items(&whole)[20..22]);
    assert!(items(&past).is_empty());
}

#[laravel::test]
async fn leaf_search_refuses_an_unknown_site_a_site_without_view_and_a_picker_without_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let bob = leaf_search(&app, "bob", json!({ "site": "demo-en", "q": "hello" }))
        .await
        .expect_err("bob holds nothing on demo-en");
    let bob_picker = leaf_search(&app, "bob", json!({ "site": "demo-en", "scope": "picker" }))
        .await
        .expect_err("bob may access no site of demo");
    let unknown = leaf_search(&app, "ada", json!({ "site": "no-such-site" }))
        .await
        .expect_err("no such site");
    let picker = leaf_search(&app, "ada", json!({ "scope": "picker", "q": "a" }))
        .await
        .expect_err("the picker needs a site");
    let long = leaf_search(&app, "ada", json!({ "q": "a".repeat(201) }))
        .await
        .expect_err("q holds at most 200 characters");
    let page = leaf_search(&app, "ada", json!({ "page": 0 }))
        .await
        .expect_err("pages start at 1");

    assert_eq!(
        denied(&bob),
        (Some("view".to_owned()), Some("demo-en".to_owned()))
    );
    assert_eq!(denied(&bob_picker).1.as_deref(), Some("demo-en"));
    assert_eq!(not_found(&unknown), "site");
    assert_eq!(
        issues_of(&picker),
        [("/site".to_owned(), "missing".to_owned())]
    );
    assert_eq!(issues_of(&long), [("/q".to_owned(), "range".to_owned())]);
    assert_eq!(issues_of(&page), [("/page".to_owned(), "range".to_owned())]);
}

#[laravel::test]
async fn the_picker_lists_a_leaf_without_a_document_on_the_site_with_path_null() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let page = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-nl", "scope": "picker", "content_types": ["category"] }),
    )
    .await
    .expect("ada may reference the leaves of demo");
    let accessible = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-nl", "content_types": ["category"] }),
    )
    .await
    .expect("ada may search demo-nl");
    let community = leaf_search(
        &app,
        "ada",
        json!({ "site": "demo-nl", "scope": "picker", "q": "community" }),
    )
    .await
    .expect("ada may reference the leaves of demo");

    assert_eq!(titles(&page), ["Community", "Product", "Techniek"]);
    let placeholder = &items(&page)[0];
    assert_eq!(placeholder["leaf"], uid("leaf.catCommunity"));
    assert_eq!(placeholder["site"], "demo-nl");
    assert_eq!(placeholder["title_site"], "demo-en");
    assert_eq!(placeholder["path"], Value::Null);
    assert_eq!(placeholder["slug"], Value::Null);
    assert_eq!(placeholder["status"], "disabled");
    // The accessible scope lists documents only; the picker also finds a placeholder by its title.
    assert_eq!(titles(&accessible), ["Product", "Techniek"]);
    assert_eq!(
        item_names(&community, &["leaf.catCommunity"]),
        ["leaf.catCommunity"]
    );
}

#[laravel::test]
async fn reference_access_opens_the_picker_of_a_site_the_reader_may_not_view() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .user(oxleaf::testing::SeedUser {
            name: "Nel Dutch",
            email: "nel@oxleaf.test",
            admin_language: "nl",
            assignments: vec![("editor", "demo-nl", None)],
        })
        .build()
        .await;

    let picker = leaf_search(
        &app,
        "nel",
        json!({ "site": "demo-en", "scope": "picker", "content_types": ["category"] }),
    )
    .await
    .expect("nel may reference the leaves of demo");
    let accessible = leaf_search(&app, "nel", json!({ "site": "demo-en" }))
        .await
        .expect_err("nel may view nothing on demo-en");
    let everywhere = leaf_search(&app, "nel", json!({ "q": "product" }))
        .await
        .expect("nel may search her sites");

    assert_eq!(titles(&picker), ["Community", "Engineering", "Product"]);
    assert!(
        items(&picker).iter().all(|item| item["path"].is_string()),
        "{picker:#}"
    );
    assert_eq!(denied(&accessible).1.as_deref(), Some("demo-en"));
    assert_eq!(titles_and_sites(&everywhere), [("Product", "demo-nl")]);
}

#[laravel::test]
async fn a_search_by_title_over_several_sites_merges_them_by_title_position_and_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let search = async |input: Value| {
        leaf_search(&app, "ada", input)
            .await
            .expect("ada may search")
    };

    let whole = search(json!({ "content_types": ["category"] })).await;
    let second = search(json!({ "content_types": ["category"], "per_page": 2, "page": 2 })).await;
    let third = search(json!({ "content_types": ["category"], "per_page": 2, "page": 3 })).await;
    let past = search(json!({ "content_types": ["category"], "per_page": 2, "page": 4 })).await;
    let sorted = search(json!({ "q": "product", "sort": "title" })).await;

    assert_eq!(
        titles_and_sites(&whole),
        [
            ("Community", "demo-en"),
            ("Engineering", "demo-en"),
            ("Product", "demo-en"),
            ("Product", "demo-nl"),
            ("Techniek", "demo-nl"),
        ]
    );
    assert_eq!(whole["total"], 5);
    assert_eq!(
        titles_and_sites(&second),
        [("Product", "demo-en"), ("Product", "demo-nl")]
    );
    assert_eq!(titles_and_sites(&third), [("Techniek", "demo-nl")]);
    assert!(items(&past).is_empty());
    for page in [&second, &third, &past] {
        assert_eq!(page["total"], 5, "{page:#}");
    }
    assert_eq!(
        titles_and_sites(&sorted),
        [("Product", "demo-en"), ("Product", "demo-nl")]
    );
}

#[laravel::test]
async fn a_leaf_in_the_trash_is_never_a_search_hit() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let old_promo = uid("leaf.oldPromo");

    for (user, input) in [
        ("ada", json!({ "q": "old promo" })),
        ("ada", json!({ "q": "promo", "sort": "title" })),
        ("ada", json!({ "per_page": 200 })),
        (
            "ada",
            json!({ "site": "demo-en", "scope": "picker", "q": "promo" }),
        ),
        (
            "ada",
            json!({ "site": "demo-en", "scope": "picker", "per_page": 200 }),
        ),
        ("paula", json!({ "q": "old" })),
    ] {
        let page = leaf_search(&app, user, input.clone())
            .await
            .unwrap_or_else(|error| panic!("{input}: {error}"));
        assert!(
            items(&page).iter().all(|item| item["leaf"] != old_promo),
            "{input}: {page:#}"
        );
    }
}

#[laravel::test]
async fn leaf_list_gives_the_rows_of_the_news_panel_in_its_order_with_their_columns() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let first = leaf_list(&app, "ada", json!({ "site": "demo-en", "panel": "news" }))
        .await
        .expect("ada holds the news panel");
    let second = leaf_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "news", "page": 2 }),
    )
    .await
    .expect("ada holds the news panel");
    let hello = leaf_get(&app, "ada", "leaf.helloOxleaf", "demo-en", json!({}))
        .await
        .expect("ada may view it");

    assert_eq!(first["total"], 25);
    assert_eq!(
        (first["page"].clone(), first["per_page"].clone()),
        (json!(1), json!(20))
    );
    assert_eq!(items(&first).len(), 20);
    assert_eq!(
        &titles(&first)[..3],
        ["Release notes 0.1", "Hello Oxleaf", "Generated article 01"]
    );
    assert_eq!(second["total"], 25);
    assert_eq!(items(&second).len(), 5);
    assert_eq!(titles(&second).last(), Some(&"Generated article 22"));
    let row = &items(&first)[1];
    assert_eq!(row["leaf"], uid("leaf.helloOxleaf"));
    assert_eq!(row["path"], "/news/hello-oxleaf");
    assert_eq!(row["status"], "changed");
    assert_eq!(
        row["columns"],
        json!({
            "published_at": hello["fields"]["published_at"],
            "category": uid("leaf.catProduct"),
        })
    );
    assert!(row["columns"]["published_at"].is_string(), "{row:#}");
    assert_eq!(items(&first)[0]["columns"]["category"], Value::Null);
    assert!(row.get("fields").is_none(), "{row:#}");
}

#[laravel::test]
async fn leaf_list_sorts_searches_and_filters_inside_the_statement() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let list = async |more: Value| {
        let mut input = json!({ "site": "demo-en", "panel": "news" });
        if let (Some(input), Some(more)) = (input.as_object_mut(), more.as_object()) {
            input.extend(more.clone());
        }
        leaf_list(&app, "ada", input)
            .await
            .expect("ada holds the news panel")
    };

    let by_title = list(json!({ "sort": "title" })).await;
    let by_title_down = list(json!({ "sort": "-title" })).await;
    let by_category = list(json!({ "sort": "category", "per_page": 100 })).await;
    let winter = list(json!({ "q": "winter" })).await;
    let drafts = list(json!({ "status": "draft" })).await;
    let product_rows = list(json!({ "filters": { "category": uid("leaf.catProduct") } })).await;
    let engineering_page = list(
        json!({ "filters": { "category": uid("leaf.catEngineering") }, "per_page": 5, "page": 5 }),
    )
    .await;

    assert_eq!(titles(&by_title)[0], "Generated article 01");
    assert_eq!(titles(&by_title_down)[0], "Winter sale");
    assert_eq!(by_title["total"], 25);
    // By the category's title: Engineering before Product, the article without one last.
    let categories: Vec<&str> = titles(&by_category);
    assert_eq!(categories.len(), 25);
    assert!(
        categories[..22]
            .iter()
            .all(|title| title.starts_with("Generated article")),
        "{categories:?}"
    );
    let mut product: Vec<&str> = categories[22..24].to_vec();
    product.sort_unstable();
    assert_eq!(product, ["Hello Oxleaf", "Winter sale"]);
    assert_eq!(categories[24], "Release notes 0.1");
    assert_eq!(titles(&winter), ["Winter sale"]);
    assert_eq!(winter["total"], 1);
    assert_eq!(titles(&drafts), ["Release notes 0.1"]);
    assert_eq!(drafts["total"], 1);
    assert_eq!(titles(&product_rows), ["Hello Oxleaf", "Winter sale"]);
    assert_eq!(product_rows["total"], 2);
    assert_eq!(engineering_page["total"], 22);
    assert_eq!(
        titles(&engineering_page),
        ["Generated article 21", "Generated article 22"]
    );
}

#[laravel::test]
async fn leaf_list_lists_the_leaves_without_a_document_on_the_site_as_disabled() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let first = leaf_list(&app, "ada", json!({ "site": "demo-nl", "panel": "news" }))
        .await
        .expect("ada holds the news panel");
    let second = leaf_list(
        &app,
        "ada",
        json!({ "site": "demo-nl", "panel": "news", "page": 2 }),
    )
    .await
    .expect("ada holds the news panel");
    let disabled = leaf_list(
        &app,
        "ada",
        json!({ "site": "demo-nl", "panel": "news", "status": "disabled", "per_page": 100 }),
    )
    .await
    .expect("ada holds the news panel");

    assert_eq!(first["total"], 25);
    let rows: Vec<&Value> = items(&first).iter().chain(items(&second)).collect();
    assert_eq!(rows.len(), 25);
    let placeholders: Vec<&&Value> = rows
        .iter()
        .filter(|row| row["status"] == "disabled")
        .collect();
    assert_eq!(placeholders.len(), 23);
    for row in &placeholders {
        assert_eq!(row["columns"], json!({}), "{row:#}");
        assert_eq!(row["path"], Value::Null, "{row:#}");
        assert_eq!(row["title_site"], "demo-en", "{row:#}");
    }
    let hello = rows
        .iter()
        .find(|row| row["leaf"] == uid("leaf.helloOxleaf"))
        .expect("Hallo Oxleaf is listed");
    assert_eq!(hello["title"], "Hallo Oxleaf");
    assert_eq!(hello["status"], "published");
    assert_eq!(hello["columns"]["category"], uid("leaf.catProduct"));
    let notes = rows
        .iter()
        .find(|row| row["leaf"] == uid("leaf.releaseNotes"))
        .expect("Release notes 0.1 is listed");
    assert_eq!(notes["status"], "disabled");
    assert_eq!(notes["title"], "Release notes 0.1");
    assert_eq!(disabled["total"], 23);
}

#[laravel::test]
async fn leaf_list_refuses_what_the_panel_does_not_allow() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let list = async |input: Value| leaf_list(&app, "ada", input).await.expect_err("refused");

    let unknown_site = list(json!({ "site": "no-such-site", "panel": "news" })).await;
    let unknown_panel = list(json!({ "site": "demo-en", "panel": "nope" })).await;
    let tree = list(json!({ "site": "demo-en", "panel": "pages" })).await;
    let single = list(json!({ "site": "demo-en", "panel": "settings" })).await;
    let summary = list(json!({ "site": "demo-en", "panel": "news", "sort": "summary" })).await;
    let status = list(json!({ "site": "demo-en", "panel": "news", "sort": "-status" })).await;
    let filter = list(json!({
        "site": "demo-en", "panel": "news", "filters": { "published_at": "2026-11-21T08:30:00Z" }
    }))
    .await;
    let number = list(json!({
        "site": "demo-en", "panel": "news", "filters": { "category": 5 }
    }))
    .await;
    let not_an_id = list(json!({
        "site": "demo-en", "panel": "news", "filters": { "category": "product" }
    }))
    .await;
    let per_page = list(json!({ "site": "demo-en", "panel": "news", "per_page": 101 })).await;

    assert_eq!(not_found(&unknown_site), "site");
    assert_eq!(not_found(&unknown_panel), "panel");
    assert_eq!(issues_of(&tree), [("/panel".to_owned(), "enum".to_owned())]);
    assert_eq!(
        issues_of(&single),
        [("/panel".to_owned(), "enum".to_owned())]
    );
    assert_eq!(
        issues_of(&summary),
        [("/sort".to_owned(), "enum".to_owned())]
    );
    assert_eq!(
        issues_of(&status),
        [("/sort".to_owned(), "enum".to_owned())]
    );
    assert_eq!(
        issues_of(&filter),
        [(
            "/filters/published_at".to_owned(),
            "unknown_field".to_owned()
        )]
    );
    assert_eq!(
        issues_of(&number),
        [("/filters/category".to_owned(), "type".to_owned())]
    );
    assert_eq!(
        issues_of(&not_an_id),
        [("/filters/category".to_owned(), "format".to_owned())]
    );
    assert_eq!(
        issues_of(&per_page),
        [("/per_page".to_owned(), "range".to_owned())]
    );
}

#[laravel::test]
async fn leaf_list_needs_the_panel_on_the_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let news = leaf_list(&app, "nora", json!({ "site": "demo-en", "panel": "news" }))
        .await
        .expect("nora holds the news panel");
    let categories = leaf_list(
        &app,
        "nora",
        json!({ "site": "demo-en", "panel": "categories" }),
    )
    .await
    .expect_err("nora does not hold the categories panel");
    let bob = leaf_list(&app, "bob", json!({ "site": "demo-en", "panel": "news" }))
        .await
        .expect_err("bob holds nothing on demo-en");
    let brand_b = leaf_list(
        &app,
        "bob",
        json!({ "site": "brand-b-en", "panel": "news" }),
    )
    .await
    .expect("bob holds the news panel of brand-b-en");
    let ada = leaf_list(
        &app,
        "ada",
        json!({ "site": "demo-en", "panel": "categories" }),
    )
    .await
    .expect("ada holds every panel");

    assert_eq!(news["total"], 25);
    assert_eq!(
        denied(&categories),
        (Some("view".to_owned()), Some("demo-en".to_owned()))
    );
    assert_eq!(denied(&bob).1.as_deref(), Some("demo-en"));
    assert_eq!(brand_b["total"], 0);
    assert!(items(&brand_b).is_empty());
    // The panel's own sort is the title; it has no column besides title and status.
    assert_eq!(titles(&ada), ["Community", "Engineering", "Product"]);
    assert!(
        items(&ada).iter().all(|row| row["columns"] == json!({})),
        "{ada:#}"
    );
}

#[laravel::test]
async fn ac_action_33_an_unknown_content_type_is_invalid_input_at_content_type() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("eddie")
        .dispatch(oxleaf::editorial::CreateLeaf {
            site: oxleaf::action::Handle::new("demo-en").expect("a handle"),
            content_type: oxleaf::action::Handle::new("newsletter").expect("a handle"),
            parent: Some(uid("leaf.news").parse().expect("a leaf id")),
            position: None,
            slug: None,
            fields: serde_json::Map::new(),
        })
        .await
        .expect_err("newsletter is no content type");

    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    let ErrorData::InvalidInput { issues } = &error.data else {
        panic!("not an invalid_input payload: {error:?}");
    };
    assert!(
        issues
            .iter()
            .any(|issue| issue.pointer == "/content_type" && issue.code == "unknown_content_type"),
        "{issues:?}"
    );
}

#[laravel::test]
async fn ac_action_43_a_site_without_permission_is_denied_and_an_unknown_site_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input =
        |site: &str| json!({ "content_type": "page", "parent": null, "fields": {}, "site": site });

    let brand = app
        .as_user("tess")
        .dispatch_json("leaf_create", input("brand-b-en"))
        .await
        .expect_err("tess holds nothing on brand-b-en");
    let unknown = app
        .as_user("tess")
        .dispatch_json("leaf_create", input("no-such-site"))
        .await
        .expect_err("no such site");

    assert_eq!(denied(&brand).1.as_deref(), Some("brand-b-en"));
    assert_eq!(not_found(&unknown), "site");
    let top = tree_list(&app, "ada", json!({ "site": "brand-b-en" }))
        .await
        .expect("ada lists brand-b-en");
    assert_eq!(item_names(&top, &["leaf.bHome"]), ["leaf.bHome"]);
}

// The action layer through `UpdateLeaf` on the UX fixture: the order of the pipeline's errors, the
// error payloads, the decoding and schema of `leaf_update`, the audit entry, the event and the
// write log of a save.

/// The working draft's version of a leaf of the UX fixture on a site, as `user` reads it with
/// `leaf_get`: "the current version".
async fn current_version(app: &TestApp, user: &str, leaf: &str, site: &str) -> u64 {
    leaf_get(app, user, leaf, site, json!({}))
        .await
        .unwrap_or_else(|error| panic!("{user} reads {leaf} on {site}: {error}"))["version"]
        .as_u64()
        .expect("a version")
}

/// `UpdateLeaf` of a leaf of the UX fixture on a site with `fields`, based on `base`.
fn update_leaf(leaf: &str, site: &str, base: u64, fields: &Value) -> UpdateLeaf {
    UpdateLeaf {
        leaf: uid(leaf).parse().expect("a leaf id"),
        site: Handle::new(site).expect("a handle"),
        base_version: Version::new(base).expect("at least 1"),
        fields: Some(fields.as_object().cloned().expect("an object")),
        slug: None,
        autosave_run: None,
    }
}

/// The `UpdateLeaf` of AC-ACTION-06: `leaf.contact` (`demo-en`) with the title "Contact us",
/// based on `base`.
fn contact_us(base: u64) -> UpdateLeaf {
    update_leaf(
        "leaf.contact",
        "demo-en",
        base,
        &json!({ "title": "Contact us" }),
    )
}

/// A title of 121 characters: one over the limit of the title field.
fn too_long_title() -> Value {
    json!({ "title": "a".repeat(121) })
}

/// `audit_list` as `ada`, who holds `audit.view`.
async fn audit_page(app: &TestApp, input: Value) -> Value {
    app.as_user("ada")
        .read_json("audit_list", input)
        .await
        .expect("ada holds audit.view")
}

/// Every issue of an `InvalidInput` error, as (pointer, code).
fn issues(error: &Error) -> Vec<(String, String)> {
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    match &error.data {
        ErrorData::InvalidInput { issues } => issues
            .iter()
            .map(|issue| (issue.pointer.clone(), issue.code.clone()))
            .collect(),
        other => panic!("not an invalid_input payload: {other:?}"),
    }
}

/// The keys of a JSON object, sorted.
fn sorted_keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

#[laravel::test]
async fn ac_action_03_a_token_is_denied_what_its_owner_no_longer_holds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = uid("user.paula");
    let stored = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": paula }))
        .await
        .expect("ada reads paula");
    app.as_user("ada")
        .dispatch_json(
            "user_update",
            json!({
                "user": paula,
                "base_version": stored["version"],
                "assignments": [{ "role": "viewer", "scope": { "site_group": "demo" }, "panels": "all" }],
            }),
        )
        .await
        .expect("ada narrows paula to Viewer on demo");
    let v = current_version(&app, "ada", "leaf.helloOxleaf", "demo-en").await;

    // The token's scopes still name `edit` on demo-en; its owner no longer holds it.
    let error = app
        .as_token("token.contentAgent")
        .dispatch(update_leaf(
            "leaf.helloOxleaf",
            "demo-en",
            v,
            &json!({ "summary": "x" }),
        ))
        .await
        .expect_err("the token holds no more than its owner");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(
        current_version(&app, "ada", "leaf.helloOxleaf", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn ac_action_05_a_test_action_with_the_wire_name_of_update_leaf_stops_the_boot() {
    let failure = TestApp::builder()
        .configure(|ox| {
            action_lab::configure(ox);
            ox.action::<LabClash>();
        })
        .try_build()
        .await
        .err()
        .expect("the boot fails");

    assert!(
        failure
            .message
            .contains("duplicate action wire name: leaf_update"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_action_06_a_save_grows_the_version_by_one_and_leaf_get_returns_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    let output = app
        .as_user("eddie")
        .dispatch(contact_us(v))
        .await
        .expect("eddie saves contact");

    let output = serde_json::to_value(&output).expect("serializes");
    assert_eq!(output["version"], v + 1, "{output:#}");
    assert_eq!(output["status"], "draft");
    assert_eq!(output["synced_sites"], json!([]));
    let detail = leaf_get(&app, "eddie", "leaf.contact", "demo-en", json!({}))
        .await
        .expect("eddie reads contact");
    assert_eq!(detail["version"], v + 1);
    assert_eq!(detail["fields"]["title"], "Contact us");
}

#[laravel::test]
async fn ac_action_07_a_save_is_audited_with_its_actor_source_target_site_and_time() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    app.as_user("eddie")
        .dispatch(contact_us(v))
        .await
        .expect("eddie saves contact");

    let page = audit_page(&app, json!({})).await;
    assert_eq!(page["total"], 11);
    assert_eq!(page["items"].as_array().expect("items").len(), 11);
    let entry = &page["items"][0];
    assert_eq!(entry["code"], "updated", "{entry:#}");
    assert_eq!(entry["action"], "UpdateLeaf");
    assert_eq!(
        entry["actor"],
        json!({ "kind": "user", "user": uid("user.eddie"), "name": "Eddie Editor" })
    );
    assert_eq!(entry["source"], "admin");
    assert_eq!(entry["target"]["kind"], "leaf");
    assert_eq!(entry["target"]["id"], uid("leaf.contact"));
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(entry["at"], oxleaf::testing::FIXTURE_NOW);
}

#[laravel::test]
async fn ac_action_08_a_principal_without_edit_is_denied_before_its_values_are_validated() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "ada", "leaf.about", "demo-en").await;

    // `tess` views demo-en and edits nothing there; the title is one character too long.
    let error = app
        .as_user("tess")
        .dispatch(update_leaf("leaf.about", "demo-en", v, &too_long_title()))
        .await
        .expect_err("tess may not save on demo-en");
    let invalid = app
        .as_user("ada")
        .dispatch(update_leaf("leaf.about", "demo-en", v, &too_long_title()))
        .await
        .expect_err("the title is too long");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(invalid.kind, ErrorKind::ValidationFailed, "{invalid}");
    assert_eq!(
        current_version(&app, "ada", "leaf.about", "demo-en").await,
        v
    );
}

/// The state and the call of AC-ACTION-09: `eddie` saved "Contact us" at `v`, then saves a title
/// that is too long at `v` again. Returns `v` and the second result's error.
async fn stale_contact(app: &TestApp) -> (u64, Error) {
    let v = current_version(app, "eddie", "leaf.contact", "demo-en").await;
    let eddie = app.as_user("eddie");
    eddie.dispatch(contact_us(v)).await.expect("the first save");
    let error = eddie
        .dispatch(update_leaf("leaf.contact", "demo-en", v, &too_long_title()))
        .await
        .expect_err("the second save is based on an old version");
    (v, error)
}

#[laravel::test]
async fn ac_action_09_a_stale_version_is_refused_before_the_values_are_validated() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let (v, error) = stale_contact(&app).await;

    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    let ErrorData::StaleVersion {
        current_version, ..
    } = &error.data
    else {
        panic!("not a stale_version payload: {error:?}");
    };
    assert_eq!(current_version.get(), v + 1);
    // At the current version the same title is refused by the save tier.
    let invalid = app
        .as_user("eddie")
        .dispatch(update_leaf(
            "leaf.contact",
            "demo-en",
            v + 1,
            &too_long_title(),
        ))
        .await
        .expect_err("the title is too long");
    assert_eq!(invalid.kind, ErrorKind::ValidationFailed, "{invalid}");
}

#[laravel::test]
async fn ac_action_21_the_json_form_of_a_stale_version_carries_the_version_writer_and_time() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let (v, error) = stale_contact(&app).await;

    let json = error.to_json();

    assert_eq!(sorted_keys(&json), ["error"], "{json:#}");
    let body = &json["error"];
    assert_eq!(
        sorted_keys(body),
        ["actor", "at", "current_version", "kind", "message"],
        "{json:#}"
    );
    assert_eq!(body["kind"], "stale_version");
    assert!(
        body["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty()),
        "{json:#}"
    );
    assert_eq!(body["current_version"], v + 1);
    assert_eq!(
        body["actor"],
        json!({ "kind": "user", "user": uid("user.eddie"), "name": "Eddie Editor" })
    );
    assert_eq!(body["at"], "2026-12-01T12:00:00Z");
}

#[laravel::test]
async fn ac_action_22_an_unknown_leaf_is_not_found_and_a_site_without_permission_denied() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let unknown = "00000000-0000-4000-8000-00000000abcd";

    let missing = app
        .as_user("eddie")
        .dispatch(UpdateLeaf {
            leaf: unknown.parse().expect("a leaf id"),
            site: Handle::new("demo-en").expect("a handle"),
            base_version: Version::FIRST,
            fields: Some(serde_json::Map::new()),
            slug: None,
            autosave_run: None,
        })
        .await
        .expect_err("no such leaf");
    let bob = app
        .as_user("bob")
        .dispatch(update_leaf("leaf.about", "demo-en", 1, &json!({})))
        .await
        .expect_err("bob holds nothing on demo-en");

    assert_eq!(missing.kind, ErrorKind::NotFound, "{missing}");
    let ErrorData::NotFound { resource, id } = &missing.data else {
        panic!("not a not_found payload: {missing:?}");
    };
    assert_eq!(resource, "leaf");
    assert_eq!(id.as_deref(), Some(unknown));
    assert_eq!(denied(&bob).1.as_deref(), Some("demo-en"));
}

#[laravel::test]
async fn ac_action_28_the_input_schema_of_leaf_update() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    let schema = &actions
        .get("leaf_update")
        .expect("leaf_update is registered")
        .input_schema;

    let mut required: Vec<&str> = schema["required"]
        .as_array()
        .expect("a required list")
        .iter()
        .map(|key| key.as_str().expect("a key"))
        .collect();
    required.sort_unstable();
    assert_eq!(required, ["base_version", "leaf", "site"], "{schema:#}");
    assert_eq!(
        sorted_keys(&schema["properties"]),
        [
            "autosave_run",
            "base_version",
            "fields",
            "leaf",
            "site",
            "slug"
        ]
    );
    let properties = &schema["properties"];
    assert_eq!(properties["leaf"]["format"], "uuid", "{properties:#}");
    assert_eq!(properties["base_version"]["type"], "integer");
    assert_eq!(properties["base_version"]["minimum"], 1);
}

#[laravel::test]
async fn ac_action_29_an_input_without_site_has_one_missing_issue_at_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({ "leaf": uid("leaf.contact"), "base_version": 1, "fields": {} }),
        )
        .await
        .expect_err("site is required");

    assert_eq!(issues(&error), [("/site".to_owned(), "missing".to_owned())]);
}

#[laravel::test]
async fn ac_action_30_a_key_leaf_update_does_not_have_is_an_unknown_field() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": uid("leaf.contact"),
                "site": "demo-en",
                "base_version": 1,
                "fields": {},
                "foo": 1
            }),
        )
        .await
        .expect_err("foo is no input field");

    let found = issues(&error);
    assert!(
        found.contains(&("/foo".to_owned(), "unknown_field".to_owned())),
        "{found:?}"
    );
}

#[laravel::test]
async fn ac_action_31_a_base_version_given_as_a_string_is_a_type_issue() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": uid("leaf.contact"),
                "site": "demo-en",
                "base_version": "1",
                "fields": {}
            }),
        )
        .await
        .expect_err("base_version is a number");

    let found = issues(&error);
    assert!(
        found.contains(&("/base_version".to_owned(), "type".to_owned())),
        "{found:?}"
    );
}

#[laravel::test]
async fn ac_action_32_an_unknown_field_handle_is_a_save_problem_not_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.helloOxleaf", "demo-en").await;

    let error = app
        .as_user("eddie")
        .dispatch(update_leaf(
            "leaf.helloOxleaf",
            "demo-en",
            v,
            &json!({ "titel": "Hallo" }),
        ))
        .await
        .expect_err("titel is no field of an article");

    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    let json = error.to_json();
    let problems = json["error"]["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert_eq!(problems[0]["path"], "titel");
    assert_eq!(problems[0]["key"], "validation.unknownField");
    assert_eq!(problems[0]["tier"], "save");
    assert_eq!(
        current_version(&app, "eddie", "leaf.helloOxleaf", "demo-en").await,
        v
    );
}

#[laravel::test]
async fn ac_action_34_a_save_replaces_only_the_fields_it_names() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.helloOxleaf", "demo-en").await;

    app.as_user("eddie")
        .dispatch(update_leaf(
            "leaf.helloOxleaf",
            "demo-en",
            v,
            &json!({ "summary": "Only the summary." }),
        ))
        .await
        .expect("eddie saves the summary");

    let detail = leaf_get(&app, "ada", "leaf.helloOxleaf", "demo-en", json!({}))
        .await
        .expect("ada reads the article");
    let fields = &detail["fields"];
    assert_eq!(fields["summary"], "Only the summary.", "{fields:#}");
    assert_eq!(fields["title"], "Hello Oxleaf");
    assert_eq!(fields["reading_time"], 3);
    assert_eq!(fields["author_email"], "ada@oxleaf.test");
}

#[laravel::test]
async fn ac_action_35_a_translator_who_changes_a_shared_field_is_denied_edit() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "tess", "leaf.helloOxleaf", "demo-nl").await;

    let error = app
        .as_user("tess")
        .dispatch(update_leaf(
            "leaf.helloOxleaf",
            "demo-nl",
            v,
            &json!({ "featured": false }),
        ))
        .await
        .expect_err("featured is shared");

    assert_eq!(
        denied(&error),
        (Some("edit".to_owned()), Some("demo-nl".to_owned()))
    );
    for site in ["demo-nl", "demo-en"] {
        let detail = leaf_get(&app, "ada", "leaf.helloOxleaf", site, json!({}))
            .await
            .expect("ada reads the article");
        assert_eq!(detail["fields"]["featured"], true, "{site}");
    }
}

#[laravel::test]
async fn ac_action_66_a_save_emits_one_leaf_updated_event() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    app.as_user("eddie")
        .dispatch(contact_us(v))
        .await
        .expect("eddie saves contact");

    let events = app.events();
    assert_eq!(names(&events), ["LeafUpdated"]);
    let event = events[0].to_json();
    for (key, value) in [
        ("event", json!("LeafUpdated")),
        ("action", json!("UpdateLeaf")),
        (
            "actor",
            json!({ "kind": "user", "user": uid("user.eddie") }),
        ),
        ("source", json!("admin")),
        ("at", json!("2026-12-01T12:00:00Z")),
        ("leaf", json!(uid("leaf.contact"))),
        ("site", json!("demo-en")),
        ("version", json!(v + 1)),
        ("autosave", json!(false)),
        ("synced_sites", json!([])),
    ] {
        assert_eq!(event[key], value, "{key}: {event:#}");
    }
}

/// Whether [`refuse_leaf_updated`] ran.
static REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A listener of the app on `LeafUpdated` that returns an error.
async fn refuse_leaf_updated(_event: laravel::event::Event<LeafUpdated>) -> laravel::Result<()> {
    REFUSED.store(true, std::sync::atomic::Ordering::SeqCst);
    Err(laravel::Error::msg("a listener of LeafUpdated fails"))
}

#[laravel::test]
async fn ac_action_67_a_listener_that_fails_changes_nothing() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .events(|events| {
            events.listen(refuse_leaf_updated);
        })
        .build()
        .await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    let output = app.as_user("eddie").dispatch(contact_us(v)).await;

    assert!(output.is_ok(), "{output:?}");
    assert!(
        REFUSED.load(std::sync::atomic::Ordering::SeqCst),
        "the listener ran"
    );
    let detail = leaf_get(&app, "ada", "leaf.contact", "demo-en", json!({}))
        .await
        .expect("ada reads contact");
    assert_eq!(detail["fields"]["title"], "Contact us");
    assert_eq!(audit_page(&app, json!({})).await["total"], 11);
}

/// The version [`read_after_update`] read.
static READ_VERSION: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

/// A listener of the app on `LeafUpdated` that reads `leaf_get` for the event's leaf and site as
/// `ada` and keeps the version it gets.
async fn read_after_update(
    event: laravel::event::Event<LeafUpdated>,
    reads: laravel::container::Inject<ReadRegistry>,
) -> laravel::Result<()> {
    let ada = oxleaf::id::UserId::from_uuid(fixture_id("user.ada")).expect("never nil");
    let detail = reads
        .run_json(
            &Principal::admin(ada),
            "leaf_get",
            json!({ "leaf": event.leaf, "site": event.site }),
        )
        .await
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    *READ_VERSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(detail["version"].clone());
    Ok(())
}

#[laravel::test]
async fn ac_action_68_a_listener_reads_the_state_the_action_committed() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .events(|events| {
            events.listen(read_after_update);
        })
        .build()
        .await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    let output = app
        .as_user("eddie")
        .dispatch(contact_us(v))
        .await
        .expect("eddie saves contact");

    let read = READ_VERSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .expect("the listener read leaf_get");
    let events = app.events();
    assert_eq!(names(&events), ["LeafUpdated"]);
    assert_eq!(read, events[0].to_json()["version"]);
    assert_eq!(read, json!(output.version.get()));
    assert_eq!(read, json!(v + 1));
}

#[laravel::test]
async fn ac_action_70_the_actions_endpoint_returns_the_write_log_entry_of_a_save() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;
    app.as_user("eddie")
        .dispatch(contact_us(v))
        .await
        .expect("eddie saves contact");

    let response = app.request("GET", "/__oxleaf/test/actions").send().await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.json(),
        json!([{
            "action": "UpdateLeaf",
            "actor": { "kind": "user", "user": uid("user.eddie") },
            "source": "admin",
            "leafId": uid("leaf.contact"),
            "site": "demo-en",
            "at": "2026-12-01T12:00:00Z"
        }])
    );
}

#[laravel::test]
async fn ac_action_73_without_test_mode_the_write_log_keeps_nothing() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_TEST_MODE", "0")
        .build()
        .await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    let output = app.as_user("eddie").dispatch(contact_us(v)).await;

    assert!(output.is_ok(), "{output:?}");
    assert!(
        app.resolve::<WriteLog>().entries().is_empty(),
        "{:?}",
        app.resolve::<WriteLog>().entries()
    );
}

#[laravel::test]
async fn ac_action_75_an_input_without_fields_and_slug_is_a_missing_issue_at_the_root() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    let error = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({ "leaf": uid("leaf.contact"), "site": "demo-en", "base_version": v }),
        )
        .await
        .expect_err("nothing to save");

    let found = issues(&error);
    assert!(
        found.contains(&(String::new(), "missing".to_owned())),
        "{found:?}"
    );
    assert_eq!(
        current_version(&app, "eddie", "leaf.contact", "demo-en").await,
        v
    );
}

// One `UpdateLeaf` on the three channels, each on a fresh UX fixture: `eddie` with the source
// `admin` through the dispatcher, `eddie` through the CLI (the generated command, run in the app's
// process), and `token.contentAgent` through MCP (`tools/call` on `/mcp`).

/// What one channel answered: the output, or the error's JSON members; and for the CLI its exit
/// code.
struct Answer {
    outcome: Result<Value, Value>,
    exit_code: Option<i32>,
}

/// Three fresh UX fixtures and `v`, the current version of `leaf.helloOxleaf` (`demo-en`), which is
/// the same on all three: as `eddie` reads it on the first two and the agent on the third.
async fn three_fixtures() -> ([TestApp; 3], u64) {
    let apps = [
        TestApp::fixture(Fixture::Ux).await,
        TestApp::fixture(Fixture::Ux).await,
        TestApp::fixture(Fixture::Ux).await,
    ];
    let v = current_version(&apps[0], "eddie", "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(
        current_version(&apps[1], "eddie", "leaf.helloOxleaf", "demo-en").await,
        v
    );
    assert_eq!(
        crate::mcp::agent_version(&apps[2], FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en")
            .await,
        v
    );
    (apps, v)
}

/// `UpdateLeaf` on `leaf.helloOxleaf` (`demo-en`) at `v` with `fields` on the three channels, one
/// app each.
async fn on_three_channels(apps: &[TestApp; 3], v: u64, fields: &Value) -> [Answer; 3] {
    let admin = apps[0]
        .as_user("eddie")
        .dispatch(update_leaf("leaf.helloOxleaf", "demo-en", v, fields))
        .await
        .map(|saved| serde_json::to_value(saved).expect("serializes"))
        .map_err(|error| error.to_json()["error"].clone());

    let args = leaf_update_args(
        &apps[1],
        Some("eddie@oxleaf.test"),
        "leaf.helloOxleaf",
        "demo-en",
        v,
        &fields.to_string(),
    );
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = apps[1].command(&args).await;
    let cli = if output.exit_code == 0 {
        assert!(output.stderr.is_empty(), "{output:?}");
        Ok(one_json_line(&output.stdout))
    } else {
        assert!(output.stdout.is_empty(), "{output:?}");
        Err(one_json_line(&output.stderr)["error"].clone())
    };

    let response = call_tool(
        &apps[2],
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        update_arguments(&apps[2], "leaf.helloOxleaf", "demo-en", v, fields.clone()),
    )
    .await;
    assert_eq!(response.http_status, Some(200), "{:#}", response.message);
    let mcp = if result(&response)["isError"] == false {
        Ok(structured(&response))
    } else {
        Err(tool_error(&response))
    };

    [
        Answer {
            outcome: admin,
            exit_code: None,
        },
        Answer {
            outcome: cli,
            exit_code: Some(output.exit_code),
        },
        Answer {
            outcome: mcp,
            exit_code: None,
        },
    ]
}

#[laravel::test]
async fn ac_action_15_a_save_is_the_same_on_the_admin_the_cli_and_mcp() {
    let (apps, v) = three_fixtures().await;

    let answers =
        on_three_channels(&apps, v, &json!({ "summary": "Same on every channel." })).await;

    let outputs: Vec<&Value> = answers
        .iter()
        .map(|answer| {
            answer
                .outcome
                .as_ref()
                .unwrap_or_else(|error| panic!("the save failed: {error:#}"))
        })
        .collect();
    assert_eq!(outputs[0]["version"], v + 1, "{:#}", outputs[0]);
    assert_eq!(outputs[1], outputs[0]);
    assert_eq!(outputs[2], outputs[0]);
    assert_eq!(answers[1].exit_code, Some(0));

    let mut details = Vec::new();
    let mut entries = Vec::new();
    for app in &apps {
        details.push(
            leaf_get(app, "ada", "leaf.helloOxleaf", "demo-en", json!({}))
                .await
                .expect("ada reads hello"),
        );
        entries.push(audit_page(app, json!({})).await["items"][0].clone());
    }
    assert_eq!(details[0]["version"], v + 1);
    assert_eq!(
        details[0]["fields"]["summary"], "Same on every channel.",
        "{:#}",
        details[0]
    );
    for detail in &details[1..] {
        assert_eq!(detail["fields"], details[0]["fields"]);
        assert_eq!(detail["version"], details[0]["version"]);
    }
    assert_eq!(entries[0]["code"], "updated", "{:#}", entries[0]);
    assert_eq!(entries[0]["action"], "UpdateLeaf");
    assert_eq!(entries[0]["target"]["id"], uid("leaf.helloOxleaf"));
    assert_eq!(entries[0]["site"], "demo-en");
    assert!(entries[0]["details"].is_object(), "{:#}", entries[0]);
    let sources: Vec<&Value> = entries.iter().map(|entry| &entry["source"]).collect();
    assert_eq!(sources, [&json!("admin"), &json!("cli"), &json!("mcp")]);
    let eddie = json!({ "kind": "user", "user": uid("user.eddie"), "name": "Eddie Editor" });
    assert_eq!(entries[0]["actor"], eddie);
    assert_eq!(entries[1]["actor"], eddie);
    assert_eq!(entries[2]["actor"]["kind"], "token", "{:#}", entries[2]);
    assert_eq!(entries[2]["actor"]["token"], uid("token.contentAgent"));
    // Without the actor and the source the three entries are equal: code, action, target, site,
    // site group, details and time.
    let rest = |entry: &Value| {
        let mut entry = entry.clone();
        let object = entry.as_object_mut().expect("an object");
        object.remove("actor");
        object.remove("source");
        entry
    };
    assert_eq!(rest(&entries[1]), rest(&entries[0]));
    assert_eq!(rest(&entries[2]), rest(&entries[0]));
}

#[laravel::test]
async fn ac_action_16_a_save_tier_problem_is_the_same_on_the_admin_the_cli_and_mcp() {
    let (apps, v) = three_fixtures().await;

    let answers = on_three_channels(&apps, v, &json!({ "summary": "a".repeat(301) })).await;

    let errors: Vec<&Value> = answers
        .iter()
        .map(|answer| {
            answer
                .outcome
                .as_ref()
                .err()
                .unwrap_or_else(|| panic!("the save succeeded: {:?}", answer.outcome))
        })
        .collect();
    for error in &errors {
        assert_eq!(error["kind"], "validation_failed", "{error:#}");
    }
    assert_eq!(answers[1].exit_code, Some(7));
    assert_eq!(
        errors[0]["problems"],
        json!([{ "path": "summary", "key": "validation.maxLength", "args": { "max": 300 }, "tier": "save" }])
    );
    assert_eq!(errors[1]["problems"], errors[0]["problems"]);
    assert_eq!(errors[2]["problems"], errors[0]["problems"]);
    for app in &apps {
        assert_eq!(
            current_version(app, "ada", "leaf.helloOxleaf", "demo-en").await,
            v
        );
    }
}

/// The message of the boot failure of an app of `ActionLabExt` built with `configure`.
async fn kit_boot_failure(configure: fn(&mut oxleaf::Oxleaf)) -> String {
    action_lab_ext::builder_with(configure)
        .try_build()
        .await
        .err()
        .expect("the boot fails")
        .message
}

/// The `PermissionDenied` payload of an error, as (permission, reason).
fn denial(error: &Error) -> (Option<String>, Option<String>) {
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    match &error.data {
        ErrorData::PermissionDenied {
            permission, reason, ..
        } => (permission.clone(), reason.clone()),
        other => panic!("not a permission_denied payload: {other:?}"),
    }
}

#[laravel::test]
async fn ac_action_81_extension_entries_carry_their_namespace_and_oxleafs_carry_none() {
    let app = action_lab_ext::app().await;
    let actions = app.resolve::<ActionRegistry>();
    let reads = app.resolve::<ReadRegistry>();

    for wire_name in ["kit_stamp_create", "kit_stamp_refund"] {
        let entry = actions.get(wire_name).expect("an extension action");
        assert_eq!(entry.namespace, Some("kit"), "{wire_name}");
    }
    assert_eq!(
        actions.get("note_touch").expect("TouchNote").namespace,
        None
    );
    let mut catalogue = 0;
    for entry in actions.all() {
        if !entry.meta.wire_name.starts_with("kit_") {
            assert_eq!(entry.namespace, None, "{}", entry.meta.wire_name);
            catalogue += 1;
        }
    }
    // Oxleaf's catalogue so far and `TouchNote`.
    assert!(catalogue > 1, "{catalogue}");
    assert_eq!(
        reads
            .get("kit_stamp_list")
            .expect("the extension read")
            .namespace,
        Some("kit")
    );
    for entry in reads.all() {
        if entry.meta.name != "kit_stamp_list" {
            assert_eq!(entry.namespace, None, "{}", entry.meta.name);
        }
    }
    // Both registries stay sorted with the extension's entries among Oxleaf's.
    let wire_names: Vec<&str> = actions.all().iter().map(|e| e.meta.wire_name).collect();
    assert!(wire_names.is_sorted(), "{wire_names:?}");
    let read_names: Vec<&str> = reads.all().iter().map(|e| e.meta.name).collect();
    assert!(read_names.is_sorted(), "{read_names:?}");
}

#[laravel::test]
async fn ac_action_82_namespaces_are_unique_valid_and_not_reserved() {
    use action_lab_ext::{KIT_AGAIN, KIT_BAD_NAMESPACE, KIT_USERS_NAMESPACE, KitWith};

    let duplicate = kit_boot_failure(|ox| {
        action_lab_ext::configure(ox);
        ox.extension::<KitWith<KIT_AGAIN>>();
    })
    .await;
    assert!(
        duplicate.contains("duplicate extension namespace: kit"),
        "{duplicate}"
    );

    let twice = action_lab_ext::builder_with(|ox| {
        action_lab_ext::configure(ox);
        ox.extension::<Kit>();
    })
    .build()
    .await;
    let registry = twice.resolve::<ActionRegistry>();
    let creates = registry
        .all()
        .iter()
        .filter(|entry| entry.meta.wire_name == "kit_stamp_create")
        .count();
    assert_eq!(creates, 1);

    let invalid =
        kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_BAD_NAMESPACE>>).await;
    assert!(
        invalid.contains("invalid extension namespace: Kit"),
        "{invalid}"
    );

    let reserved =
        kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_USERS_NAMESPACE>>).await;
    assert!(
        reserved.contains("reserved extension namespace: users"),
        "{reserved}"
    );
}

#[laravel::test]
async fn ac_action_83_wire_names_read_names_and_audit_codes_follow_the_namespace() {
    use action_lab_ext::{KIT_AUDIT_CODE, KIT_READ_NAME, KIT_WIRE_NAME, KitWith};

    let wire = kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_WIRE_NAME>>).await;
    assert!(
        wire.contains(
            "the wire name of action CreateStamp is stamp_create, but its struct name and \
             namespace give kit_stamp_create"
        ),
        "{wire}"
    );

    let read = kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_READ_NAME>>).await;
    assert!(
        read.contains("read stamp_list of extension kit does not start with kit_"),
        "{read}"
    );

    let code = kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_AUDIT_CODE>>).await;
    assert!(
        code.contains(
            "action CreateStamp has the audit code stamp_created, which is neither a core audit \
             code nor one of extension kit"
        ),
        "{code}"
    );
}

#[laravel::test]
async fn ac_action_84_an_extension_action_writes_its_table_in_the_dispatch_transaction() {
    let app = action_lab_ext::app().await;
    let audit_before = audit_total(&app).await;
    let log_before = app.write_log().len();

    let error = app
        .as_user("lab-editor")
        .dispatch(action_lab_ext::create("First", StampMode::FailAfterWrite))
        .await
        .expect_err("it fails after the write");

    assert_eq!(error.kind, ErrorKind::Internal, "{error}");
    assert_eq!(app.database().count("kit_stamps").await, 0);
    assert_eq!(audit_total(&app).await, audit_before);
    assert!(app.events().is_empty(), "{:?}", names(&app.events()));
    assert_eq!(app.write_log().len(), log_before);

    let output = app
        .as_user("lab-editor")
        .dispatch(action_lab_ext::create("First", StampMode::Ok))
        .await
        .expect("lab-editor creates a stamp");

    assert_eq!(output.label, "First");
    assert_eq!(action_lab_ext::stamp_labels(&app).await, ["First"]);
    let entry = newest(&app).await;
    assert_eq!(entry.code.as_str(), "kit.stamp_created");
    assert_eq!(entry.action, "CreateStamp");
    assert_eq!(entry.source, Source::Admin);
    let target = serde_json::to_value(entry.target.expect("a target")).expect("serializes");
    assert_eq!(target["kind"], "kit.stamp");
    assert_eq!(target["label"], "First");
    assert_eq!(target["state"], "exists");
    assert_eq!(target["id"], output.stamp.as_str());
    assert_eq!(names(&app.events()), ["StampCreated"]);
    let log = app.write_log();
    assert_eq!(log.len(), log_before + 1);
    assert_eq!(log.last().expect("an entry").action, "CreateStamp");
}

#[laravel::test]
async fn ac_action_85_an_extension_action_is_authorized_and_validated_with_its_own_keys() {
    let app = action_lab_ext::app().await;

    let denied = app
        .as_user("lab-reader")
        .dispatch(action_lab_ext::create("X", StampMode::Ok))
        .await
        .expect_err("lab-reader may only view stamps");
    let invalid = app
        .as_user("lab-editor")
        .dispatch(action_lab_ext::create("", StampMode::Ok))
        .await
        .expect_err("an empty label");

    assert_eq!(
        denial(&denied).0.as_deref(),
        Some("kit.stamps.manage"),
        "{denied}"
    );
    assert_eq!(invalid.kind, ErrorKind::ValidationFailed, "{invalid}");
    let json = invalid.to_json();
    let problems = json["error"]["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{json:#}");
    assert_eq!(problems[0]["path"], "label");
    assert_eq!(problems[0]["key"], "kit.label.required");
    assert_eq!(app.database().count("kit_stamps").await, 0);
}

#[laravel::test]
async fn ac_action_86_a_user_only_extension_action_refuses_a_token() {
    let app = action_lab_ext::app().await;
    let s1 = app
        .as_user("lab-editor")
        .dispatch(action_lab_ext::create("S1", StampMode::Ok))
        .await
        .expect("lab-editor creates a stamp");
    let refund = || RefundStamp {
        stamp: s1.stamp.clone(),
    };

    let by_token = app
        .as_token("lab.token")
        .source(Source::Mcp)
        .dispatch(refund())
        .await
        .expect_err("the action is for users only");
    app.as_user("lab-editor")
        .source(Source::Admin)
        .dispatch(refund())
        .await
        .expect("lab-editor refunds the stamp");

    assert_eq!(
        denial(&by_token).1.as_deref(),
        Some("user_only"),
        "{by_token}"
    );
    assert_eq!(newest(&app).await.code.as_str(), "kit.stamp_refunded");
    let rows = app
        .database()
        .query("SELECT refunded FROM kit_stamps", &[])
        .await;
    assert_eq!(rows.len(), 1);
    assert!(
        matches!(&rows[0]["refunded"], Value::Bool(true)) || rows[0]["refunded"] == 1,
        "{rows:?}"
    );
}

#[laravel::test]
async fn ac_action_87_message_and_capability_keys_carry_the_namespace() {
    use action_lab_ext::{KIT_CAPABILITY_KEY, KIT_MESSAGE_KEY, KitWith};

    let message =
        kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_MESSAGE_KEY>>).await;
    assert!(
        message.contains("message key label.required of extension kit is invalid"),
        "{message}"
    );

    let capability =
        kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_CAPABILITY_KEY>>).await;
    assert!(
        capability.contains("capability key stamps.view of extension kit is invalid"),
        "{capability}"
    );
}

#[laravel::test]
async fn ac_action_88_an_extension_read_runs_through_the_read_registry_with_its_capability() {
    let app = action_lab_ext::app().await;
    for label in ["One", "Two"] {
        app.as_user("lab-editor")
            .dispatch(action_lab_ext::create(label, StampMode::Ok))
            .await
            .expect("lab-editor creates a stamp");
    }
    let reads = app.resolve::<ReadRegistry>();
    let reader = Principal::admin(
        oxleaf::id::UserId::from_uuid(app.id("user.lab-reader")).expect("never nil"),
    );
    let nobody = Principal::admin(
        oxleaf::id::UserId::from_uuid(app.id("user.lab-nobody")).expect("never nil"),
    );

    let page = app
        .scope(async || reads.run_json(&reader, "kit_stamp_list", json!({})).await)
        .await
        .expect("lab-reader may view stamps");
    let error = app
        .scope(async || reads.run_json(&nobody, "kit_stamp_list", json!({})).await)
        .await
        .expect_err("lab-nobody holds no kit capability");

    assert_eq!(page["total"], 2, "{page:#}");
    let labels: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["label"].as_str().expect("a label"))
        .collect();
    assert_eq!(labels.len(), 2);
    assert!(
        labels.contains(&"One") && labels.contains(&"Two"),
        "{labels:?}"
    );
    assert_eq!(
        denial(&error).0.as_deref(),
        Some("kit.stamps.view"),
        "{error}"
    );
}

#[laravel::test]
async fn ac_action_89_an_unregistered_extension_target_kind_fails_the_dispatch_at_the_audit() {
    use action_lab_ext::{CreateStampTargetKind, KIT_TARGET_KIND, KitWith};

    let app = action_lab_ext::app_with::<KitWith<KIT_TARGET_KIND>>().await;
    let audit_before = audit_total(&app).await;

    let error = app
        .as_user("lab-editor")
        .dispatch(CreateStampTargetKind {
            label: "Lost".to_owned(),
            mode: StampMode::Ok,
        })
        .await
        .expect_err("the target kind kit.unregistered is not registered");

    assert_eq!(error.kind, ErrorKind::Internal, "{error}");
    assert_eq!(app.database().count("kit_stamps").await, 0);
    assert_eq!(audit_total(&app).await, audit_before);
}

#[laravel::test]
async fn ac_action_92_tables_carry_the_namespace_and_the_key_form() {
    use action_lab_ext::{KIT_TABLE_UPPER_CASE, KIT_TABLE_WITHOUT_NAMESPACE, KitWith};

    let without =
        kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_TABLE_WITHOUT_NAMESPACE>>)
            .await;
    assert!(
        without.contains("table stamps of extension kit is invalid"),
        "{without}"
    );

    let upper =
        kit_boot_failure(action_lab_ext::configure_with::<KitWith<KIT_TABLE_UPPER_CASE>>).await;
    assert!(
        upper.contains("table kit_Stamps of extension kit is invalid"),
        "{upper}"
    );
}

#[laravel::test]
async fn ac_action_90_an_extensions_own_principal_dispatches_its_action_audited_as_the_extension() {
    let app = action_lab_ext::app().await;

    let output = app
        .as_principal(Principal::extension::<Kit>())
        .dispatch(action_lab_ext::create("Webhook", StampMode::Ok))
        .await
        .expect("the extension's own principal creates a stamp");

    assert_eq!(output.label, "Webhook");
    assert_eq!(action_lab_ext::stamp_labels(&app).await, ["Webhook"]);
    let entry = newest(&app).await;
    assert_eq!(entry.code.as_str(), "kit.stamp_created");
    assert_eq!(entry.source, Source::Extension);
    assert_eq!(
        serde_json::to_value(&entry.actor).expect("serializes"),
        json!({ "kind": "extension", "namespace": "kit" })
    );
    let json = serde_json::to_value(&entry).expect("serializes");
    assert_eq!(json["source"], "extension");
    assert_eq!(
        json["actor"],
        json!({ "kind": "extension", "namespace": "kit" })
    );
}

#[laravel::test]
async fn ac_action_91_an_extensions_own_principal_runs_only_its_own_actions_and_reads() {
    let app = action_lab_ext::app().await;
    let s1 = app
        .as_user("lab-editor")
        .dispatch(action_lab_ext::create("S1", StampMode::Ok))
        .await
        .expect("lab-editor creates a stamp");
    let audit_before = audit_total(&app).await;
    let kit = Principal::extension::<Kit>();
    let reads = app.resolve::<ReadRegistry>();

    let touched = app
        .as_principal(kit.clone())
        .dispatch(touch(TouchMode::Ok))
        .await
        .expect_err("TouchNote is not an action of kit");
    let refunded = app
        .as_principal(kit.clone())
        .dispatch(RefundStamp {
            stamp: s1.stamp.clone(),
        })
        .await
        .expect_err("RefundStamp is for users only");
    let searched = app
        .scope(async || reads.run_json(&kit, "leaf_search", json!({})).await)
        .await
        .expect_err("leaf_search is not a read of kit");
    let listed = app
        .scope(async || reads.run_json(&kit, "kit_stamp_list", json!({})).await)
        .await
        .expect("kit lists its own stamps with its own capability");

    assert_eq!(
        denial(&touched),
        (None, Some("extension_scope".to_owned())),
        "{touched}"
    );
    assert_eq!(
        denial(&refunded),
        (None, Some("user_only".to_owned())),
        "{refunded}"
    );
    assert_eq!(
        denial(&searched),
        (None, Some("extension_scope".to_owned())),
        "{searched}"
    );
    assert_eq!(listed["total"], 1, "{listed:#}");
    assert_eq!(audit_total(&app).await, audit_before);
    // Nothing of the refused dispatches was written: the note keeps its version, the stamp is not
    // refunded.
    assert_eq!(listed["items"][0]["refunded"], false, "{listed:#}");
}

/// The item `extension_list` gives for `Kit`.
fn kit_item() -> Value {
    json!({
        "namespace": "kit",
        "label": { "en": "Kit", "nl": "Kit" },
        "version": "1.2.3",
        "actions": [
            {
                "wire_name": "kit_stamp_create",
                "name": "CreateStamp",
                "needs": ["kit.stamps.manage"],
                "user_only": false,
                "cli": true,
                "mcp": true,
                "destructive": false,
                "audit_code": "kit.stamp_created"
            },
            {
                "wire_name": "kit_stamp_refund",
                "name": "RefundStamp",
                "needs": ["kit.stamps.manage"],
                "user_only": true,
                "cli": true,
                "mcp": true,
                "destructive": true,
                "audit_code": "kit.stamp_refunded"
            }
        ],
        "reads": [
            { "name": "kit_stamp_list", "needs": ["kit.stamps.view"], "cli": true, "mcp": true }
        ],
        "capabilities": [
            { "key": "kit.stamps.manage", "scope": "install", "token_with": "edit" },
            { "key": "kit.stamps.view", "scope": "install", "token_with": "view" }
        ],
        "audit_codes": ["kit.stamp_created", "kit.stamp_refunded"],
        "target_kinds": ["kit.stamp"],
        "messages": ["kit.label.required"],
        "resources": [],
        "slots": [],
        "tables": ["kit_stamps"]
    })
}

#[laravel::test]
async fn ac_action_93_extension_list_shows_what_each_extension_registers_to_any_principal() {
    let lab = action_lab_ext::app().await;
    let ux = TestApp::fixture(Fixture::Ux).await;

    let listed = lab
        .as_user("lab-nobody")
        .read_json("extension_list", json!({}))
        .await
        .expect("any principal may list the extensions");
    let empty = ux
        .as_user("ada")
        .read_json("extension_list", json!({}))
        .await
        .expect("any principal may list the extensions");

    assert_eq!(listed, json!({ "items": [kit_item()] }), "{listed:#}");
    let item = &listed["items"][0];
    let wire_names: Vec<&str> = item["actions"]
        .as_array()
        .expect("actions")
        .iter()
        .map(|action| action["wire_name"].as_str().expect("a wire name"))
        .collect();
    assert_eq!(wire_names, ["kit_stamp_create", "kit_stamp_refund"]);
    assert_eq!(item["actions"][1]["user_only"], true);
    assert_eq!(empty, json!({ "items": [] }));
}

/// The `PublishLeaf` of AC-ACTION-17 on `leaf.contact` (`demo-en`) at `v`.
fn publish_contact(v: u64) -> oxleaf::editorial::PublishLeaf {
    crate::publish::publish(
        "leaf.contact",
        "demo-en",
        oxleaf::storage::Version::new(v).expect("at least 1"),
    )
}

#[laravel::test]
async fn ac_action_17_publish_is_denied_alike_on_the_admin_the_cli_and_mcp() {
    let apps = [
        TestApp::fixture(Fixture::Ux).await,
        TestApp::fixture(Fixture::Ux).await,
        TestApp::fixture(Fixture::Ux).await,
    ];
    let v = current_version(&apps[0], "ada", "leaf.contact", "demo-en").await;

    let errors = [
        apps[0]
            .as_user("eddie")
            .source(Source::Admin)
            .dispatch(publish_contact(v))
            .await
            .expect_err("eddie has no publish"),
        apps[1]
            .as_user("eddie")
            .source(Source::Cli)
            .dispatch(publish_contact(v))
            .await
            .expect_err("eddie has no publish through the CLI either"),
        apps[2]
            .as_token("token.contentAgent")
            .source(Source::Mcp)
            .dispatch(publish_contact(v))
            .await
            .expect_err("the content agent has no publish"),
    ];

    for (error, app) in errors.iter().zip(&apps) {
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
        match &error.data {
            ErrorData::PermissionDenied {
                permission, site, ..
            } => {
                assert_eq!(permission.as_deref(), Some("publish"), "{error}");
                assert_eq!(site.as_deref(), Some("demo-en"), "{error}");
            }
            other => panic!("not a permission_denied payload: {other:?}"),
        }
        assert_eq!(
            crate::publish::get(app, "leaf.contact", "demo-en").await["status"],
            "draft"
        );
    }
}

#[laravel::test]
async fn ac_action_25_a_publish_of_a_document_with_an_empty_required_field_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "ada", "leaf.releaseNotes", "demo-en").await;

    let error = app
        .as_user("ada")
        .dispatch(crate::publish::publish(
            "leaf.releaseNotes",
            "demo-en",
            oxleaf::storage::Version::new(v).expect("at least 1"),
        ))
        .await
        .expect_err("category is required to publish");

    let problems = crate::publish::problems(&error);
    assert!(
        problems.iter().any(|problem| problem["path"] == "category"
            && problem["key"] == "validation.required"
            && problem["tier"] == "publish"),
        "{problems:#?}"
    );
    assert_eq!(
        crate::publish::get(&app, "leaf.releaseNotes", "demo-en").await["status"],
        "draft"
    );
}

#[laravel::test]
async fn ac_action_38_a_publish_at_the_version_a_save_returned_goes_live() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "paula", "leaf.contact", "demo-en").await;
    let saved = app
        .as_user("paula")
        .dispatch(contact_us(v))
        .await
        .expect("paula saves contact");

    let published = app
        .as_user("paula")
        .dispatch(crate::publish::publish(
            "leaf.contact",
            "demo-en",
            saved.version,
        ))
        .await
        .expect("paula publishes contact");

    let output = serde_json::to_value(&published).expect("serializes");
    assert_eq!(output["status"], "published", "{output:#}");
    let live = crate::publish::get_live(&app, "leaf.contact", "demo-en").await;
    assert_eq!(live["fields"]["title"], "Contact us", "{live:#}");
}

#[laravel::test]
async fn ac_action_39_leaf_publish_without_base_version_is_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("paula")
        .dispatch_json(
            "leaf_publish",
            json!({ "leaf": uid("leaf.contact"), "site": "demo-en" }),
        )
        .await
        .expect_err("base_version is required");

    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    let issues = error.to_json()["error"]["issues"].clone();
    assert!(
        issues
            .as_array()
            .expect("issues")
            .iter()
            .any(|issue| issue["pointer"] == "/base_version" && issue["code"] == "missing"),
        "{issues:#}"
    );
    assert_eq!(
        crate::publish::get(&app, "leaf.contact", "demo-en").await["status"],
        "draft"
    );
}

#[laravel::test]
async fn ac_action_71_failed_dispatches_record_nothing_in_the_write_log() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "eddie", "leaf.contact", "demo-en").await;

    let denied = app
        .as_user("eddie")
        .dispatch(publish_contact(v))
        .await
        .expect_err("eddie has no publish");
    let stale = app
        .as_user("eddie")
        .dispatch(contact_us(v + 1))
        .await
        .expect_err("the version is one above the current one");
    let invalid = app
        .as_user("eddie")
        .dispatch(update_leaf(
            "leaf.contact",
            "demo-en",
            v,
            &json!({ "title": "a".repeat(121) }),
        ))
        .await
        .expect_err("the title is too long");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(stale.kind, ErrorKind::StaleVersion, "{stale}");
    assert_eq!(invalid.kind, ErrorKind::ValidationFailed, "{invalid}");
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    let response = app.request("GET", "/__oxleaf/test/actions").send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json(), json!([]));
}

#[laravel::test]
async fn ac_action_02_a_scheduled_publish_is_audited_as_the_user_who_scheduled_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .set("2026-12-08T09:00:01Z".parse().expect("a time"));

    app.run_scheduler().await;

    let entry = newest(&app).await;
    let entry = serde_json::to_value(&entry).expect("an entry as JSON");
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["target"]["kind"], "leaf");
    assert_eq!(entry["target"]["id"], uid("leaf.spring"));
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(entry["source"], "scheduler");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], uid("user.paula"));
}

#[laravel::test]
async fn ac_action_72_a_scheduled_publish_is_recorded_in_the_write_log() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .set("2026-12-08T09:00:01Z".parse().expect("a time"));

    app.run_scheduler().await;

    let response = app.request("GET", "/__oxleaf/test/actions").send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.json(),
        json!([{
            "action": "PublishScheduled",
            "actor": { "kind": "user", "user": uid("user.paula") },
            "source": "scheduler",
            "leafId": uid("leaf.spring"),
            "site": "demo-en",
            "at": "2026-12-08T09:00:01Z"
        }])
    );
    assert_eq!(app.write_log().len(), 1, "{:?}", app.write_log());
}

/// The rows of the table of write actions: struct name, wire name, audit code, event.
const CATALOGUE: [(&str, &str, &str, &str); 34] = [
    ("CreateLeaf", "leaf_create", "created", "LeafCreated"),
    ("UpdateLeaf", "leaf_update", "updated", "LeafUpdated"),
    ("PublishLeaf", "leaf_publish", "published", "LeafPublished"),
    (
        "UnpublishLeaf",
        "leaf_unpublish",
        "unpublished",
        "LeafUnpublished",
    ),
    (
        "ScheduleLeaf",
        "leaf_schedule",
        "scheduled_publish",
        "LeafScheduled",
    ),
    (
        "UnscheduleLeaf",
        "leaf_unschedule",
        "cancelled_schedule",
        "LeafUnscheduled",
    ),
    (
        "RestoreRevision",
        "revision_restore",
        "restored",
        "RevisionRestored",
    ),
    (
        "TranslateLeaf",
        "leaf_translate",
        "translated",
        "LeafTranslated",
    ),
    ("MoveLeaf", "leaf_move", "moved", "LeafMoved"),
    ("ReorderLeaf", "leaf_reorder", "reordered", "LeafReordered"),
    (
        "EnableLeaf",
        "leaf_enable",
        "enabled_on_site",
        "LeafEnabled",
    ),
    (
        "DisableLeaf",
        "leaf_disable",
        "disabled_on_site",
        "LeafDisabled",
    ),
    ("DeleteLeaf", "leaf_delete", "trashed", "LeafTrashed"),
    (
        "RestoreLeaf",
        "leaf_restore",
        "restored_from_trash",
        "LeafRestored",
    ),
    ("EmptyTrash", "trash_empty", "trash_emptied", "TrashEmptied"),
    (
        "CreateAsset",
        "asset_create",
        "asset_uploaded",
        "AssetCreated",
    ),
    (
        "UpdateAsset",
        "asset_update",
        "asset_updated",
        "AssetUpdated",
    ),
    ("MoveAsset", "asset_move", "asset_moved", "AssetMoved"),
    ("DeleteAsset", "asset_delete", "trashed", "AssetTrashed"),
    (
        "RestoreAsset",
        "asset_restore",
        "restored_from_trash",
        "AssetRestored",
    ),
    (
        "CreateFolder",
        "folder_create",
        "folder_created",
        "FolderCreated",
    ),
    (
        "DeleteFolder",
        "folder_delete",
        "folder_deleted",
        "FolderDeleted",
    ),
    (
        "CreateRedirect",
        "redirect_create",
        "redirect_created",
        "RedirectCreated",
    ),
    (
        "UpdateRedirect",
        "redirect_update",
        "redirect_updated",
        "RedirectUpdated",
    ),
    (
        "DeleteRedirect",
        "redirect_delete",
        "redirect_deleted",
        "RedirectDeleted",
    ),
    ("InviteUser", "user_invite", "user_invited", "UserInvited"),
    (
        "ResendInvitation",
        "invitation_resend",
        "user_invited",
        "InvitationResent",
    ),
    ("UpdateUser", "user_update", "user_updated", "UserUpdated"),
    (
        "DeactivateUser",
        "user_deactivate",
        "user_deactivated",
        "UserDeactivated",
    ),
    (
        "ReactivateUser",
        "user_reactivate",
        "user_reactivated",
        "UserReactivated",
    ),
    (
        "UpdateAccount",
        "account_update",
        "user_updated",
        "AccountUpdated",
    ),
    (
        "ChangePassword",
        "password_change",
        "user_updated",
        "PasswordChanged",
    ),
    (
        "CreateToken",
        "token_create",
        "token_created",
        "TokenCreated",
    ),
    (
        "RevokeToken",
        "token_revoke",
        "token_revoked",
        "TokenRevoked",
    ),
];

#[laravel::test]
async fn ac_action_04_the_registry_holds_exactly_the_34_actions_of_the_catalogue() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<ActionRegistry>();

    let wires: Vec<&str> = registry.all().iter().map(|e| e.meta.wire_name).collect();
    let mut sorted = wires.clone();
    sorted.sort_unstable();

    assert_eq!(wires.len(), 34);
    assert_eq!(wires, sorted, "sorted by wire name");
    for (name, wire, code, event) in CATALOGUE {
        let matching: Vec<_> = registry
            .all()
            .iter()
            .filter(|entry| {
                (
                    entry.meta.name,
                    entry.meta.wire_name,
                    entry.meta.audit_code,
                    entry.meta.event,
                ) == (name, wire, code, event)
            })
            .collect();
        assert_eq!(matching.len(), 1, "{name}");
    }
}

#[laravel::test]
async fn ac_action_12_the_system_operations_have_no_wire_name_a_client_can_call() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<ActionRegistry>();

    for wire in [
        "scheduled_publish",
        "scheduled_unpublish",
        "trash_item_purge",
    ] {
        let error = app
            .as_user("ada")
            .dispatch_json(wire, json!({}))
            .await
            .expect_err("no such action");
        assert_eq!(error.kind, ErrorKind::NotFound, "{wire}: {error}");
        assert!(
            matches!(&error.data, ErrorData::NotFound { resource, .. } if resource == "action"),
            "{wire}: {error:?}"
        );
    }
    for name in ["PublishScheduled", "UnpublishScheduled", "PurgeTrashItem"] {
        assert!(registry.by_name(name).is_none(), "{name}");
    }
}

#[laravel::test]
async fn ac_action_13_a_token_may_not_empty_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let bot = crate::bin::cleanup_bot(&app).await;

    let error = app
        .as_principal(bot)
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect_err("user only");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert!(
        matches!(&error.data, ErrorData::PermissionDenied { reason: Some(reason), .. } if reason == "user_only"),
        "{error:?}"
    );
    let trash = crate::bin::trash_ids(&app, "ada").await;
    assert!(trash.contains(&fixture_id("leaf.oldPromo").to_string()));
    assert!(trash.contains(&fixture_id("asset.oldBanner").to_string()));
}

#[laravel::test]
async fn ac_action_19_the_resources_of_the_wire_names() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<ActionRegistry>();

    let resources: std::collections::BTreeSet<&str> = registry
        .all()
        .iter()
        .map(|entry| entry.meta.wire_name.rsplit_once('_').expect("a verb").0)
        .collect();

    assert_eq!(
        resources,
        [
            "leaf",
            "revision",
            "trash",
            "asset",
            "folder",
            "redirect",
            "user",
            "invitation",
            "account",
            "password",
            "token",
        ]
        .into_iter()
        .collect()
    );
}

#[laravel::test]
async fn ac_action_23_a_write_on_a_trashed_leaf_names_who_trashed_it() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": fixture_id("leaf.oldPromo").to_string(),
                "site": "demo-en",
                "base_version": 1,
                "fields": { "title": "New promo" },
            }),
        )
        .await
        .expect_err("in the trash");

    assert_eq!(error.kind, ErrorKind::Trashed, "{error}");
    let json = error.to_json();
    assert_eq!(
        json["error"]["trashed_by"]["name"], "Paula Publisher",
        "{json:#}"
    );
    assert_eq!(
        json["error"]["trashed_at"], "2026-11-12T10:00:00Z",
        "{json:#}"
    );
    assert!(
        crate::bin::trash_ids(&app, "ada")
            .await
            .contains(&fixture_id("leaf.oldPromo").to_string())
    );
}

#[laravel::test]
async fn ac_action_24_a_used_category_cannot_be_deleted() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let product = fixture_id("leaf.catProduct").to_string();

    let error = crate::bin::delete_as(&app, "paula", "leaf.catProduct")
        .await
        .expect_err("in use");

    assert_eq!(error.kind, ErrorKind::InUse, "{error}");
    let ErrorData::InUse { usages, total } = &error.data else {
        panic!("not in use: {error:?}");
    };
    assert!(*total >= 2, "{total}");
    for name in ["leaf.helloOxleaf", "leaf.winterSale"] {
        let leaf = fixture_id(name).to_string();
        assert!(
            usages.iter().any(|usage| usage["leaf"] == leaf.as_str()),
            "{name}: {usages:#?}"
        );
    }
    assert!(
        app.as_user("ada")
            .read_json("leaf_get", json!({ "leaf": product, "site": "demo-en" }))
            .await
            .is_ok()
    );
}

/// The input columns of the catalogue: per action its properties and its required members.
const INPUTS: [(&str, &[&str], &[&str]); 34] = [
    (
        "CreateLeaf",
        &[
            "site",
            "content_type",
            "parent",
            "position",
            "slug",
            "fields",
        ],
        &["site", "content_type"],
    ),
    (
        "UpdateLeaf",
        &[
            "leaf",
            "site",
            "base_version",
            "fields",
            "slug",
            "autosave_run",
        ],
        &["leaf", "site", "base_version"],
    ),
    (
        "RestoreRevision",
        &["leaf", "site", "revision", "base_version"],
        &["leaf", "site", "revision", "base_version"],
    ),
    (
        "TranslateLeaf",
        &["leaf", "site", "source", "mode", "base_version"],
        &["leaf", "site", "source", "base_version"],
    ),
    (
        "PublishLeaf",
        &["leaf", "site", "base_version"],
        &["leaf", "site", "base_version"],
    ),
    (
        "UnpublishLeaf",
        &["leaf", "site", "base_version"],
        &["leaf", "site", "base_version"],
    ),
    (
        "ScheduleLeaf",
        &["leaf", "site", "base_version", "publish_at", "unpublish_at"],
        &["leaf", "site", "base_version"],
    ),
    (
        "UnscheduleLeaf",
        &["leaf", "site", "base_version"],
        &["leaf", "site", "base_version"],
    ),
    ("MoveLeaf", &["leaf", "parent", "position"], &["leaf"]),
    ("ReorderLeaf", &["leaf", "position"], &["leaf", "position"]),
    (
        "EnableLeaf",
        &["leaf", "site", "start_from", "source", "slug"],
        &["leaf", "site"],
    ),
    ("DisableLeaf", &["leaf", "site"], &["leaf", "site"]),
    ("DeleteLeaf", &["leaf"], &["leaf"]),
    ("RestoreLeaf", &["leaf"], &["leaf"]),
    ("EmptyTrash", &[], &[]),
    ("CreateAsset", &["upload"], &["upload"]),
    (
        "UpdateAsset",
        &[
            "asset",
            "base_version",
            "filename",
            "credit",
            "focal_point",
            "meta",
        ],
        &["asset", "base_version"],
    ),
    ("MoveAsset", &["asset", "folder"], &["asset", "folder"]),
    ("DeleteAsset", &["asset"], &["asset"]),
    ("RestoreAsset", &["asset"], &["asset"]),
    ("CreateFolder", &["folder"], &["folder"]),
    ("DeleteFolder", &["folder"], &["folder"]),
    (
        "CreateRedirect",
        &["site", "from", "to", "type"],
        &["site", "from", "to"],
    ),
    (
        "UpdateRedirect",
        &["redirect", "from", "to", "type"],
        &["redirect"],
    ),
    ("DeleteRedirect", &["redirect"], &["redirect"]),
    (
        "InviteUser",
        &["name", "email", "admin_language", "assignments"],
        &["name", "email", "assignments"],
    ),
    ("ResendInvitation", &["user"], &["user"]),
    (
        "UpdateUser",
        &[
            "user",
            "base_version",
            "name",
            "admin_language",
            "assignments",
        ],
        &["user", "base_version"],
    ),
    ("DeactivateUser", &["user"], &["user"]),
    ("ReactivateUser", &["user"], &["user"]),
    ("UpdateAccount", &["name", "admin_language", "theme"], &[]),
    (
        "ChangePassword",
        &["current_password", "new_password"],
        &["current_password", "new_password"],
    ),
    (
        "CreateToken",
        &["name", "expires_in_days", "scopes"],
        &["name", "scopes"],
    ),
    ("RevokeToken", &["token"], &["token"]),
];

#[laravel::test]
async fn ac_action_36_every_input_schema_follows_the_input_column() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<ActionRegistry>();
    assert_eq!(registry.all().len(), INPUTS.len());

    for (name, properties, required) in INPUTS {
        let entry = registry.by_name(name).unwrap_or_else(|| panic!("{name}"));
        let schema = &entry.input_schema;
        let mut found: Vec<&str> = schema["properties"]
            .as_object()
            .map(|properties| properties.keys().map(String::as_str).collect())
            .unwrap_or_default();
        found.sort_unstable();
        let mut wanted = properties.to_vec();
        wanted.sort_unstable();
        assert_eq!(found, wanted, "{name}");
        let mut listed: Vec<&str> = schema["required"]
            .as_array()
            .map(|required| required.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        listed.sort_unstable();
        let mut wanted = required.to_vec();
        wanted.sort_unstable();
        assert_eq!(listed, wanted, "{name}");
    }
    let empty = registry.by_name("EmptyTrash").expect("EmptyTrash");
    assert!(
        empty.input_schema["properties"]
            .as_object()
            .is_none_or(serde_json::Map::is_empty),
        "{:#}",
        empty.input_schema
    );
}

/// One row of the listing table: the action, its `needs` (any of), user only, CLI, MCP,
/// destructive.
type FlagRow = (
    &'static str,
    &'static [&'static str],
    bool,
    bool,
    bool,
    bool,
);

/// The listing table.
const FLAGS: [FlagRow; 34] = [
    ("CreateLeaf", &["edit"], false, true, true, false),
    ("RestoreRevision", &["edit"], false, true, true, false),
    (
        "UpdateLeaf",
        &["edit", "translate"],
        false,
        true,
        true,
        false,
    ),
    (
        "TranslateLeaf",
        &["edit", "translate"],
        false,
        true,
        true,
        false,
    ),
    ("PublishLeaf", &["publish"], false, true, true, false),
    ("ScheduleLeaf", &["publish"], false, true, true, false),
    ("UnscheduleLeaf", &["publish"], false, true, true, false),
    ("EnableLeaf", &["publish"], false, true, true, false),
    ("UnpublishLeaf", &["publish"], false, true, true, true),
    ("DisableLeaf", &["publish"], false, true, true, true),
    ("MoveLeaf", &["move"], false, true, true, false),
    ("ReorderLeaf", &["move"], false, true, true, false),
    ("DeleteLeaf", &["delete"], false, true, true, true),
    ("RestoreLeaf", &["delete"], false, true, true, false),
    ("EmptyTrash", &["trash.empty"], true, true, true, true),
    ("CreateAsset", &["assets.upload"], false, true, false, false),
    ("UpdateAsset", &["assets.edit"], false, true, true, false),
    ("MoveAsset", &["assets.edit"], false, true, true, false),
    ("DeleteAsset", &["assets.delete"], false, true, true, true),
    ("RestoreAsset", &["assets.delete"], false, true, true, false),
    ("CreateFolder", &["assets.upload"], false, true, true, false),
    ("DeleteFolder", &["assets.upload"], false, true, true, true),
    (
        "CreateRedirect",
        &["redirects.manage"],
        false,
        true,
        true,
        false,
    ),
    (
        "UpdateRedirect",
        &["redirects.manage"],
        false,
        true,
        true,
        false,
    ),
    (
        "DeleteRedirect",
        &["redirects.manage"],
        false,
        true,
        true,
        true,
    ),
    ("InviteUser", &["users.manage"], true, true, true, false),
    (
        "ResendInvitation",
        &["users.manage"],
        true,
        true,
        true,
        false,
    ),
    ("UpdateUser", &["users.manage"], true, true, true, false),
    ("ReactivateUser", &["users.manage"], true, true, true, false),
    ("DeactivateUser", &["users.manage"], true, true, true, true),
    ("UpdateAccount", &["self service"], true, true, true, false),
    ("CreateToken", &["self service"], true, true, true, false),
    (
        "ChangePassword",
        &["self service"],
        true,
        false,
        false,
        false,
    ),
    (
        "RevokeToken",
        &["self service", "tokens.manage_all"],
        true,
        true,
        true,
        true,
    ),
];

/// A permission of `needs` as the listing table writes it.
fn permission_text(permission: &oxleaf::action::Permission) -> String {
    match permission {
        oxleaf::action::Permission::Leaf(action) => action.as_str().to_owned(),
        oxleaf::action::Permission::Capability(capability) => capability.to_string(),
        oxleaf::action::Permission::SelfService => "self service".to_owned(),
    }
}

#[laravel::test]
async fn ac_action_37_the_flags_of_every_action_follow_the_listing_table() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<ActionRegistry>();
    assert_eq!(registry.all().len(), FLAGS.len());

    for (name, needs, user_only, cli, mcp, destructive) in FLAGS {
        let meta = &registry
            .by_name(name)
            .unwrap_or_else(|| panic!("{name}"))
            .meta;
        let found: Vec<String> = meta.needs.iter().map(permission_text).collect();
        assert_eq!(found, needs, "{name}");
        assert_eq!(
            (meta.user_only, meta.cli, meta.mcp, meta.destructive),
            (user_only, cli, mcp, destructive),
            "{name}"
        );
    }
    let count = |test: fn(&oxleaf::action::ActionMeta) -> bool| -> Vec<&str> {
        registry
            .all()
            .iter()
            .filter(|entry| test(&entry.meta))
            .map(|entry| entry.meta.name)
            .collect()
    };
    assert_eq!(count(|meta| meta.user_only).len(), 10);
    assert_eq!(count(|meta| !meta.cli), ["ChangePassword"]);
    let mut without_tool = count(|meta| !meta.mcp);
    without_tool.sort_unstable();
    assert_eq!(without_tool, ["ChangePassword", "CreateAsset"]);
}

#[laravel::test]
async fn ac_action_42_an_administrator_empties_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let emptied = app
        .as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("ada empties the trash");

    assert_eq!(emptied["count"], 2);
    let items = emptied["items"].as_array().expect("items");
    for (name, kind) in [("leaf.oldPromo", "leaf"), ("asset.oldBanner", "asset")] {
        let id = fixture_id(name).to_string();
        assert!(
            items
                .iter()
                .any(|item| item["id"] == id.as_str() && item["kind"] == kind),
            "{name}: {emptied:#}"
        );
    }
    assert!(crate::bin::trash_ids(&app, "ada").await.is_empty());
    let entry = crate::publish::newest_entry(&app).await;
    assert_eq!(entry["code"], "trash_emptied", "{entry:#}");
    assert_eq!(entry["source"], "admin", "{entry:#}");
    assert_eq!(entry["target"], Value::Null, "{entry:#}");
    assert_eq!(entry["site"], Value::Null, "{entry:#}");
    assert_eq!(entry["details"]["count"], 2, "{entry:#}");
}

#[laravel::test]
async fn ac_action_44_the_read_registry_holds_exactly_the_declared_reads() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let reads = app.resolve::<ReadRegistry>();

    let names: Vec<&str> = reads.all().iter().map(|entry| entry.meta.name).collect();
    let pick = |test: fn(&oxleaf::action::ReadMeta) -> bool| -> Vec<&str> {
        reads
            .all()
            .iter()
            .filter(|entry| test(&entry.meta))
            .map(|entry| entry.meta.name)
            .collect()
    };

    assert_eq!(
        names,
        [
            "asset_get",
            "asset_list",
            "asset_usages",
            "audit_get",
            "audit_list",
            "embed_resolve",
            "extension_list",
            "folder_list",
            "leaf_delete_check",
            "leaf_get",
            "leaf_list",
            "leaf_search",
            "leaf_usages",
            "move_preview",
            "presence_poll",
            "preview_url",
            "redirect_list",
            "refs_resolve",
            "revision_get",
            "revision_list",
            "role_get",
            "role_list",
            "schema_describe",
            "session_get",
            "strings_missing",
            "token_list",
            "trash_list",
            "tree_list",
            "upload_url",
            "user_get",
            "user_list",
        ]
    );
    assert_eq!(
        pick(|meta| meta.mcp),
        [
            "asset_get",
            "asset_list",
            "embed_resolve",
            "extension_list",
            "leaf_get",
            "leaf_search",
            "redirect_list",
            "schema_describe",
            "strings_missing",
            "tree_list",
        ]
    );
    assert_eq!(
        pick(|meta| !meta.cli),
        [
            "leaf_delete_check",
            "presence_poll",
            "preview_url",
            "refs_resolve",
            "session_get",
        ]
    );
}

#[laravel::test]
async fn ac_action_48_reads_of_a_trashed_leaf_are_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = json!({ "leaf": fixture_id("leaf.oldPromo").to_string(), "site": "demo-en" });

    for read in ["leaf_get", "revision_list"] {
        let error = app
            .as_user("ada")
            .read_json(read, input.clone())
            .await
            .expect_err("in the trash");
        assert_eq!(error.kind, ErrorKind::NotFound, "{read}: {error}");
        assert!(
            matches!(&error.data, ErrorData::NotFound { resource, .. } if resource == "leaf"),
            "{read}: {error:?}"
        );
    }
}

#[laravel::test]
async fn ac_action_53_the_search_never_finds_a_trashed_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let old_promo = fixture_id("leaf.oldPromo").to_string();

    for input in [
        json!({ "q": "old promo" }),
        json!({ "q": "old promo", "site": "demo-en", "scope": "picker" }),
    ] {
        let found = app
            .as_user("ada")
            .read_json("leaf_search", input.clone())
            .await
            .unwrap_or_else(|error| panic!("{input}: {error}"));
        assert!(
            found["items"]
                .as_array()
                .expect("items")
                .iter()
                .all(|item| item["leaf"] != old_promo.as_str()),
            "{input}: {found:#}"
        );
    }
}

#[laravel::test]
async fn ac_action_63_the_trash_list_follows_the_permissions() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let bob = crate::bin::trash_ids(&app, "bob").await;
    let eddie = crate::bin::trash_list_as(&app, "eddie", json!({}))
        .await
        .expect_err("eddie may restore nothing");

    assert_eq!(bob, [fixture_id("asset.oldBanner").to_string()]);
    assert_eq!(eddie.kind, ErrorKind::PermissionDenied, "{eddie}");
}

#[laravel::test]
async fn ac_action_74_a_refused_delete_is_not_in_the_write_log() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let contact = fixture_id("leaf.contact").to_string();
    let version = crate::publish::version(&app, "leaf.contact", "demo-en").await;

    let saved = app
        .as_user("paula")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": contact,
                "site": "demo-en",
                "base_version": version.get(),
                "fields": { "title": "Contact us" },
            }),
        )
        .await
        .expect("saved");
    app.as_user("paula")
        .dispatch_json(
            "leaf_publish",
            json!({ "leaf": contact, "site": "demo-en", "base_version": saved["version"] }),
        )
        .await
        .expect("published");
    let refused = crate::bin::asset_delete(&app.as_user("ada"), "asset.teamAda")
        .await
        .expect_err("about uses the portrait");

    assert_eq!(refused.kind, ErrorKind::InUse, "{refused}");
    let actions: Vec<&str> = app.write_log().iter().map(|entry| entry.action).collect();
    assert_eq!(actions, ["UpdateLeaf", "PublishLeaf"]);
}
