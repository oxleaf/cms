//! REVISION: the revisions of a leaf on a site, how they are recorded and how they are read.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: the errors of `revision_list` and `revision_get`, the members of an item, the
//! generated commands `oxleaf:revision:list` and `oxleaf:revision:get`, the public
//! `record_revision`, the edges of an autosave run (a revision that the live version or the
//! scheduled snapshot holds, a token and its owner, the event and write log of a save that joins
//! the run's revision, a save without a run in between), and `RestoreRevision` (its errors and
//! their order, a restore of the revision the working draft points to, its audit entry and event,
//! its input schema, `oxleaf:revision:restore` and the tool `revision_restore`); they carry no AC
//! ID. The checks through the CLI run the `starter` binary through `TestApp::bin` on the test's
//! database, which the gate `build` builds. Every test runs on both databases.

use oxleaf::action::{ActionRegistry, ContentEvent, ErrorData, Handle, Source};
use oxleaf::audit::{ActorKind, ActorRef};
use oxleaf::editorial::{
    LeafSaved, RestoreRevision, RevisionEvent, Status, UpdateLeaf, record_revision,
};
use oxleaf::id::{LeafId, UserId};
use oxleaf::storage::{
    Document, DraftWrite, PublishFrom, Stamp, StampActor, StampNames, StampSource, Variant, Version,
};
use oxleaf::testing::seed::By;
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::cli::{current_version, leaf_update_args, one_json_line, starter};
use crate::mcp::{agent_version, call_tool, result as mcp_result, structured};
use crate::schemas::{harness_mini, lab};

/// The UUID string of a symbolic name of the UX fixture.
fn id(name: &str) -> String {
    fixture_id(name).to_string()
}

fn leaf(name: &str) -> LeafId {
    id(name).parse().expect("a leaf id")
}

fn handle(text: &str) -> Handle {
    Handle::new(text).expect("a handle")
}

/// What `revision_list` returns to `user` for a leaf of the UX fixture on a site.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
pub(crate) async fn try_revision_list(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
) -> Result<Value, Error> {
    app.as_user(user)
        .read_json("revision_list", json!({ "leaf": id(name), "site": site }))
        .await
}

/// The items of `revision_list` as `user` reads them for a leaf of the UX fixture on a site.
pub(crate) async fn revision_list(app: &TestApp, user: &str, name: &str, site: &str) -> Vec<Value> {
    let list = try_revision_list(app, user, name, site)
        .await
        .unwrap_or_else(|error| panic!("{user} lists the revisions of {name} on {site}: {error}"));
    list["items"].as_array().expect("an items array").clone()
}

/// "The revision count" of a leaf of the UX fixture on a site, as `ada` reads it.
pub(crate) async fn revision_count(app: &TestApp, name: &str, site: &str) -> usize {
    revision_list(app, "ada", name, site).await.len()
}

/// What `revision_get` returns to `user` for revision `number` of a leaf of the UX fixture.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
pub(crate) async fn revision_get(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    number: u32,
) -> Result<Value, Error> {
    app.as_user(user)
        .read_json(
            "revision_get",
            json!({ "leaf": id(name), "site": site, "revision": number }),
        )
        .await
}

/// The working draft's version of a leaf of the UX fixture on a site, as `user` reads it with
/// `leaf_get`.
async fn current(app: &TestApp, user: &str, name: &str, site: &str) -> Version {
    let detail = app
        .as_user(user)
        .read_json("leaf_get", json!({ "leaf": id(name), "site": site }))
        .await
        .unwrap_or_else(|error| panic!("{user} reads {name} on {site}: {error}"));
    Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1")
}

/// `UpdateLeaf` of a leaf of the UX fixture on a site with `fields`, based on `base`.
fn update(name: &str, site: &str, base: Version, fields: Value) -> UpdateLeaf {
    UpdateLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
        fields: Some(fields.as_object().expect("an object").clone()),
        slug: None,
        autosave_run: None,
    }
}

/// `user` saves `fields` on a leaf on a site at the then current version, as a save of the
/// autosave run `run` when there is one.
async fn save(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    fields: Value,
    run: Option<Uuid>,
) -> LeafSaved {
    let base = current(app, user, name, site).await;
    let action = UpdateLeaf {
        autosave_run: run,
        ..update(name, site, base, fields)
    };
    app.as_user(user)
        .dispatch(action)
        .await
        .unwrap_or_else(|error| panic!("{user} saves {name} on {site}: {error}"))
}

/// "The audit count": the `total` that `ada` gets from `audit_list` without filters.
async fn audit_count(app: &TestApp) -> u64 {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada lists the audit log")["total"]
        .as_u64()
        .expect("a total")
}

/// The number of write-log entries of `UpdateLeaf`.
fn saves_in_the_write_log(app: &TestApp) -> usize {
    app.write_log()
        .iter()
        .filter(|entry| entry.action == "UpdateLeaf")
        .count()
}

/// The numbers of the items of `revision_list`, highest first.
fn numbers(items: &[Value]) -> Vec<u64> {
    items
        .iter()
        .map(|item| item["number"].as_u64().expect("a number"))
        .collect()
}

/// The `user` of an item's actor, as the symbolic name of a user of the UX fixture.
fn actor_of(item: &Value) -> &'static str {
    assert_eq!(item["actor"]["kind"], "user", "{item:#}");
    ["ada", "eddie", "paula", "tess"]
        .into_iter()
        .find(|name| item["actor"]["user"] == id(&format!("user.{name}")))
        .unwrap_or_else(|| panic!("an actor of the fixture: {item:#}"))
}

/// The `resource` of a `NotFound` error.
fn not_found(error: &Error) -> String {
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    match &error.data {
        ErrorData::NotFound { resource, .. } => resource.clone(),
        other => panic!("not a not_found payload: {other:?}"),
    }
}

/// The text content of a rich text value: its text nodes, in document order.
fn text_content(value: &Value) -> String {
    match value {
        Value::Object(node) => {
            let own = node.get("text").and_then(Value::as_str).unwrap_or_default();
            let inner: String = node
                .get("content")
                .and_then(Value::as_array)
                .map(|children| children.iter().map(text_content).collect())
                .unwrap_or_default();
            format!("{own}{inner}")
        }
        _ => String::new(),
    }
}

/// The keys of a JSON object, sorted.
fn keys(object: &Value) -> Vec<String> {
    let mut keys: Vec<String> = object
        .as_object()
        .unwrap_or_else(|| panic!("an object expected: {object}"))
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

/// The members of an item of `revision_list`, sorted.
const ROW_KEYS: [&str; 10] = [
    "actor",
    "at",
    "detail",
    "event",
    "id",
    "is_draft",
    "is_live",
    "is_scheduled",
    "number",
    "source",
];

#[laravel::test]
async fn ac_revision_01_the_history_of_services_lists_three_revisions_newest_first() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let items = revision_list(&app, "ada", "leaf.services", "demo-en").await;

    assert_eq!(items.len(), 3, "{items:#?}");
    let (third, second, first) = (&items[0], &items[1], &items[2]);
    assert_eq!(third["number"], 3, "{third:#}");
    assert_eq!(third["event"], "updated");
    assert_eq!(third["actor"]["name"], "Eddie Editor");
    assert_eq!(third["source"], "admin");
    assert_eq!(third["is_draft"], true);
    assert_eq!(second["number"], 2, "{second:#}");
    assert_eq!(second["event"], "published");
    assert_eq!(second["actor"]["name"], "Paula Publisher");
    assert_eq!(second["is_live"], true);
    assert_eq!(first["number"], 1, "{first:#}");
    assert_eq!(first["event"], "created");
    assert_eq!(first["actor"]["name"], "Ada Admin");
}

