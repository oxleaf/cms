//! ACTION: the action layer (docs/spec/actions.md): principals, the dispatcher, the error model,
//! the input schemas, events and the write log.
//!
//! The ACs that test the dispatcher use the schema `ActionLab` (actions.md 14) and its test action
//! `TouchNote`. AC-ACTION-18 is a static check (`tests/harness/checks/actions.checks.ts`) and
//! AC-ACTION-01 a compile-fail case (`tests/compile-fail/`). The tests without an AC ID check what
//! the ACs stand on: the pipeline's steps, its atomicity and cancellation, the registry, the
//! decoding, events and the write log. Every test runs on both databases.

use std::time::Duration;

use oxleaf::action::{
    ActionRegistry, Actor, ContentEvent, Dispatcher, ErrorData, Principal, ReadRegistry, Source,
};
use oxleaf::audit::{AuditEntry, AuditList, AuditLog};
use oxleaf::testing::{CapturedEvent, Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::schemas::action_lab::{
    self, LabClash, LabNoteJob, LateNote, LeafState, NoteTouched, ProbeNote, QueueNote, TouchMode,
    touch,
};

// --- Helpers -----------------------------------------------------------------------------------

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

// --- AC-ACTION-11, AC-ACTION-26 ------------------------------------------------------------------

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

// --- AC-ACTION-20 --------------------------------------------------------------------------------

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

// --- AC-ACTION-27 --------------------------------------------------------------------------------

#[laravel::test]
async fn ac_action_27_every_input_schema_is_a_draft_2020_12_object_that_compiles() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();
    let reads = app.resolve::<ReadRegistry>();

    // The reads of the slice exist, so the check below cannot pass on empty registries.
    assert!(!reads.all().is_empty());
    for entry in actions.all() {
        assert_input_schema(entry.meta.name, &entry.input_schema);
    }
    for entry in reads.all() {
        assert_input_schema(entry.meta.struct_name, &entry.input_schema);
    }
}

// --- The pipeline (no AC ID) ---------------------------------------------------------------------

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
    // owner is active (the S-09 plan, decision 8).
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

/// A listener runs once the commit is done, also of the write lock on SQLite (storage.md 5.5 rule
/// 8): the framework's commit returns only after its after-commit work, so a listener's dispatch
/// that waited for the lock would never end, nor would the dispatch that emitted its event.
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

    // Never polled: the futures only have to be `Send` (harness.md 4.3 rule 9).
    assert_send(&editor.dispatch(touch(TouchMode::Ok)));
    assert_send(&editor.dispatch_json("note_touch", json!({})));
    assert_send(&editor.read_json("audit_list", json!({})));
}

// --- The registry and its schemas (no AC ID) -----------------------------------------------------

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

// --- Authentication (no AC ID) -------------------------------------------------------------------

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

// --- schema_describe and the capability-gated reads (S-08: actions.md 8.3, 8.4) ----------------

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
            ("audit_get", false, true, false),
            ("audit_list", false, true, false),
            ("role_get", true, true, false),
            ("role_list", true, true, false),
            ("schema_describe", false, true, true),
            ("session_get", true, false, false),
            ("token_list", true, true, false),
            ("user_get", true, true, false),
            ("user_list", true, true, false),
        ]
    );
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
    // The member `assets` arrives with the assets slice.
    let keys: Vec<&str> = system
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["schema", "site_groups", "capabilities"]);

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

    let mut checked = Vec::new();
    for (name, input) in [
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
    ] {
        let output = app
            .with_session(&started)
            .read_json(name, input)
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

// --- The token actions (S-09: actions.md 6.1 rule 4, 6.9; AC-ACTION-14 moved in from S-08) -------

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

// --- The user and account actions (S-08: actions.md 6.1 rule 4, 6.8, 6.11) ------------------------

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

/// What the registry holds for one user or account action (actions.md 6.8, 6.11; architecture.md
/// 5.1).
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

/// What `RevokeToken` needs to be listed (actions.md 6.11).
const REVOKE_NEEDS: &[oxleaf::action::Permission] = &[
    oxleaf::action::Permission::SelfService,
    oxleaf::action::Permission::Capability(oxleaf::auth::Capability::TokensManageAll),
];

/// The nine user-only actions so far (6.8, 6.9) in wire-name order.
const USER_ACTIONS: [Expected; 9] = [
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
    assert_eq!(
        wire_names,
        USER_ACTIONS.iter().map(|row| row.wire).collect::<Vec<_>>(),
        "the registry is sorted by wire name"
    );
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
    // 6.9: `expires_in_days` is an enumeration with the default 30, and a token's scopes hold
    // only the four leaf actions of 13.3.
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
    // Every change wrote one audit entry, emitted one event and recorded one write.
    assert_eq!(app.events().len(), 9);
    assert_eq!(app.write_log().len(), 9);
}

// --- Errors and events through the framework (F-05: actions.md 4.5, 9.1) -------------------------

/// The `StaleVersion` error of AC-ACTION-77: version 8, by Eddie Editor, at the fixtures' now.
fn stale_by_eddie() -> Error {
    Error::new(
        ErrorKind::StaleVersion,
        "The working draft changed since version 7.",
        ErrorData::StaleVersion {
            current_version: oxleaf::storage::Version::new(8).expect("a version"),
            actor: oxleaf::audit::ActorRef {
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

/// A queued listener of the app on `AccountUpdated` (AC-ACTION-78). The queue fake records its
/// job, so it never runs.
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

// --- AC-ACTION-79, AC-ACTION-80: the action's steps run inside its transaction's scope ----------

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
/// the dispatch returns its success, because the data is committed (storage.md 5.1; actions.md
/// 3.4 step 10). A client that got an error would retry a committed action.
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
