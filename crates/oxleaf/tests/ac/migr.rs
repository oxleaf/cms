//! MIGR: tolerant reads across a schema change, and the content migrations: their registration,
//! the runner, `verify` and the command `oxleaf:content:migrate`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs; the others check what the
//! ACs stand on and carry no AC ID. "Leaf One" is created by `root` with `CreateLeaf`, published
//! through the storage writes that `PublishLeaf` makes (the live version, revision #2 "published"
//! and the pointer of the live version to it), and updated by `root` with `UpdateLeaf`. Every test
//! runs on both databases; the check of the `starter` binary runs it through `TestApp::bin` on the
//! test's database, which the gate `build` builds.

use oxleaf::ErrorKind;
use oxleaf::Oxleaf;
use oxleaf::action::{Handle, Source};
use oxleaf::audit::{ActorKind, ActorRef};
use oxleaf::editorial::{
    CreateLeaf, LeafSaved, RevisionEvent, ScheduleLeaf, UpdateLeaf, record_revision,
};
use oxleaf::id::{LeafId, UserId};
use oxleaf::migrate::{
    AppliedMigration, ContentMigration, DocProblem, DocVariant, MigrationFailure, MigrationPlan,
    MigrationReport, Migrations, RunOptions,
};
use oxleaf::schema::{ContentType as _, MigrationIdError, SchemaError, Tier};
use oxleaf::storage::{
    DocKind, PublishFrom, Stamp, StampActor, StampNames, StampSource, Variant, Version,
};
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use serde_json::{Map, Value, json};

use crate::schemas::mig::{self, M1, M2, M3, M4, M5, M6, M7};

/// The one site the tests write on.
const SITE: &str = "main-en";

/// The table of the applied migrations.
const TABLE: &str = "oxleaf_content_migrations";

fn handle(text: &str) -> Handle {
    Handle::new(text).expect("a handle")
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().expect("an object").clone()
}

/// The identifier of `root`.
fn root_id() -> UserId {
    UserId::from_uuid(fixture_id("user.root")).expect("never nil")
}

/// An app with a registration of `Mig` and `root` provisioned.
async fn app_with(configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static) -> TestApp {
    TestApp::builder()
        .configure(configure)
        .user(mig::root())
        .build()
        .await
}

/// `Mig` with the migration `M` registered.
fn mig_with<M: ContentMigration>(ox: &mut Oxleaf) {
    mig::configure(ox);
    ox.migration::<M>();
}

/// `root` creates a `post` on `main-en` under `parent` (the tree's root when `None`).
async fn create(app: &TestApp, parent: Option<LeafId>, fields: Value) -> LeafSaved {
    app.as_user("root")
        .dispatch(CreateLeaf {
            site: handle(SITE),
            content_type: handle("post"),
            parent,
            position: None,
            slug: None,
            fields: object(fields),
        })
        .await
        .unwrap_or_else(|error| panic!("root creates a post: {error}"))
}

/// What `root` reads with `leaf_get` for a leaf on `main-en`: the working draft, or the live
/// version.
async fn leaf_get(app: &TestApp, leaf: LeafId, variant: &str) -> Value {
    app.as_user("root")
        .read_json(
            "leaf_get",
            json!({ "leaf": leaf.to_string(), "site": SITE, "variant": variant }),
        )
        .await
        .unwrap_or_else(|error| panic!("root reads the {variant} of {leaf}: {error}"))
}

/// The working draft's version of a leaf, as `leaf_get` returns it.
async fn version(app: &TestApp, leaf: LeafId) -> Version {
    let detail = leaf_get(app, leaf, "draft").await;
    Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1")
}

/// `UpdateLeaf` of a leaf on `main-en` with `fields`, based on `base`.
fn update_at(leaf: LeafId, base: Version, fields: Value) -> UpdateLeaf {
    UpdateLeaf {
        leaf,
        site: handle(SITE),
        base_version: base,
        fields: Some(object(fields)),
        slug: None,
        autosave_run: None,
    }
}

/// `root` updates a leaf on `main-en` at its current version.
async fn update(app: &TestApp, leaf: LeafId, fields: Value) -> LeafSaved {
    let base = version(app, leaf).await;
    app.as_user("root")
        .dispatch(update_at(leaf, base, fields))
        .await
        .unwrap_or_else(|error| panic!("root updates {leaf}: {error}"))
}