#[laravel::test]
async fn ac_revision_02_revision_1_of_services_holds_the_first_intro() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let revision = revision_get(&app, "ada", "leaf.services", "demo-en", 1)
        .await
        .expect("ada reads revision 1");

    assert_eq!(revision["slug"], "services", "{revision:#}");
    let blocks = revision["fields"]["blocks"]
        .as_array()
        .expect("a blocks array");
    let text = blocks
        .iter()
        .find(|block| block["_type"] == "text")
        .unwrap_or_else(|| panic!("a Text block: {blocks:#?}"));
    assert_eq!(text["body"]["type"], "doc", "{text:#}");
    assert_eq!(text_content(&text["body"]), "We build websites.");
}

#[laravel::test]
async fn ac_revision_03_a_save_appends_revision_4_and_moves_the_draft_mark() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "eddie", "leaf.services", "demo-en").await;

    app.as_user("eddie")
        .dispatch(update(
            "leaf.services",
            "demo-en",
            base,
            json!({ "title": "Services 2" }),
        ))
        .await
        .expect("eddie saves");

    let items = revision_list(&app, "ada", "leaf.services", "demo-en").await;
    assert_eq!(items.len(), 4, "{items:#?}");
    let newest = &items[0];
    assert_eq!(newest["number"], 4, "{newest:#}");
    assert_eq!(newest["event"], "updated");
    assert_eq!(newest["actor"]["kind"], "user");
    assert_eq!(newest["actor"]["user"], id("user.eddie"));
    assert_eq!(newest["source"], "admin");
    assert_eq!(newest["at"], "2026-12-01T12:00:00Z");
    assert_eq!(newest["is_draft"], true);
    let numbered = |number: u64| {
        items
            .iter()
            .find(|item| item["number"] == number)
            .unwrap_or_else(|| panic!("revision {number}: {items:#?}"))
    };
    assert_eq!(numbered(3)["is_draft"], false);
    assert_eq!(numbered(2)["is_live"], true);
}

#[laravel::test]
async fn ac_revision_04_numbers_run_per_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "eddie", "leaf.services", "demo-en").await;
    app.as_user("eddie")
        .dispatch(update(
            "leaf.services",
            "demo-en",
            base,
            json!({ "title": "Services 2" }),
        ))
        .await
        .expect("eddie saves");
    assert_eq!(revision_count(&app, "leaf.services", "demo-en").await, 4);

    let items = revision_list(&app, "ada", "leaf.services", "demo-nl").await;

    assert_eq!(items.len(), 2, "{items:#?}");
}

#[laravel::test]
async fn ac_revision_05_a_save_by_the_agent_names_the_token_and_the_source_mcp() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = app.as_token("token.contentAgent");
    let detail = agent
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.helloOxleaf"), "site": "demo-en" }),
        )
        .await
        .expect("the agent reads the leaf");
    let base = Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1");

    agent
        .dispatch(update(
            "leaf.helloOxleaf",
            "demo-en",
            base,
            json!({ "summary": "Agent edit" }),
        ))
        .await
        .expect("the agent saves");

    let items = revision_list(&app, "ada", "leaf.helloOxleaf", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 4, "{newest:#}");
    assert_eq!(newest["source"], "mcp");
    assert_eq!(newest["actor"]["kind"], "token");
    assert_eq!(newest["actor"]["token"], id("token.contentAgent"));
    assert_eq!(newest["actor"]["user"], id("user.paula"));
    assert_eq!(newest["actor"]["name"], "Paula Publisher");
    assert_eq!(newest["actor"]["token_name"], "Content agent");
}

#[laravel::test]
async fn ac_revision_06_a_save_through_the_cli_names_the_source_cli() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "ada", "leaf.contact", "demo-en").await;
    let args = leaf_update_args(
        &app,
        Some("ada@oxleaf.test"),
        "leaf.contact",
        "demo-en",
        v,
        r#"{"title":"Contact us"}"#,
    );

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let items = revision_list(&app, "ada", "leaf.contact", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 2, "{newest:#}");
    assert_eq!(newest["event"], "updated");
    assert_eq!(newest["actor"]["kind"], "user");
    assert_eq!(newest["actor"]["user"], id("user.ada"));
    assert_eq!(newest["source"], "cli");
}

#[laravel::test]
async fn ac_revision_07_two_autosaves_of_one_run_share_one_revision_and_one_audit_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();
    let before = current(&app, "ada", "leaf.about", "demo-en").await;

    let first = app
        .as_user("ada")
        .dispatch(UpdateLeaf {
            autosave_run: Some(run),
            ..update(
                "leaf.about",
                "demo-en",
                before,
                json!({ "title": "About us and more" }),
            )
        })
        .await
        .expect("the first autosave");
    app.as_user("ada")
        .dispatch(UpdateLeaf {
            autosave_run: Some(run),
            ..update(
                "leaf.about",
                "demo-en",
                first.version,
                json!({ "title": "About us and more again" }),
            )
        })
        .await
        .expect("the second autosave");

    let items = revision_list(&app, "ada", "leaf.about", "demo-en").await;
    assert_eq!(items.len(), 3, "{items:#?}");
    assert_eq!(items[0]["number"], 3, "{:#}", items[0]);
    assert_eq!(items[0]["event"], "updated");
    let third = revision_get(&app, "ada", "leaf.about", "demo-en", 3)
        .await
        .expect("ada reads revision 3");
    assert_eq!(third["fields"]["title"], "About us and more again");
    let after = current(&app, "ada", "leaf.about", "demo-en").await;
    assert_eq!(after.get(), before.get() + 2);
    assert_eq!(audit_count(&app).await, 11);
    assert_eq!(saves_in_the_write_log(&app), 2, "{:?}", app.write_log());
}

#[laravel::test]
async fn ac_revision_08_a_save_without_a_run_ends_the_run() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();

    for (title, run) in [
        ("About one", Some(run)),
        ("About two", None),
        ("About three", Some(run)),
    ] {
        save(
            &app,
            "ada",
            "leaf.about",
            "demo-en",
            json!({ "title": title }),
            run,
        )
        .await;
    }

    let items = revision_list(&app, "ada", "leaf.about", "demo-en").await;
    assert_eq!(numbers(&items[..3]), [5, 4, 3], "{items:#?}");
    for item in &items[..3] {
        assert_eq!(item["event"], "updated", "{item:#}");
    }
}

#[laravel::test]
async fn ac_revision_09_two_runs_get_two_revisions() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for (title, run) in [("About one", Uuid::new_v4()), ("About two", Uuid::new_v4())] {
        save(
            &app,
            "ada",
            "leaf.about",
            "demo-en",
            json!({ "title": title }),
            Some(run),
        )
        .await;
    }

    assert_eq!(revision_count(&app, "leaf.about", "demo-en").await, 4);
}

#[laravel::test]
async fn ac_revision_10_a_save_by_another_actor_ends_the_run() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();

    for (user, title, run) in [
        ("ada", "About one", Some(run)),
        ("eddie", "About two", None),
        ("ada", "About three", Some(run)),
    ] {
        save(
            &app,
            user,
            "leaf.about",
            "demo-en",
            json!({ "title": title }),
            run,
        )
        .await;
    }

    let items = revision_list(&app, "ada", "leaf.about", "demo-en").await;
    let newest: Vec<(u64, &str)> = items[..3]
        .iter()
        .map(|item| (item["number"].as_u64().expect("a number"), actor_of(item)))
        .collect();
    assert_eq!(newest, [(5, "ada"), (4, "eddie"), (3, "ada")], "{items:#?}");
}

#[laravel::test]
async fn ac_revision_11_a_run_belongs_to_one_actor() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();

    for (user, title) in [("ada", "About one"), ("eddie", "About two")] {
        save(
            &app,
            user,
            "leaf.about",
            "demo-en",
            json!({ "title": title }),
            Some(run),
        )
        .await;
    }

    let items = revision_list(&app, "ada", "leaf.about", "demo-en").await;
    assert_eq!(items.len(), 4, "{items:#?}");
    assert_eq!(actor_of(&items[0]), "eddie");
    assert_eq!(actor_of(&items[1]), "ada");
}