/// What `PublishLeaf` by `root` stores for a leaf on `main-en`: the working draft becomes the live
/// version, revision "published" is appended, and the live version points to it.
async fn publish(app: &TestApp, leaf: LeafId) {
    let root = root_id();
    let stamp = Stamp {
        actor: StampActor::User(root),
        source: StampSource::Admin,
        at: app.clock().now(),
        names: StampNames {
            user: Some(root),
            name: Some("Root".to_owned()),
            token_name: None,
        },
    };
    let actor = ActorRef {
        namespace: None,
        kind: ActorKind::User,
        user: Some(root),
        name: Some("Root".to_owned()),
        token: None,
        token_name: None,
    };
    let mut tx = app.storage().begin().await.expect("a transaction");
    tx.publish(leaf, SITE, PublishFrom::Draft, stamp)
        .await
        .expect("publishes");
    let number = record_revision(
        &mut tx,
        leaf,
        SITE,
        RevisionEvent::Published,
        json!({}),
        &actor,
        Source::Admin,
        None,
    )
    .await
    .expect("the revision is recorded");
    tx.set_revision_pointer(leaf, SITE, DocKind::Live, Some(number))
        .await
        .expect("the live version points to its revision");
    tx.commit().await.expect("commits");
}

/// Leaf One: created with `{ "title": "One", "summary": "A" }`, published, and updated with
/// `{ "summary": "B" }`: revisions #1 (created), #2 (published) and #3 (updated).
async fn leaf_one(app: &TestApp) -> LeafId {
    let leaf = create(app, None, json!({ "title": "One", "summary": "A" }))
        .await
        .leaf;
    publish(app, leaf).await;
    let saved = update(app, leaf, json!({ "summary": "B" })).await;
    assert_eq!(saved.revision, 3, "Leaf One has three revisions");
    leaf
}

/// A second `post` under Leaf One, created by `root`.
async fn second_leaf(app: &TestApp, one: LeafId, title: &str) -> LeafId {
    create(app, Some(one), json!({ "title": title })).await.leaf
}

/// `run_pending` of the app's migrations, inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the run's result, whose error is the public MigrationFailure"
)]
async fn run(app: &TestApp, dry_run: bool) -> Result<MigrationReport, MigrationFailure> {
    let migrations = app.resolve::<Migrations>();
    app.scope(async || migrations.run_pending(RunOptions { dry_run }).await)
        .await
}

/// `verify` of the app's migrations, inside the app.
async fn verify(app: &TestApp) -> Vec<DocProblem> {
    let migrations = app.resolve::<Migrations>();
    app.scope(async || migrations.verify().await)
        .await
        .expect("verify reads")
}

/// The IDs of the pending migrations.
async fn pending(app: &TestApp) -> Vec<String> {
    let migrations = app.resolve::<Migrations>();
    app.scope(async || migrations.pending().await)
        .await
        .expect("pending reads")
}

/// A migration that ran, with its counts.
fn applied(id: &str, documents_changed: u64, revisions_changed: u64) -> AppliedMigration {
    AppliedMigration {
        id: id.to_owned(),
        documents_changed,
        revisions_changed,
    }
}

/// The IDs of the applied migrations of a report.
fn applied_ids(report: &MigrationReport) -> Vec<&str> {
    report
        .applied
        .iter()
        .map(|migration| migration.id.as_str())
        .collect()
}

/// The rows of the table of the applied migrations, ascending by ID.
async fn table_rows(app: &TestApp) -> Vec<Value> {
    app.database()
        .query(
            &format!(
                "SELECT id, applied_at, documents_changed, revisions_changed FROM {TABLE} \
                 ORDER BY id"
            ),
            &[],
        )
        .await
        .into_iter()
        .map(Value::Object)
        .collect()
}

/// The fields of revision `number` of a leaf on `main-en`, as `root` reads them.
async fn revision_fields(app: &TestApp, leaf: LeafId, number: u32) -> Value {
    let revision = app
        .as_user("root")
        .read_json(
            "revision_get",
            json!({ "leaf": leaf.to_string(), "site": SITE, "revision": number }),
        )
        .await
        .unwrap_or_else(|error| panic!("root reads revision {number} of {leaf}: {error}"));
    revision["fields"].clone()
}

/// The items of `revision_list` of a leaf on `main-en`, newest first.
async fn revision_items(app: &TestApp, leaf: LeafId) -> Vec<Value> {
    let list = app
        .as_user("root")
        .read_json(
            "revision_list",
            json!({ "leaf": leaf.to_string(), "site": SITE }),
        )
        .await
        .unwrap_or_else(|error| panic!("root lists the revisions of {leaf}: {error}"));
    list["items"].as_array().expect("an items array").clone()
}

/// The stored working draft of a leaf on `main-en`.
async fn stored_draft(app: &TestApp, leaf: LeafId) -> Map<String, Value> {
    app.storage()
        .load(leaf, SITE, Variant::Draft)
        .await
        .expect("the draft reads")
        .expect("a working draft")
        .document
        .fields
}

/// A quote block with a fixed `_uid`.
fn quote(uid: &str, text: &str) -> Value {
    json!({ "_uid": uid, "_type": "quote", "quote": text, "author": "" })
}

const QUOTE_A: &str = "6f3c1a2e-8b4d-4f6a-9c1e-2d3b4a5c6d01";
const QUOTE_B: &str = "6f3c1a2e-8b4d-4f6a-9c1e-2d3b4a5c6d02";
const WRAP_OUTER: &str = "6f3c1a2e-8b4d-4f6a-9c1e-2d3b4a5c6d03";
const WRAP_INNER: &str = "6f3c1a2e-8b4d-4f6a-9c1e-2d3b4a5c6d04";

/// The leaf of AC-MIGR-11: `blocks` hold a quote ("a") and a wrap whose `inner` holds a wrap whose
/// `inner` holds a quote ("b").
async fn leaf_with_blocks(app: &TestApp) -> LeafId {
    let blocks = json!([
        quote(QUOTE_A, "a"),
        {
            "_uid": WRAP_OUTER,
            "_type": "wrap",
            "inner": [{ "_uid": WRAP_INNER, "_type": "wrap", "inner": [quote(QUOTE_B, "b")] }],
        },
    ]);
    create(app, None, json!({ "title": "Blocks", "blocks": blocks }))
        .await
        .leaf
}

/// The two quote blocks of the leaf of AC-MIGR-11 in a read form: the first block and the block
/// inside both wraps.
fn quotes(fields: &Value) -> (Value, Value) {
    let blocks = &fields["blocks"];
    (blocks[0].clone(), blocks[1]["inner"][0]["inner"][0].clone())
}

#[laravel::test]
async fn ac_migr_01_unknown_fields_are_kept_through_reads_and_writes() {
    let app = app_with(mig::configure).await;
    let one = leaf_one(&app).await;
    update(&app, one, json!({ "intro": "Kept" })).await;
    let store = app.store();
    drop(app);

    let without = TestApp::builder()
        .configure(mig::no_intro::configure)
        .reuse(&store)
        .build()
        .await;
    let read = leaf_get(&without, one, "draft").await;
    assert!(
        read["fields"]
            .as_object()
            .expect("fields")
            .get("intro")
            .is_none(),
        "{read:#}"
    );
    update(&without, one, json!({ "summary": "C" })).await;
    // The stored document keeps the key the description no longer knows.
    assert_eq!(stored_draft(&without, one).await["intro"], "Kept");
    drop(without);

    let again = TestApp::builder()
        .configure(mig::configure)
        .reuse(&store)
        .build()
        .await;
    let read = leaf_get(&again, one, "draft").await;
    assert_eq!(read["fields"]["intro"], "Kept", "{read:#}");
    assert_eq!(read["fields"]["summary"], "C", "{read:#}");
}

#[laravel::test]
async fn ac_migr_02_a_new_field_reads_as_its_default() {
    let app = app_with(mig::no_intro::configure).await;
    let leaf = create(&app, None, json!({ "title": "One" })).await.leaf;
    assert!(stored_draft(&app, leaf).await.get("intro").is_none());
    let store = app.store();
    drop(app);

    let with = TestApp::builder()
        .configure(mig::configure)
        .reuse(&store)
        .build()
        .await;
    let read = leaf_get(&with, leaf, "draft").await;
    assert_eq!(read["fields"]["intro"], "", "{read:#}");
    let typed = mig::Post::from_fields(&stored_draft(&with, leaf).await);
    assert_eq!(typed.intro, "");
    assert_eq!(typed.title, "One");
}

/// A migration whose ID is not of the form `YYYY_MM_DD_HHMMSS_name`.
#[derive(Default)]
struct RenameSummary;

impl ContentMigration for RenameSummary {
    const ID: &'static str = "rename-summary";
    fn up(&self, _: &mut MigrationPlan) {}
}