#[laravel::test]
async fn ac_revision_12_the_runs_revision_takes_the_time_of_its_latest_save() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();
    save(
        &app,
        "ada",
        "leaf.about",
        "demo-en",
        json!({ "title": "About one" }),
        Some(run),
    )
    .await;

    app.clock()
        .set("2026-12-01T12:05:00Z".parse().expect("a time"));
    let saved = save(
        &app,
        "ada",
        "leaf.about",
        "demo-en",
        json!({ "title": "About two" }),
        Some(run),
    )
    .await;

    assert_eq!(saved.revision, 3);
    let third = revision_get(&app, "ada", "leaf.about", "demo-en", 3)
        .await
        .expect("ada reads revision 3");
    assert_eq!(third["at"], "2026-12-01T12:05:00Z", "{third:#}");
    let detail = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.about"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads the leaf");
    assert_eq!(detail["draft"]["revision"], 3, "{detail:#}");
}

#[laravel::test]
async fn ac_revision_13_the_synced_writes_of_one_run_share_one_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();

    for featured in [false, true] {
        save(
            &app,
            "ada",
            "leaf.helloOxleaf",
            "demo-en",
            json!({ "featured": featured }),
            Some(run),
        )
        .await;
    }

    assert_eq!(revision_count(&app, "leaf.helloOxleaf", "demo-nl").await, 3);
    let dutch = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.helloOxleaf"), "site": "demo-nl" }),
        )
        .await
        .expect("ada reads the Dutch working draft");
    assert_eq!(dutch["fields"]["featured"], true, "{dutch:#}");
}

/// `RestoreRevision` of revision `number` of a leaf of the UX fixture on a site, based on `base`.
fn restore(name: &str, site: &str, base: Version, number: u32) -> RestoreRevision {
    RestoreRevision {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
        revision: number,
    }
}

/// `user` restores revision `number` of a leaf of the UX fixture on a site at the version `user`
/// reads with `leaf_get`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn restore_at_current(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    number: u32,
) -> Result<LeafSaved, Error> {
    let base = current(app, user, name, site).await;
    app.as_user(user)
        .dispatch(restore(name, site, base, number))
        .await
}

/// The newest audit entry, as `ada` lists it.
async fn newest_entry(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada lists the audit log")["items"][0]
        .clone()
}

/// The working draft as `ada` reads it with `leaf_get`.
async fn draft_of(app: &TestApp, name: &str, site: &str) -> Value {
    app.as_user("ada")
        .read_json("leaf_get", json!({ "leaf": id(name), "site": site }))
        .await
        .unwrap_or_else(|error| panic!("ada reads {name} on {site}: {error}"))
}

/// The stored About draft, including fields hidden by the current schema.
pub(crate) async fn stored_about(app: &TestApp) -> Document {
    app.storage()
        .load(leaf("leaf.about"), "demo-nl", Variant::Draft)
        .await
        .expect("load")
        .expect("About has a Dutch draft")
        .document
}

/// Simulate a previous schema. A title-only save records the old blocks and SEO as stored.
pub(crate) async fn about_before_schema_change(
    app: &TestApp,
    edit_hero: impl FnOnce(&mut Value),
) -> u32 {
    let mut document = stored_about(app).await;
    document.fields.insert("retired".to_owned(), json!("page"));
    document.fields.insert(
        "seo".to_owned(),
        json!({"retired": "seo", "meta_title": null}),
    );
    let blocks = document.fields["blocks"].as_array_mut().expect("blocks");
    blocks[0]["retired"] = json!("hero");
    blocks[2]["columns"][0]["retired"] = json!("column");
    blocks.push(json!({"_type": "retired", "_uid": id("uid.retired")}));
    edit_hero(&mut blocks[0]);
    let mut tx = app.storage().begin().await.expect("transaction");
    tx.write_draft(
        leaf("leaf.about"),
        "demo-nl",
        DraftWrite {
            expected: None,
            document,
            stamp: lab::stamp(),
        },
    )
    .await
    .expect("store the old document");
    tx.commit().await.expect("commit");
    save(
        app,
        "ada",
        "leaf.about",
        "demo-nl",
        json!({"title": "Original"}),
        None,
    )
    .await
    .revision
}

#[laravel::test]
async fn a_restore_applies_the_old_revisions_read_form_to_its_own_stored_fields() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let old = about_before_schema_change(&app, |_| {}).await;
    save(
        &app,
        "ada",
        "leaf.about",
        "demo-nl",
        json!({"title": "Today", "blocks": []}),
        None,
    )
    .await;

    let restored = restore_at_current(&app, "ada", "leaf.about", "demo-nl", old)
        .await
        .expect("restore after the schema change");

    let fields = stored_about(&app).await.fields;
    assert_eq!(fields["title"], "Original");
    assert_eq!(fields["retired"], "page");
    assert_eq!(fields["seo"]["retired"], "seo");
    assert_eq!(fields["seo"]["meta_title"], "");
    assert_eq!(fields["blocks"][0]["heading"], "Over Oxleaf");
    assert_eq!(fields["blocks"][0]["retired"], "hero");
    assert_eq!(fields["blocks"][2]["columns"][0]["retired"], "column");
    assert_eq!(fields["blocks"].as_array().expect("blocks").len(), 5);
    let storage = app.storage();
    let revision = |number| storage.revision(leaf("leaf.about"), "demo-nl", number);
    assert_eq!(
        revision(restored.revision)
            .await
            .expect("read")
            .expect("restored")
            .document
            .fields,
        fields
    );
    assert_eq!(
        revision(old)
            .await
            .expect("read")
            .expect("old")
            .document
            .fields["blocks"][5]["_type"],
        "retired"
    );
}

#[laravel::test]
async fn a_restore_still_rejects_an_old_value_over_the_current_limit() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let old =
        about_before_schema_change(&app, |hero| hero["heading"] = json!("x".repeat(81))).await;
    let saved = save(
        &app,
        "ada",
        "leaf.about",
        "demo-nl",
        json!({"blocks": []}),
        None,
    )
    .await;

    let error = restore_at_current(&app, "ada", "leaf.about", "demo-nl", old)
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
    assert_eq!(
        current(&app, "ada", "leaf.about", "demo-nl").await,
        saved.version
    );
    assert_eq!(stored_about(&app).await.fields["blocks"], json!([]));
}

#[laravel::test]
async fn ac_revision_14_restoring_the_live_revision_makes_services_published_again() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let saved = restore_at_current(&app, "ada", "leaf.services", "demo-en", 2)
        .await
        .expect("ada restores revision 2");

    assert_eq!(saved.revision, 4, "{saved:?}");
    assert_eq!(saved.status, Status::Published, "{saved:?}");
    let draft = draft_of(&app, "leaf.services", "demo-en").await;
    let second = revision_get(&app, "ada", "leaf.services", "demo-en", 2)
        .await
        .expect("ada reads revision 2");
    assert_eq!(draft["fields"], second["fields"]);
    // The restored working draft is the revision's document itself: the copy that revision 4 took
    // of it has the same content hash as revision 2.
    let stored = app
        .storage()
        .revisions(leaf("leaf.services"), "demo-en")
        .await
        .expect("revisions");
    assert_eq!((stored[0].number, stored[2].number), (4, 2));
    assert_eq!(stored[0].hash, stored[2].hash);
    let items = revision_list(&app, "ada", "leaf.services", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 4, "{newest:#}");
    assert_eq!(newest["event"], "restored");
    assert_eq!(newest["detail"], json!({ "from_revision": 2 }));
    assert_eq!(newest["is_draft"], true);
    let live = items
        .iter()
        .find(|item| item["number"] == 2)
        .unwrap_or_else(|| panic!("revision 2: {items:#?}"));
    assert_eq!(live["is_live"], true, "{live:#}");
    assert_eq!(newest_entry(&app).await["code"], "restored");
}