/// Another migration with the ID of `M1`.
#[derive(Default)]
struct M1Again;

impl ContentMigration for M1Again {
    const ID: &'static str = M1::ID;
    fn up(&self, _: &mut MigrationPlan) {}
}

#[laravel::test]
async fn ac_migr_03_invalid_and_duplicate_migration_ids_stop_the_boot() {
    let invalid = TestApp::builder()
        .configure(mig_with::<RenameSummary>)
        .try_build()
        .await
        .err()
        .expect("an invalid ID stops the boot");
    assert!(
        invalid.schema_errors.contains(&SchemaError::Migration {
            id: "rename-summary".to_owned(),
            reason: MigrationIdError::Invalid,
        }),
        "{invalid:?}"
    );

    let duplicate = TestApp::builder()
        .configure(|ox| {
            mig::configure(ox);
            ox.migration::<M1>();
            ox.migration::<M1Again>();
        })
        .try_build()
        .await
        .err()
        .expect("a shared ID stops the boot");
    assert!(
        duplicate.schema_errors.contains(&SchemaError::Migration {
            id: M1::ID.to_owned(),
            reason: MigrationIdError::Duplicate,
        }),
        "{duplicate:?}"
    );
}

#[laravel::test]
async fn ac_migr_04_pending_migrations_run_in_ascending_id_order() {
    let app = app_with(|ox| {
        mig::configure(ox);
        ox.migration::<M2>();
        ox.migration::<M1>();
    })
    .await;
    leaf_one(&app).await;

    let report = run(&app, false).await.expect("the run succeeds");

    assert_eq!(applied_ids(&report), [M1::ID, M2::ID]);
}

#[laravel::test]
async fn ac_migr_05_a_migration_rewrites_drafts_live_versions_and_revisions() {
    let app = app_with(mig_with::<M1>).await;
    let one = leaf_one(&app).await;

    let report = run(&app, false).await.expect("the run succeeds");

    assert_eq!(report.applied, [applied(M1::ID, 2, 3)]);
    assert_eq!(report.skipped_unknown, Vec::<String>::new());
    let draft = leaf_get(&app, one, "draft").await;
    assert_eq!(draft["fields"]["intro"], "B", "{draft:#}");
    assert_eq!(draft["fields"]["summary"], "", "{draft:#}");
    let live = leaf_get(&app, one, "live").await;
    assert_eq!(live["fields"]["intro"], "A", "{live:#}");
    assert_eq!(live["fields"]["summary"], "", "{live:#}");
    for (number, intro) in [(1, "A"), (2, "A"), (3, "B")] {
        let fields = revision_fields(&app, one, number).await;
        assert_eq!(fields["intro"], intro, "revision {number}: {fields:#}");
        assert_eq!(fields["summary"], "", "revision {number}: {fields:#}");
    }
}

#[laravel::test]
async fn ac_migr_06_a_migration_rewrites_the_scheduled_snapshot_that_goes_live() {
    let app = app_with(mig_with::<M1>).await;
    let leaf = create(&app, None, json!({ "title": "One", "summary": "S" }))
        .await
        .leaf;
    let base = version(&app, leaf).await;
    app.as_user("root")
        .dispatch(ScheduleLeaf {
            leaf,
            site: handle(SITE),
            base_version: base,
            publish_at: Some("2026-12-08T09:00:00Z".parse().expect("a time")),
            unpublish_at: None,
        })
        .await
        .expect("root schedules the leaf");

    run(&app, false).await.expect("the run succeeds");
    app.clock()
        .set("2026-12-08T09:00:00Z".parse().expect("a time"));
    app.run_scheduler().await;

    let live = leaf_get(&app, leaf, "live").await;
    assert_eq!(live["fields"]["intro"], "S", "{live:#}");
    assert_eq!(live["fields"]["summary"], "", "{live:#}");
}

#[laravel::test]
async fn ac_migr_07_a_changed_working_draft_gets_a_new_version() {
    let app = app_with(mig_with::<M1>).await;
    let one = leaf_one(&app).await;
    let second = second_leaf(&app, one, "Two").await;
    let v = version(&app, one).await;
    let w = version(&app, second).await;

    run(&app, false).await.expect("the run succeeds");

    assert_eq!(version(&app, one).await.get(), v.get() + 1);
    assert_eq!(version(&app, second).await, w);
    let stale = app
        .as_user("root")
        .dispatch(update_at(one, v, json!({ "summary": "Late" })))
        .await
        .expect_err("the old version is stale");
    assert_eq!(stale.kind, ErrorKind::StaleVersion, "{stale}");
}

/// What a revision list keeps of each revision: number, event, actor, source and time.
fn history(items: &[Value]) -> Vec<Value> {
    items
        .iter()
        .map(|item| {
            json!({
                "number": item["number"],
                "event": item["event"],
                "actor": item["actor"],
                "source": item["source"],
                "at": item["at"],
            })
        })
        .collect()
}

#[laravel::test]
async fn ac_migr_08_a_migration_adds_no_revision_audit_entry_or_write_log_entry() {
    let app = app_with(mig_with::<M1>).await;
    let one = leaf_one(&app).await;
    let revisions_before = history(&revision_items(&app, one).await);
    let audit_before = app
        .as_user("root")
        .read_json("audit_list", json!({}))
        .await
        .expect("root reads the audit log");
    let log_before = app.write_log();
    app.clock().advance(std::time::Duration::from_secs(3600));

    run(&app, false).await.expect("the run succeeds");

    let revisions_after = history(&revision_items(&app, one).await);
    assert_eq!(revisions_after, revisions_before);
    let numbers: Vec<&Value> = revisions_after.iter().map(|item| &item["number"]).collect();
    assert_eq!(numbers, [&json!(3), &json!(2), &json!(1)]);
    let events: Vec<&Value> = revisions_after.iter().map(|item| &item["event"]).collect();
    assert_eq!(
        events,
        [&json!("updated"), &json!("published"), &json!("created")]
    );
    let audit_after = app
        .as_user("root")
        .read_json("audit_list", json!({}))
        .await
        .expect("root reads the audit log");
    assert_eq!(audit_after, audit_before);
    assert_eq!(app.write_log(), log_before);
}

#[laravel::test]
async fn ac_migr_09_a_migration_is_recorded_once() {
    let app = app_with(mig_with::<M1>).await;
    leaf_one(&app).await;
    app.clock()
        .set("2026-12-01T12:00:00Z".parse().expect("a time"));

    let first = run(&app, false).await.expect("the first run succeeds");
    let second = run(&app, false).await.expect("the second run succeeds");

    assert_eq!(first.applied, [applied(M1::ID, 2, 3)]);
    assert_eq!(second.applied, []);
    assert_eq!(
        table_rows(&app).await,
        [json!({
            "id": M1::ID,
            "applied_at": "2026-12-01T12:00:00.000Z",
            "documents_changed": 2,
            "revisions_changed": 3,
        })]
    );
}

/// Every stored copy of a leaf on `main-en` that `root` can read: the working draft, the live
/// version when there is one, and every revision.
async fn every_copy(app: &TestApp, leaf: LeafId) -> Vec<Value> {
    let mut copies = vec![leaf_get(app, leaf, "draft").await["fields"].clone()];
    let live = leaf_get(app, leaf, "live").await;
    if !live["fields"].is_null() {
        copies.push(live["fields"].clone());
    }
    for item in revision_items(app, leaf).await {
        let number = u32::try_from(item["number"].as_u64().expect("a number")).expect("small");
        copies.push(revision_fields(app, leaf, number).await);
    }
    copies
}

#[laravel::test]
async fn ac_migr_10_a_failed_migration_changes_nothing_and_runs_again() {
    let app = app_with(|ox| {
        mig::configure(ox);
        ox.migration::<M1>();
        ox.migration::<M3>();
    })
    .await;
    let one = leaf_one(&app).await;
    let fail = second_leaf(&app, one, "FAIL").await;

    let failure = run(&app, false)
        .await
        .expect_err("M3 fails on the leaf titled FAIL");

    assert_eq!(failure.id, M3::ID);
    assert_eq!(failure.leaf, Some(fail));
    assert_eq!(failure.site.as_deref(), Some(SITE));
    assert_eq!(failure.variant, Some(DocVariant::WorkingDraft));
    assert_eq!(failure.message, "the title is FAIL");
    assert_eq!(failure.applied_before, [applied(M1::ID, 2, 3)]);
    let rows = table_rows(&app).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["id"], M1::ID);
    for leaf in [one, fail] {
        for copy in every_copy(&app, leaf).await {
            assert_ne!(copy["intro"], "seen", "{leaf}: {copy:#}");
        }
    }

    update(&app, fail, json!({ "title": "Fine" })).await;
    let report = run(&app, false).await.expect("the rerun succeeds");

    assert_eq!(applied_ids(&report), [M3::ID]);
    for leaf in [one, fail] {
        let draft = leaf_get(&app, leaf, "draft").await;
        assert_eq!(draft["fields"]["intro"], "seen", "{draft:#}");
    }
    assert_eq!(table_rows(&app).await.len(), 2);
}