#[laravel::test]
async fn ac_revision_15_a_viewer_and_a_translator_may_not_restore() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hello = revision_count(&app, "leaf.helloOxleaf", "demo-en").await;
    let about = revision_count(&app, "leaf.about", "demo-nl").await;

    let viewer = restore_at_current(&app, "tess", "leaf.helloOxleaf", "demo-en", 1)
        .await
        .expect_err("tess only views demo-en");
    let translator = restore_at_current(&app, "tess", "leaf.about", "demo-nl", 1)
        .await
        .expect_err("tess only translates on demo-nl");

    assert_eq!(viewer.kind, ErrorKind::PermissionDenied, "{viewer}");
    assert_eq!(translator.kind, ErrorKind::PermissionDenied, "{translator}");
    assert_eq!(
        revision_count(&app, "leaf.helloOxleaf", "demo-en").await,
        hello
    );
    assert_eq!(revision_count(&app, "leaf.about", "demo-nl").await, about);
}

#[laravel::test]
async fn ac_revision_16_restoring_a_revision_that_does_not_exist_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = restore_at_current(&app, "ada", "leaf.services", "demo-en", 99)
        .await
        .expect_err("no revision 99");

    assert_eq!(not_found(&error), "revision");
    assert_eq!(revision_count(&app, "leaf.services", "demo-en").await, 3);
}

#[laravel::test]
async fn ac_revision_17_a_restore_syncs_the_shared_field_back_to_the_other_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "featured": false }),
        None,
    )
    .await;
    assert_eq!(
        draft_of(&app, "leaf.helloOxleaf", "demo-nl").await["fields"]["featured"],
        false
    );

    let saved = restore_at_current(&app, "ada", "leaf.helloOxleaf", "demo-en", 3)
        .await
        .expect("ada restores revision 3");

    let dutch = draft_of(&app, "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(dutch["fields"]["featured"], true, "{dutch:#}");
    assert_eq!(saved.synced_sites, ["demo-nl"]);
}

#[laravel::test]
async fn ac_revision_18_a_restore_keeps_the_working_drafts_slug() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "eddie", "leaf.contact", "demo-en").await;
    app.as_user("eddie")
        .dispatch(UpdateLeaf {
            leaf: leaf("leaf.contact"),
            site: handle("demo-en"),
            base_version: base,
            fields: None,
            slug: Some("contact-us".to_owned()),
            autosave_run: None,
        })
        .await
        .expect("eddie changes the slug");

    let saved = restore_at_current(&app, "eddie", "leaf.contact", "demo-en", 1)
        .await
        .expect("eddie restores revision 1");

    assert_eq!(saved.slug, "contact-us", "{saved:?}");
    assert_eq!(saved.path, "/contact-us", "{saved:?}");
    // Revision 1 holds the slug "contact"; the stored working draft kept its own.
    let first = revision_get(&app, "ada", "leaf.contact", "demo-en", 1)
        .await
        .expect("ada reads revision 1");
    assert_eq!(first["slug"], "contact", "{first:#}");
    let draft = draft_of(&app, "leaf.contact", "demo-en").await;
    assert_eq!(draft["slug"], "contact-us", "{draft:#}");
    assert_eq!(draft["path"], "/contact-us", "{draft:#}");
}

#[laravel::test]
async fn ac_revision_19_sixty_saves_give_sixty_one_revisions_without_a_gap() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut base = current(&app, "eddie", "leaf.contact", "demo-en").await;

    for n in 1..=60 {
        let saved = app
            .as_user("eddie")
            .dispatch(update(
                "leaf.contact",
                "demo-en",
                base,
                json!({ "title": format!("Contact {n}") }),
            ))
            .await
            .unwrap_or_else(|error| panic!("save {n}: {error}"));
        base = saved.version;
    }

    let numbers: Vec<u64> = revision_list(&app, "ada", "leaf.contact", "demo-en")
        .await
        .iter()
        .map(|item| item["number"].as_u64().expect("a number"))
        .collect();
    assert_eq!(numbers, (1..=61).rev().collect::<Vec<u64>>());
}

#[laravel::test]
async fn ac_revision_20_a_synced_save_appends_a_revision_on_the_other_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "eddie", "leaf.helloOxleaf", "demo-en").await;

    app.as_user("eddie")
        .dispatch(update(
            "leaf.helloOxleaf",
            "demo-en",
            base,
            json!({ "featured": false }),
        ))
        .await
        .expect("eddie saves the shared field");

    let items = revision_list(&app, "ada", "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(items.len(), 3, "{items:#?}");
    let newest = &items[0];
    assert_eq!(newest["event"], "updated", "{newest:#}");
    assert_eq!(newest["detail"], json!({ "synced_from": "demo-en" }));
    assert_eq!(newest["actor"]["kind"], "user");
    assert_eq!(newest["actor"]["user"], id("user.eddie"));
    assert_eq!(newest["is_draft"], true);
}

#[laravel::test]
async fn ac_revision_24_a_reader_without_view_is_denied_and_a_viewer_reads_the_history() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let bob = try_revision_list(&app, "bob", "leaf.services", "demo-en")
        .await
        .expect_err("bob may not view services");
    let tess = revision_list(&app, "tess", "leaf.services", "demo-en").await;

    assert_eq!(bob.kind, ErrorKind::PermissionDenied, "{bob}");
    assert_eq!(tess.len(), 3, "{tess:#?}");
}

#[laravel::test]
async fn an_item_has_exactly_its_members_and_never_the_autosave_run() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "ada", "leaf.about", "demo-en").await;
    let mut autosave = update("leaf.about", "demo-en", base, json!({ "title": "About 2" }));
    autosave.autosave_run = Some(Uuid::new_v4());
    app.as_user("ada")
        .dispatch(autosave)
        .await
        .expect("ada autosaves");

    let items = revision_list(&app, "ada", "leaf.about", "demo-en").await;
    let detail = revision_get(&app, "ada", "leaf.about", "demo-en", 3)
        .await
        .expect("ada reads revision 3");

    for item in &items {
        assert_eq!(keys(item), ROW_KEYS, "{item:#}");
    }
    assert_eq!(items[0]["number"], 3);
    assert_eq!(items[0]["detail"], json!({}), "{:#}", items[0]);
    let mut detail_keys = ROW_KEYS.map(str::to_owned).to_vec();
    detail_keys.extend(["fields".to_owned(), "slug".to_owned()]);
    detail_keys.sort();
    assert_eq!(keys(&detail), detail_keys, "{detail:#}");
    // The run is stored on the revision, but no read returns it.
    let stored = app
        .storage()
        .revisions(leaf("leaf.about"), "demo-en")
        .await
        .expect("revisions");
    assert!(stored[0].autosave_run.is_some());
}

#[laravel::test]
async fn revision_get_is_the_row_of_revision_list_with_the_fields_and_slug_of_leaf_get() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let items = revision_list(&app, "ada", "leaf.services", "demo-en").await;
    let mut detail = revision_get(&app, "ada", "leaf.services", "demo-en", 3)
        .await
        .expect("ada reads revision 3");
    let draft = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.services"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads the working draft");

    let object = detail.as_object_mut().expect("an object");
    let fields = object.remove("fields").expect("fields");
    let slug = object.remove("slug").expect("a slug");
    assert_eq!(detail, items[0]);
    // Revision 3 holds the working draft's content, so both read forms are the same.
    assert_eq!(fields, draft["fields"]);
    assert_eq!(slug, draft["slug"]);
}

#[laravel::test]
async fn revision_get_of_an_unknown_number_is_not_found_and_number_0_is_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let unknown = revision_get(&app, "ada", "leaf.services", "demo-en", 99)
        .await
        .expect_err("no revision 99");
    let zero = revision_get(&app, "ada", "leaf.services", "demo-en", 0)
        .await
        .expect_err("revisions start at 1");

    assert_eq!(not_found(&unknown), "revision");
    assert_eq!(zero.kind, ErrorKind::InvalidInput, "{zero}");
    assert_eq!(zero.to_json()["error"]["issues"][0]["pointer"], "/revision");
    assert_eq!(zero.to_json()["error"]["issues"][0]["code"], "range");
}