#[laravel::test]
async fn ac_migr_11_a_block_closure_reaches_nested_blocks() {
    let app = app_with(mig_with::<M2>).await;
    let leaf = leaf_with_blocks(&app).await;

    run(&app, false).await.expect("the run succeeds");

    let (a, b) = quotes(&leaf_get(&app, leaf, "draft").await["fields"]);
    assert_eq!(a["quote"], "A", "{a:#}");
    assert_eq!(a["_uid"], QUOTE_A, "{a:#}");
    assert_eq!(b["quote"], "B", "{b:#}");
    assert_eq!(b["_uid"], QUOTE_B, "{b:#}");
}

#[laravel::test]
async fn ac_migr_12_a_block_rename_keeps_uids_and_values() {
    let app = app_with(mig_with::<M4>).await;
    let leaf = leaf_with_blocks(&app).await;
    let (a_before, b_before) = quotes(&leaf_get(&app, leaf, "draft").await["fields"]);
    assert_eq!(a_before["_type"], "quote");

    run(&app, false).await.expect("the run succeeds");

    let (a, b) = quotes(&leaf_get(&app, leaf, "draft").await["fields"]);
    for (after, before, uid) in [(a, a_before, QUOTE_A), (b, b_before, QUOTE_B)] {
        assert_eq!(after["_type"], "cite", "{after:#}");
        assert_eq!(after["_uid"], uid, "{after:#}");
        assert_eq!(after["quote"], before["quote"], "{after:#}");
        assert_eq!(after["author"], before["author"], "{after:#}");
    }
}

#[laravel::test]
async fn ac_migr_13_a_content_type_rename_keeps_the_fields() {
    let app = app_with(mig_with::<M5>).await;
    let one = leaf_one(&app).await;
    let before = leaf_get(&app, one, "draft").await;
    assert_eq!(before["content_type"], "post");

    let report = run(&app, false).await.expect("the run succeeds");

    assert_eq!(report.applied, [applied(M5::ID, 0, 0)]);
    let after = leaf_get(&app, one, "draft").await;
    assert_eq!(after["content_type"], "story", "{after:#}");
    assert_eq!(after["fields"], before["fields"]);
    let story = mig::Story::from_fields(&stored_draft(&app, one).await);
    assert_eq!(story.title, "One");
    // The derived rows of both handles were rebuilt after the rename.
    let status = app
        .storage()
        .index_status()
        .await
        .expect("the status reads");
    assert_eq!(status.stale_content_types, Vec::<String>::new());
}

/// The titles of the leaves that `root` finds on `main-en` with `q`, by leaf.
async fn search(app: &TestApp, q: &str) -> Vec<(String, String)> {
    let page = app
        .as_user("root")
        .read_json("leaf_search", json!({ "site": SITE, "q": q }))
        .await
        .expect("root searches");
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            (
                item["leaf"].as_str().expect("a leaf").to_owned(),
                item["title"].as_str().expect("a title").to_owned(),
            )
        })
        .collect()
}

#[laravel::test]
async fn ac_migr_15_rewritten_documents_are_found_by_their_new_title() {
    let app = app_with(mig_with::<M6>).await;
    let one = leaf_one(&app).await;
    assert_eq!(search(&app, "Migrated").await, []);

    run(&app, false).await.expect("the run succeeds");

    assert!(
        search(&app, "Migrated")
            .await
            .contains(&(one.to_string(), "Migrated One".to_owned())),
        "{:?}",
        search(&app, "Migrated").await
    );
}

#[laravel::test]
async fn ac_migr_16_a_dry_run_reports_and_changes_nothing() {
    let app = app_with(mig_with::<M1>).await;
    let one = leaf_one(&app).await;
    let v = version(&app, one).await;

    let report = run(&app, true).await.expect("the dry run succeeds");

    assert_eq!(report.applied, [applied(M1::ID, 2, 3)]);
    let draft = leaf_get(&app, one, "draft").await;
    assert_eq!(draft["fields"]["summary"], "B", "{draft:#}");
    assert_eq!(draft["fields"]["intro"], "", "{draft:#}");
    assert_eq!(version(&app, one).await, v);
    assert_eq!(app.database().count(TABLE).await, 0);
    assert_eq!(pending(&app).await, [M1::ID]);
}