#[laravel::test]
async fn the_revisions_of_a_leaf_in_the_trash_are_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let listed = try_revision_list(&app, "ada", "leaf.oldPromo", "demo-en")
        .await
        .expect_err("the leaf is in the trash");
    let got = revision_get(&app, "ada", "leaf.oldPromo", "demo-en", 1)
        .await
        .expect_err("the leaf is in the trash");

    assert_eq!(not_found(&listed), "leaf");
    assert_eq!(not_found(&got), "leaf");
}

#[laravel::test]
async fn an_unknown_site_a_site_of_another_group_and_an_unknown_leaf_are_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let other_group = try_revision_list(&app, "ada", "leaf.about", "brand-b-en")
        .await
        .expect_err("leaf.about is not in brand-b");
    let unknown_site = try_revision_list(&app, "ada", "leaf.about", "nope")
        .await
        .expect_err("no site nope");
    let unknown_leaf = app
        .as_user("ada")
        .read_json(
            "revision_list",
            json!({ "leaf": "00000000-0000-4000-8000-00000000abcd", "site": "demo-en" }),
        )
        .await
        .expect_err("no such leaf");

    assert_eq!(not_found(&other_group), "leaf");
    assert_eq!(not_found(&unknown_site), "site");
    assert_eq!(not_found(&unknown_leaf), "leaf");
}

#[laravel::test]
async fn a_localization_without_a_document_has_no_revisions() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let items = revision_list(&app, "ada", "leaf.team", "demo-nl").await;

    assert!(items.is_empty(), "{items:#?}");
}

#[laravel::test]
async fn the_revision_the_scheduled_snapshot_holds_is_marked_scheduled() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let items = revision_list(&app, "ada", "leaf.spring", "demo-en").await;

    let marks: Vec<(u64, &str, bool, bool, bool)> = items
        .iter()
        .map(|item| {
            (
                item["number"].as_u64().expect("a number"),
                item["event"].as_str().expect("an event"),
                item["is_draft"] == true,
                item["is_live"] == true,
                item["is_scheduled"] == true,
            )
        })
        .collect();
    assert_eq!(
        marks,
        [
            (2, "scheduled", true, false, true),
            (1, "created", false, false, false)
        ]
    );
    assert_eq!(
        items[0]["detail"],
        json!({ "publish_at": "2026-12-08T09:00:00Z", "unpublish_at": null })
    );
}

#[laravel::test]
async fn the_two_commands_print_what_the_reads_answer() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let services = id("leaf.services");

    let list = app
        .command(&[
            "oxleaf:revision:list",
            "--as",
            "ada@oxleaf.test",
            "--leaf",
            &services,
            "--site",
            "demo-en",
            "--json",
        ])
        .await;
    let get = app
        .command(&[
            "oxleaf:revision:get",
            "--as",
            "ada@oxleaf.test",
            "--leaf",
            &services,
            "--site",
            "demo-en",
            "--revision",
            "2",
            "--json",
        ])
        .await;

    assert_eq!(list.exit_code, 0, "{list:?}");
    assert!(list.stderr.is_empty(), "{list:?}");
    assert_eq!(
        one_json_line(&list.stdout),
        try_revision_list(&app, "ada", "leaf.services", "demo-en")
            .await
            .expect("ada lists the revisions")
    );
    assert_eq!(get.exit_code, 0, "{get:?}");
    assert!(get.stderr.is_empty(), "{get:?}");
    assert_eq!(
        one_json_line(&get.stdout),
        revision_get(&app, "ada", "leaf.services", "demo-en", 2)
            .await
            .expect("ada reads revision 2")
    );
    // Not found exits with 5 and the error on standard error.
    let missing = app
        .command(&[
            "oxleaf:revision:get",
            "--as",
            "ada@oxleaf.test",
            "--leaf",
            &services,
            "--site",
            "demo-en",
            "--revision",
            "99",
            "--json",
        ])
        .await;
    assert_eq!(missing.exit_code, 5, "{missing:?}");
    assert_eq!(
        one_json_line(&missing.stderr)["error"]["resource"],
        "revision"
    );
}

#[laravel::test]
async fn the_public_record_revision_appends_at_the_app_clocks_now_and_points_the_draft_to_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .set("2026-12-02T08:00:00Z".parse().expect("a time"));
    let eddie = UserId::from_uuid(fixture_id("user.eddie")).expect("never nil");
    let actor = ActorRef {
        namespace: None,
        kind: ActorKind::User,
        user: Some(eddie),
        name: Some("Eddie Editor".to_owned()),
        token: None,
        token_name: None,
    };

    let mut tx = app.storage().begin().await.expect("a transaction");
    let number = record_revision(
        &mut tx,
        leaf("leaf.contact"),
        "demo-en",
        RevisionEvent::Copied,
        json!({ "from_site": "demo-nl" }),
        &actor,
        Source::Cli,
        None,
    )
    .await
    .expect("the revision is recorded");
    tx.commit().await.expect("commits");

    assert_eq!(number, 2);
    let head = app
        .storage()
        .head(leaf("leaf.contact"), "demo-en")
        .await
        .expect("head reads")
        .expect("a row");
    assert_eq!(head.draft_revision, Some(2));
    assert_eq!(head.last_revision, 2);
    let items = revision_list(&app, "ada", "leaf.contact", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 2, "{newest:#}");
    assert_eq!(newest["event"], "copied");
    assert_eq!(newest["detail"], json!({ "from_site": "demo-nl" }));
    assert_eq!(newest["at"], "2026-12-02T08:00:00Z");
    assert_eq!(
        newest["actor"],
        json!({ "kind": "user", "user": eddie.to_string(), "name": "Eddie Editor" })
    );
    assert_eq!(newest["source"], "cli");
    assert_eq!(newest["is_draft"], true);
    assert_eq!(items[1]["is_draft"], false);
    // The revision copies the working draft.
    let copied = revision_get(&app, "ada", "leaf.contact", "demo-en", 2)
        .await
        .expect("ada reads revision 2");
    let draft = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.contact"), "site": "demo-en" }),
        )
        .await
        .expect("ada reads the working draft");
    assert_eq!(copied["fields"], draft["fields"]);
    assert_eq!(draft["draft"]["revision"], 2);
}

#[laravel::test]
async fn record_revision_stores_a_token_actor_with_its_names() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = ActorRef {
        namespace: None,
        kind: ActorKind::Token,
        user: Some(UserId::from_uuid(fixture_id("user.paula")).expect("never nil")),
        name: Some("Paula Publisher".to_owned()),
        token: Some(
            oxleaf::id::TokenId::from_uuid(fixture_id("token.contentAgent")).expect("never nil"),
        ),
        token_name: Some("Content agent".to_owned()),
    };

    let mut tx = app.storage().begin().await.expect("a transaction");
    record_revision(
        &mut tx,
        leaf("leaf.contact"),
        "demo-en",
        RevisionEvent::Updated,
        Value::Object(Map::new()),
        &agent,
        Source::Mcp,
        None,
    )
    .await
    .expect("the revision is recorded");
    tx.commit().await.expect("commits");

    let newest = &revision_list(&app, "ada", "leaf.contact", "demo-en").await[0];
    assert_eq!(newest["actor"], serde_json::to_value(&agent).expect("JSON"));
    assert_eq!(newest["source"], "mcp");
    assert_eq!(newest["at"], "2026-12-01T12:00:00Z");
}

/// `HarnessMini` with the note `leaf.lab.a` on `lab-en`, which `uma` created: its revision 1.
async fn mini_with_a_note() -> TestApp {
    let app = harness_mini::builder().build().await;
    {
        let mut seed = app.seed();
        seed.at("2026-11-10T09:00:00Z");
        seed.leaf(
            "leaf.lab.a",
            "note",
            None,
            "lab-en",
            "",
            json!({ "title": "One" }),
            By::User("user.uma"),
        )
        .await;
    }
    app
}

/// The (number, event, title of `revision_get`) of every revision of `leaf.lab.a` on `lab-en`,
/// highest number first, with the marks of the working draft, the live version and the
/// scheduled snapshot.
async fn lab_history(app: &TestApp) -> Vec<(u64, String, String, [bool; 3])> {
    let mut history = Vec::new();
    for item in revision_list(app, "uma", "leaf.lab.a", "lab-en").await {
        let number = item["number"].as_u64().expect("a number");
        let revision = revision_get(
            app,
            "uma",
            "leaf.lab.a",
            "lab-en",
            u32::try_from(number).expect("small"),
        )
        .await
        .expect("uma reads the revision");
        history.push((
            number,
            item["event"].as_str().expect("an event").to_owned(),
            revision["fields"]["title"]
                .as_str()
                .expect("a title")
                .to_owned(),
            [
                item["is_draft"] == true,
                item["is_live"] == true,
                item["is_scheduled"] == true,
            ],
        ));
    }
    history
}

/// A storage stamp of `uma` at the app clock's now.
fn uma_now(app: &TestApp) -> Stamp {
    let uma = UserId::from_uuid(fixture_id("user.uma")).expect("never nil");
    Stamp {
        actor: StampActor::User(uma),
        source: StampSource::Admin,
        at: app.clock().now(),
        names: StampNames {
            user: Some(uma),
            name: Some("Uma Lab".to_owned()),
            token_name: None,
        },
    }
}

/// History as `(number, event, title, [draft, live, scheduled])`, for the assertions.
fn entry(
    number: u64,
    event: &str,
    title: &str,
    marks: [bool; 3],
) -> (u64, String, String, [bool; 3]) {
    (number, event.to_owned(), title.to_owned(), marks)
}

#[laravel::test]
async fn an_autosave_after_the_seeds_publish_appends_a_revision() {
    let app = mini_with_a_note().await;
    let run = Uuid::new_v4();
    save(
        &app,
        "uma",
        "leaf.lab.a",
        "lab-en",
        json!({ "title": "Two" }),
        Some(run),
    )
    .await;
    app.seed()
        .publish("leaf.lab.a", "lab-en", By::User("user.uma"))
        .await;

    let saved = save(
        &app,
        "uma",
        "leaf.lab.a",
        "lab-en",
        json!({ "title": "Four" }),
        Some(run),
    )
    .await;

    assert_eq!(saved.revision, 4);
    assert_eq!(
        lab_history(&app).await,
        [
            entry(4, "updated", "Four", [true, false, false]),
            entry(3, "published", "Two", [false, true, false]),
            entry(2, "updated", "Two", [false, false, false]),
            entry(1, "created", "One", [false, false, false]),
        ]
    );
}

#[laravel::test]
async fn a_run_whose_revision_the_live_version_or_the_scheduled_snapshot_holds_appends() {
    let app = mini_with_a_note().await;
    let a = leaf("leaf.lab.a");
    let run = Uuid::new_v4();
    save(
        &app,
        "uma",
        "leaf.lab.a",
        "lab-en",
        json!({ "title": "Two" }),
        Some(run),
    )
    .await;
    // The live version becomes a copy of the working draft, so it points to the run's revision 2;
    // no revision is added, and revision 2 is still the newest.
    let mut tx = app.storage().begin().await.expect("a transaction");
    tx.publish(a, "lab-en", PublishFrom::Draft, uma_now(&app))
        .await
        .expect("publishes");
    tx.commit().await.expect("commits");

    let live = save(
        &app,
        "uma",
        "leaf.lab.a",
        "lab-en",
        json!({ "title": "Three" }),
        Some(run),
    )
    .await;

    assert_eq!(live.revision, 3);
    // The same for the scheduled snapshot, which now points to the run's revision 3.
    let mut tx = app.storage().begin().await.expect("a transaction");
    tx.snapshot_scheduled(a, "lab-en", uma_now(&app))
        .await
        .expect("snapshots");
    tx.commit().await.expect("commits");

    let scheduled = save(
        &app,
        "uma",
        "leaf.lab.a",
        "lab-en",
        json!({ "title": "Four" }),
        Some(run),
    )
    .await;

    assert_eq!(scheduled.revision, 4);
    assert_eq!(
        lab_history(&app).await,
        [
            entry(4, "updated", "Four", [true, false, false]),
            entry(3, "updated", "Three", [false, false, true]),
            entry(2, "updated", "Two", [false, true, false]),
            entry(1, "created", "One", [false, false, false]),
        ]
    );
}

#[laravel::test]
async fn a_tokens_run_and_its_owners_run_do_not_share_a_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = app.as_token("token.contentAgent");
    let run = Uuid::new_v4();
    let mut revisions = Vec::new();

    for (by_agent, title) in [
        (true, "About one"),
        (true, "About two"),
        (false, "About three"),
        (true, "About four"),
    ] {
        let saved = if by_agent {
            let detail = agent
                .read_json(
                    "leaf_get",
                    json!({ "leaf": id("leaf.about"), "site": "demo-en" }),
                )
                .await
                .expect("the agent reads the leaf");
            let base =
                Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1");
            let action = UpdateLeaf {
                autosave_run: Some(run),
                ..update("leaf.about", "demo-en", base, json!({ "title": title }))
            };
            agent.dispatch(action).await.expect("the agent autosaves")
        } else {
            save(
                &app,
                "paula",
                "leaf.about",
                "demo-en",
                json!({ "title": title }),
                Some(run),
            )
            .await
        };
        revisions.push(saved.revision);
    }

    // The token's saves share a revision; its owner's save of the same run does not join it,
    // and the token's next save does not join the owner's.
    assert_eq!(revisions, [3, 3, 4, 5]);
    let items = revision_list(&app, "ada", "leaf.about", "demo-en").await;
    assert_eq!(items.len(), 5, "{items:#?}");
    let kinds: Vec<&Value> = items[..3]
        .iter()
        .map(|item| &item["actor"]["kind"])
        .collect();
    assert_eq!(kinds, ["token", "user", "token"]);
    assert_eq!(items[1]["actor"]["user"], id("user.paula"));
    assert_eq!(items[0]["actor"]["user"], id("user.paula"));
}

#[laravel::test]
async fn a_coalescing_save_emits_leaf_updated_with_autosave_true_and_is_in_the_write_log() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();
    let first = save(
        &app,
        "ada",
        "leaf.about",
        "demo-en",
        json!({ "title": "About one" }),
        Some(run),
    )
    .await;

    let second = save(
        &app,
        "ada",
        "leaf.about",
        "demo-en",
        json!({ "title": "About two" }),
        Some(run),
    )
    .await;

    assert_eq!((first.revision, second.revision), (3, 3));
    let updated: Vec<Value> = app
        .events()
        .iter()
        .filter(|event| event.name() == "LeafUpdated")
        .map(ContentEvent::to_json)
        .collect();
    assert_eq!(updated.len(), 2, "{updated:#?}");
    let last = &updated[1];
    assert_eq!(last["autosave"], true, "{last:#}");
    assert_eq!(last["revision"], 3);
    assert_eq!(last["version"], second.version.get());
    assert_eq!(last["leaf"], id("leaf.about"));
    assert_eq!(last["site"], "demo-en");
    let log = app.write_log();
    let saves: Vec<_> = log
        .iter()
        .filter(|entry| entry.action == "UpdateLeaf")
        .collect();
    assert_eq!(saves.len(), 2, "{log:?}");
    assert_eq!(saves[1].leaf, Some(leaf("leaf.about")));
    assert_eq!(saves[1].site.as_deref(), Some("demo-en"));
    // The run's one audit entry is the one of the save that appended its revision.
    let audit = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada lists the audit log");
    assert_eq!(audit["total"], 11);
    let newest = &audit["items"][0];
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(newest["details"]["revision"], 3);
    assert_eq!(newest["details"]["previous_revision"], 2);
}