#[laravel::test]
async fn ac_migr_17_verify_lists_the_save_tier_problems() {
    let app = app_with(mig_with::<M7>).await;
    let one = leaf_one(&app).await;

    run(&app, false).await.expect("the run succeeds");
    let problems = verify(&app).await;

    let variants: Vec<DocVariant> = problems.iter().map(|found| found.variant).collect();
    assert_eq!(
        variants,
        [DocVariant::WorkingDraft, DocVariant::LiveVersion],
        "{problems:?}"
    );
    for found in &problems {
        assert_eq!(found.leaf, one);
        assert_eq!(found.site, SITE);
        assert_eq!(found.problem.key, "validation.maxLength");
        assert_eq!(found.problem.path.to_string(), "title");
        assert_eq!(found.problem.tier, Tier::Save);
        assert_eq!(
            serde_json::to_value(&found.problem.args).expect("JSON"),
            json!({ "max": 60 })
        );
    }
}

#[laravel::test]
async fn ac_migr_18_recorded_ids_without_a_migration_are_skipped() {
    let app = app_with(mig_with::<M1>).await;
    leaf_one(&app).await;
    app.database()
        .query(
            &format!(
                "INSERT INTO {TABLE} (id, applied_at, documents_changed, revisions_changed) \
                 VALUES ($1, $2, 0, 0)"
            ),
            &[
                json!("2025_01_01_000000_gone"),
                json!("2025-01-01T00:00:00.000Z"),
            ],
        )
        .await;

    let report = run(&app, false).await.expect("the run succeeds");

    assert_eq!(applied_ids(&report), [M1::ID]);
    assert_eq!(report.skipped_unknown, ["2025_01_01_000000_gone"]);
}

#[laravel::test]
async fn ac_migr_19_the_command_reports_a_failed_migration() {
    let app = app_with(|ox| {
        mig::configure(ox);
        ox.migration::<M1>();
        ox.migration::<M3>();
    })
    .await;
    let one = leaf_one(&app).await;
    let fail = second_leaf(&app, one, "FAIL").await;

    let output = app.command(&["oxleaf:content:migrate"]).await;

    assert_eq!(output.exit_code, 10, "{output:?}");
    assert!(
        output
            .stdout
            .lines()
            .any(|line| line.starts_with(&format!("Migrated {}", M1::ID))),
        "{output:?}"
    );
    assert!(
        output
            .stderr
            .contains(&format!("Migration {} failed at leaf ", M3::ID)),
        "{output:?}"
    );
    assert!(output.stderr.contains(&fail.to_string()), "{output:?}");
}

#[laravel::test]
async fn ac_migr_20_the_command_verifies_after_migrating() {
    let app = app_with(mig_with::<M7>).await;
    leaf_one(&app).await;

    let output = app.command(&["oxleaf:content:migrate", "--verify"]).await;

    assert_eq!(output.exit_code, 11, "{output:?}");
    assert!(
        output
            .stdout
            .lines()
            .any(|line| line.ends_with("title: validation.maxLength")),
        "{output:?}"
    );
}

#[laravel::test]
async fn ac_migr_21_the_starter_has_nothing_to_migrate() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let lines = app
        .bin("starter")
        .args(&["oxleaf:content:migrate"])
        .run()
        .await;
    let json = app
        .bin("starter")
        .args(&["oxleaf:content:migrate", "--json"])
        .run()
        .await;

    assert_eq!(lines.exit_code, 0, "{lines:?}");
    assert_eq!(lines.stdout, "Nothing to migrate.\n", "{lines:?}");
    assert_eq!(json.exit_code, 0, "{json:?}");
    assert_eq!(
        json.stdout, "{\"applied\":[],\"pending\":[],\"problems\":[]}\n",
        "{json:?}"
    );
}