#[laravel::test]
async fn a_save_without_a_run_after_a_run_appends_and_so_does_the_runs_next_autosave() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run = Uuid::new_v4();
    let mut seen = Vec::new();

    for (title, run) in [
        ("About one", Some(run)),
        ("About two", None),
        ("About three", Some(run)),
    ] {
        let saved = save(
            &app,
            "ada",
            "leaf.about",
            "demo-en",
            json!({ "title": title }),
            run,
        )
        .await;
        seen.push((
            saved.revision,
            revision_count(&app, "leaf.about", "demo-en").await,
            audit_count(&app).await,
        ));
    }

    assert_eq!(seen, [(3, 3, 11), (4, 4, 12), (5, 5, 13)]);
    let stored: Vec<(u32, Option<Uuid>)> = app
        .storage()
        .revisions(leaf("leaf.about"), "demo-en")
        .await
        .expect("revisions")
        .iter()
        .take(3)
        .map(|meta| (meta.number, meta.autosave_run))
        .collect();
    assert_eq!(stored, [(5, Some(run)), (4, None), (3, Some(run))]);
}

#[laravel::test]
async fn a_restore_with_a_stale_base_version_is_stale_and_changes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let read = current(&app, "paula", "leaf.services", "demo-en").await;
    save(
        &app,
        "eddie",
        "leaf.services",
        "demo-en",
        json!({ "title": "Services 2" }),
        None,
    )
    .await;
    let events = app.events().len();
    let writes = app.write_log().len();

    let error = app
        .as_user("paula")
        .dispatch(restore("leaf.services", "demo-en", read, 1))
        .await
        .expect_err("the base version is stale");

    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    let json = error.to_json();
    assert_eq!(json["error"]["current_version"], read.get() + 1, "{json:#}");
    assert_eq!(json["error"]["actor"]["name"], "Eddie Editor");
    assert_eq!(json["error"]["at"], "2026-12-01T12:00:00Z");
    assert_eq!(
        current(&app, "ada", "leaf.services", "demo-en").await.get(),
        read.get() + 1
    );
    assert_eq!(
        draft_of(&app, "leaf.services", "demo-en").await["fields"]["title"],
        "Services 2"
    );
    assert_eq!(revision_count(&app, "leaf.services", "demo-en").await, 4);
    assert_eq!(audit_count(&app).await, 11);
    assert_eq!(app.events().len(), events);
    assert_eq!(app.write_log().len(), writes);
}

#[laravel::test]
async fn a_restore_on_a_site_where_the_leaf_is_disabled_is_a_not_enabled_conflict() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let services = leaf("leaf.services");
    let base = app
        .storage()
        .head(services, "demo-nl")
        .await
        .expect("head reads")
        .and_then(|head| head.version)
        .expect("a version");
    let ada = UserId::from_uuid(fixture_id("user.ada")).expect("never nil");
    let mut tx = app.storage().begin().await.expect("a transaction");
    tx.set_enabled(
        services,
        "demo-nl",
        false,
        Stamp {
            actor: StampActor::User(ada),
            source: StampSource::Admin,
            at: app.clock().now(),
            names: StampNames {
                user: Some(ada),
                name: Some("Ada Admin".to_owned()),
                token_name: None,
            },
        },
    )
    .await
    .expect("disables");
    tx.commit().await.expect("commits");

    let error = app
        .as_user("ada")
        .dispatch(restore("leaf.services", "demo-nl", base, 1))
        .await
        .expect_err("the leaf is disabled on demo-nl");

    assert_eq!(error.kind, ErrorKind::Conflict, "{error}");
    let json = error.to_json();
    assert_eq!(json["error"]["reason"], "not_enabled", "{json:#}");
    assert_eq!(json["error"]["details"], json!({ "site": "demo-nl" }));
    assert_eq!(revision_count(&app, "leaf.services", "demo-nl").await, 2);
}

#[laravel::test]
async fn a_restore_of_a_leaf_in_the_trash_is_trashed() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch(restore(
            "leaf.oldPromo",
            "demo-en",
            Version::new(1).expect("a version"),
            1,
        ))
        .await
        .expect_err("the leaf is in the trash");

    assert_eq!(error.kind, ErrorKind::Trashed, "{error}");
}

#[laravel::test]
async fn an_unknown_revision_is_not_found_after_the_permission_and_before_a_stale_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let stale = Version::new(1).expect("a version");

    let denied = app
        .as_user("tess")
        .dispatch(restore("leaf.services", "demo-en", stale, 99))
        .await
        .expect_err("tess only views demo-en");
    let unknown = app
        .as_user("ada")
        .dispatch(restore("leaf.services", "demo-en", stale, 99))
        .await
        .expect_err("no revision 99");
    let unknown_site = app
        .as_user("ada")
        .dispatch(restore("leaf.services", "nope", stale, 1))
        .await
        .expect_err("no site nope");
    let other_group = app
        .as_user("ada")
        .dispatch(restore("leaf.services", "brand-b-en", stale, 1))
        .await
        .expect_err("leaf.services is not in brand-b");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(not_found(&unknown), "revision");
    assert_eq!(not_found(&unknown_site), "site");
    assert_eq!(not_found(&other_group), "leaf");
}

#[laravel::test]
async fn restoring_the_revision_the_working_draft_points_to_appends_a_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = current(&app, "eddie", "leaf.services", "demo-en").await;

    let saved = app
        .as_user("eddie")
        .dispatch(restore("leaf.services", "demo-en", before, 3))
        .await
        .expect("eddie restores revision 3");

    assert_eq!(saved.revision, 4, "{saved:?}");
    assert_eq!(saved.version.get(), before.get() + 1);
    assert_eq!(saved.status, Status::Changed);
    assert_eq!(saved.slug, "services");
    assert_eq!(saved.path, "/services");
    assert!(saved.synced_sites.is_empty(), "{saved:?}");
    let items = revision_list(&app, "ada", "leaf.services", "demo-en").await;
    assert_eq!(numbers(&items), [4, 3, 2, 1]);
    assert_eq!(items[0]["event"], "restored");
    assert_eq!(items[0]["detail"], json!({ "from_revision": 3 }));
    assert_eq!(items[0]["actor"]["user"], id("user.eddie"));
    assert_eq!(items[0]["source"], "admin");
    assert_eq!(items[0]["is_draft"], true);
    assert_eq!(items[1]["is_draft"], false);
    assert_eq!(audit_count(&app).await, 11);
}

#[laravel::test]
async fn a_restore_is_audited_with_its_four_details_and_emits_revision_restored() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let saved = restore_at_current(&app, "ada", "leaf.services", "demo-en", 2)
        .await
        .expect("ada restores revision 2");

    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "restored", "{entry:#}");
    assert_eq!(entry["action"], "RestoreRevision");
    assert_eq!(entry["actor"]["user"], id("user.ada"));
    assert_eq!(entry["source"], "admin");
    assert_eq!(entry["target"]["kind"], "leaf");
    assert_eq!(entry["target"]["id"], id("leaf.services"));
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(entry["site_group"], "demo");
    assert_eq!(
        entry["details"],
        json!({ "from_revision": 2, "previous_revision": 3, "revision": 4, "synced_sites": [] })
    );
    let events = app.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].name(), "RevisionRestored");
    let event = events[0].to_json();
    assert_eq!(
        keys(&event),
        [
            "action",
            "actor",
            "at",
            "event",
            "from_revision",
            "leaf",
            "revision",
            "site",
            "source",
            "synced_sites"
        ],
        "{event:#}"
    );
    assert_eq!(event["event"], "RevisionRestored");
    assert_eq!(event["action"], "RestoreRevision");
    assert_eq!(event["leaf"], id("leaf.services"));
    assert_eq!(event["site"], "demo-en");
    assert_eq!(event["from_revision"], 2);
    assert_eq!(event["revision"], saved.revision);
    assert_eq!(event["synced_sites"], json!([]));
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "RestoreRevision");
    assert_eq!(log[0].leaf, Some(leaf("leaf.services")));
    assert_eq!(log[0].site.as_deref(), Some("demo-en"));
}

#[laravel::test]
async fn the_input_of_revision_restore_requires_its_four_fields_and_refuses_revision_0() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();
    let entry = actions
        .get("revision_restore")
        .expect("revision_restore is registered");
    let base = current(&app, "ada", "leaf.services", "demo-en").await;

    let mut required: Vec<&str> = entry.input_schema["required"]
        .as_array()
        .expect("a required list")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    required.sort_unstable();
    assert_eq!(required, ["base_version", "leaf", "revision", "site"]);
    assert_eq!(
        keys(&entry.input_schema["properties"]),
        ["base_version", "leaf", "revision", "site"]
    );
    assert_eq!(entry.input_schema["properties"]["revision"]["minimum"], 1);
    let zero = app
        .as_user("ada")
        .dispatch_json(
            "revision_restore",
            json!({
                "leaf": id("leaf.services"), "site": "demo-en",
                "base_version": base.get(), "revision": 0,
            }),
        )
        .await
        .expect_err("revisions start at 1");
    assert_eq!(zero.kind, ErrorKind::InvalidInput, "{zero}");
    assert_eq!(zero.to_json()["error"]["issues"][0]["pointer"], "/revision");
    assert_eq!(zero.to_json()["error"]["issues"][0]["code"], "range");
    let missing = app
        .as_user("ada")
        .dispatch_json(
            "revision_restore",
            json!({ "leaf": id("leaf.services"), "site": "demo-en", "revision": 2 }),
        )
        .await
        .expect_err("base_version is required");
    assert_eq!(missing.kind, ErrorKind::InvalidInput, "{missing}");
    assert_eq!(
        missing.to_json()["error"]["issues"][0]["pointer"],
        "/base_version"
    );
    assert_eq!(missing.to_json()["error"]["issues"][0]["code"], "missing");
    assert_eq!(revision_count(&app, "leaf.services", "demo-en").await, 3);
    assert_eq!(current(&app, "ada", "leaf.services", "demo-en").await, base);
}

#[laravel::test]
async fn oxleaf_revision_restore_through_the_binary_restores_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = current_version(&app, "ada", "leaf.services", "demo-en").await;
    let args = [
        "oxleaf:revision:restore",
        "--as",
        "ada@oxleaf.test",
        "--leaf",
        &id("leaf.services"),
        "--site",
        "demo-en",
        "--base-version",
        &v.to_string(),
        "--revision",
        "2",
    ]
    .map(str::to_owned);

    let output = starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let saved = one_json_line(&output.stdout);
    assert_eq!(saved["revision"], 4, "{saved:#}");
    assert_eq!(saved["version"], v + 1);
    assert_eq!(saved["status"], "published");
    let items = revision_list(&app, "ada", "leaf.services", "demo-en").await;
    assert_eq!(items.len(), 4, "{items:#?}");
    assert_eq!(items[0]["event"], "restored");
    assert_eq!(items[0]["source"], "cli");
    assert_eq!(items[0]["actor"]["user"], id("user.ada"));
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "restored", "{entry:#}");
    assert_eq!(entry["source"], "cli");
    assert_eq!(audit_count(&app).await, 11);
}

#[laravel::test]
async fn revision_restore_over_mcp_restores_once_as_the_token() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = agent_version(
        &app,
        oxleaf::testing::ux::FIXTURE_AGENT_TOKEN,
        "leaf.helloOxleaf",
        "demo-en",
    )
    .await;

    let response = call_tool(
        &app,
        oxleaf::testing::ux::FIXTURE_AGENT_TOKEN,
        "revision_restore",
        json!({
            "leaf": id("leaf.helloOxleaf"), "site": "demo-en",
            "base_version": v, "revision": 2,
        }),
    )
    .await;

    assert_eq!(
        mcp_result(&response)["isError"],
        false,
        "{:#}",
        response.message
    );
    let saved = structured(&response);
    assert_eq!(saved["revision"], 4, "{saved:#}");
    assert_eq!(saved["version"], v + 1);
    let items = revision_list(&app, "ada", "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(items.len(), 4, "{items:#?}");
    assert_eq!(items[0]["event"], "restored");
    assert_eq!(items[0]["detail"], json!({ "from_revision": 2 }));
    assert_eq!(items[0]["source"], "mcp");
    assert_eq!(items[0]["actor"]["kind"], "token");
    assert_eq!(items[0]["actor"]["token"], id("token.contentAgent"));
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "restored", "{entry:#}");
    assert_eq!(entry["source"], "mcp");
    assert_eq!(audit_count(&app).await, 11);
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "RestoreRevision");
    assert_eq!(log[0].source, Source::Mcp);
}

#[laravel::test]
async fn ac_revision_21_a_save_and_a_publish_leave_earlier_revisions_unchanged() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut recorded = Vec::new();
    for number in 1..=3 {
        recorded.push(
            revision_get(&app, "ada", "leaf.services", "demo-en", number)
                .await
                .unwrap_or_else(|error| panic!("revision {number}: {error}")),
        );
    }

    save(
        &app,
        "eddie",
        "leaf.services",
        "demo-en",
        json!({ "title": "Services 2" }),
        None,
    )
    .await;
    crate::publish::publish_now(&app, "paula", "leaf.services", "demo-en")
        .await
        .expect("paula publishes services");

    assert_eq!(revision_count(&app, "leaf.services", "demo-en").await, 5);
    for (number, before) in (1..=3).zip(&recorded) {
        let after = revision_get(&app, "ada", "leaf.services", "demo-en", number)
            .await
            .unwrap_or_else(|error| panic!("revision {number}: {error}"));
        for member in ["at", "actor", "event", "fields", "slug"] {
            assert_eq!(
                after[member], before[member],
                "{number} {member}: {after:#}"
            );
        }
    }
}

#[laravel::test]
async fn ac_revision_23_a_first_enable_records_revision_1_copied_or_created() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");

    ada.dispatch_json(
        "leaf_enable",
        json!({
            "leaf": id("leaf.team"), "site": "demo-nl",
            "start_from": "copy", "source": "demo-en",
        }),
    )
    .await
    .expect("ada enables team as a copy");
    ada.dispatch_json(
        "leaf_enable",
        json!({ "leaf": id("leaf.longPage"), "site": "demo-nl", "start_from": "empty" }),
    )
    .await
    .expect("ada enables the long page empty");

    let team = revision_list(&app, "ada", "leaf.team", "demo-nl").await;
    assert_eq!(team.len(), 1, "{team:#?}");
    assert_eq!(team[0]["number"], 1, "{team:#?}");
    assert_eq!(team[0]["event"], "copied", "{team:#?}");
    assert_eq!(team[0]["detail"], json!({ "from_site": "demo-en" }));
    let long = revision_list(&app, "ada", "leaf.longPage", "demo-nl").await;
    assert_eq!(long.len(), 1, "{long:#?}");
    assert_eq!(long[0]["number"], 1, "{long:#?}");
    assert_eq!(long[0]["event"], "created", "{long:#?}");
}

#[laravel::test]
async fn ac_revision_22_a_copy_from_another_site_appends_a_revision_copied() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "tess", "leaf.about", "demo-nl").await;

    app.as_user("tess")
        .dispatch_json(
            "leaf_translate",
            json!({
                "leaf": id("leaf.about"), "site": "demo-nl", "source": "demo-en",
                "mode": "replace", "base_version": base.get(),
            }),
        )
        .await
        .expect("tess copies from demo-en");

    let items = revision_list(&app, "ada", "leaf.about", "demo-nl").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 4, "{newest:#}");
    assert_eq!(newest["event"], "copied", "{newest:#}");
    assert_eq!(newest["detail"], json!({ "from_site": "demo-en" }));
    assert_eq!(newest["actor"]["kind"], "user", "{newest:#}");
    assert_eq!(newest["actor"]["user"], id("user.tess"), "{newest:#}");
}