#[laravel::test]
async fn the_command_prints_each_migration_and_a_summary_and_then_nothing_to_migrate() {
    let app = app_with(|ox| {
        mig::configure(ox);
        ox.migration::<M1>();
        ox.migration::<M2>();
    })
    .await;
    leaf_one(&app).await;

    let first = app.command(&["oxleaf:content:migrate"]).await;
    let second = app.command(&["oxleaf:content:migrate"]).await;

    assert_eq!(first.exit_code, 0, "{first:?}");
    assert_eq!(
        first.stdout,
        format!(
            "Migrated {}: 2 documents, 3 revisions\nMigrated {}: 0 documents, 0 revisions\n\
             Done. 2 migrations applied.\n",
            M1::ID,
            M2::ID
        )
    );
    assert_eq!(first.stderr, "", "{first:?}");
    assert_eq!(second.exit_code, 0, "{second:?}");
    assert_eq!(second.stdout, "Nothing to migrate.\n");
}

#[laravel::test]
async fn the_commands_json_lists_the_applied_the_pending_and_the_problems() {
    let app = app_with(mig_with::<M7>).await;
    let one = leaf_one(&app).await;

    let dry = app
        .command(&["oxleaf:content:migrate", "--dry-run", "--json"])
        .await;
    let verified = app
        .command(&["oxleaf:content:migrate", "--verify", "--json"])
        .await;

    assert_eq!(dry.exit_code, 0, "{dry:?}");
    let dry: Value = serde_json::from_str(dry.stdout.trim_end()).expect("one JSON object");
    assert_eq!(
        dry,
        json!({
            "applied": [{ "id": M7::ID, "documents_changed": 2, "revisions_changed": 3 }],
            "pending": [M7::ID],
            "problems": [],
        })
    );
    assert_eq!(verified.exit_code, 11, "{verified:?}");
    let verified: Value =
        serde_json::from_str(verified.stdout.trim_end()).expect("one JSON object");
    assert_eq!(verified["pending"], json!([]));
    assert_eq!(verified["problems"].as_array().expect("problems").len(), 2);
    assert_eq!(verified["problems"][0]["leaf"], one.to_string());
    assert_eq!(verified["problems"][0]["variant"], "working_draft");
    assert_eq!(verified["problems"][1]["variant"], "live_version");
    assert_eq!(
        verified["problems"][0]["problem"],
        json!({ "path": "title", "key": "validation.maxLength", "args": { "max": 60 }, "tier": "save" })
    );
}

#[laravel::test]
async fn a_closure_sees_every_variant_with_the_revision_number() {
    let app = app_with(mig_with::<Recorder>).await;
    let one = leaf_one(&app).await;

    run(&app, false).await.expect("the run succeeds");

    let draft = leaf_get(&app, one, "draft").await;
    assert_eq!(draft["fields"]["intro"], "working_draft", "{draft:#}");
    let live = leaf_get(&app, one, "live").await;
    assert_eq!(live["fields"]["intro"], "live_version", "{live:#}");
    for number in 1..=3 {
        let fields = revision_fields(&app, one, number).await;
        assert_eq!(fields["intro"], format!("revision {number}"), "{fields:#}");
    }
}

/// Writes into `intro` which stored copy it saw.
#[derive(Default)]
struct Recorder;

impl ContentMigration for Recorder {
    const ID: &'static str = "2026_02_01_000000_record_variant";
    fn up(&self, plan: &mut MigrationPlan) {
        plan.content_type("post", |fields, info| {
            let seen = match info.variant {
                DocVariant::WorkingDraft => "working_draft".to_owned(),
                DocVariant::LiveVersion => "live_version".to_owned(),
                DocVariant::ScheduledSnapshot => "scheduled_snapshot".to_owned(),
                DocVariant::Revision(number) => format!("revision {number}"),
            };
            assert_eq!(info.site, SITE);
            assert_eq!(info.content_type, "post");
            fields.insert("intro".to_owned(), Value::String(seen));
            Ok(())
        });
    }
}

#[laravel::test]
async fn ac_migr_14_a_migration_rewrites_a_leaf_in_the_trash_too() {
    let app = app_with(mig_with::<M1>).await;
    let one = leaf_one(&app).await;
    app.as_user("root")
        .dispatch_json("leaf_delete", json!({ "leaf": one.to_string() }))
        .await
        .expect("root deletes Leaf One");

    run(&app, false).await.expect("the run succeeds");
    app.as_user("root")
        .dispatch_json("leaf_restore", json!({ "leaf": one.to_string() }))
        .await
        .expect("root restores Leaf One");

    let read = leaf_get(&app, one, "draft").await;
    assert_eq!(read["fields"]["intro"], "B", "{read:#}");
    assert_eq!(read["fields"]["summary"], "", "{read:#}");
}
