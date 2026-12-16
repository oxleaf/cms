//! BIN: the trash. `DeleteLeaf` moves a leaf with its subtree to the trash group-wide, `RestoreLeaf`
//! brings it back, `EmptyTrash` and the job `trash.purge` remove items for good, and `trash_list`
//! and `leaf_delete_check` read what is there and what a delete would meet.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on; they carry no AC ID. Every test runs on both databases.

use oxleaf::action::{ErrorData, Principal};
use oxleaf::id::{TokenId, UserId};
use oxleaf::testing::{Fixture, TestApp};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::publish::{FIXTURE_NOW, audit_count, events_named, id, newest_entry};

/// `DeleteLeaf` of a leaf of the UX fixture (or a leaf id) as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn delete_as(app: &TestApp, user: &str, leaf: &str) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json("leaf_delete", json!({ "leaf": leaf_ref(leaf) }))
        .await
}

/// `RestoreLeaf` of a leaf of the UX fixture (or a leaf id) as a user.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn restore_as(app: &TestApp, user: &str, leaf: &str) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json("leaf_restore", json!({ "leaf": leaf_ref(leaf) }))
        .await
}

/// `trash_list` as a user with an input.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
pub(crate) async fn trash_list_as(app: &TestApp, user: &str, input: Value) -> Result<Value, Error> {
    app.as_user(user).read_json("trash_list", input).await
}

/// The ids of the items of `ada`'s `trash_list`, in order.
pub(crate) async fn trash_ids(app: &TestApp, user: &str) -> Vec<String> {
    let list = trash_list_as(app, user, json!({}))
        .await
        .unwrap_or_else(|error| panic!("{user} reads the trash: {error}"));
    items(&list)
        .iter()
        .map(|item| item["id"].as_str().expect("an id").to_owned())
        .collect()
}

/// The items of a page.
fn items(page: &Value) -> Vec<Value> {
    page["items"].as_array().expect("items").clone()
}

/// A symbolic name of the UX fixture as its id; a leaf id as it is.
fn leaf_ref(leaf: &str) -> String {
    if leaf.starts_with("leaf.") {
        id(leaf)
    } else {
        leaf.to_owned()
    }
}

/// `user` creates a `page` titled `title` under `parent` on `demo-en`; returns its id.
pub(crate) async fn create_page(app: &TestApp, user: &str, parent: &str, title: &str) -> String {
    app.as_user(user)
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-en",
                "content_type": "page",
                "parent": id(parent),
                "fields": { "title": title },
            }),
        )
        .await
        .unwrap_or_else(|error| panic!("{user} creates {title}: {error}"))["leaf"]
        .as_str()
        .expect("a leaf id")
        .to_owned()
}

/// `leaf_get` of a leaf (a symbolic name or an id) on a site as `ada`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn leaf_get(app: &TestApp, leaf: &str, site: &str) -> Result<Value, Error> {
    app.as_user("ada")
        .read_json("leaf_get", json!({ "leaf": leaf_ref(leaf), "site": site }))
        .await
}

/// The ids of the children of a leaf on a site, as `ada` reads them.
async fn children(app: &TestApp, parent: &str, site: &str) -> Vec<String> {
    let list = app
        .as_user("ada")
        .read_json("tree_list", json!({ "site": site, "parent": id(parent) }))
        .await
        .unwrap_or_else(|error| panic!("ada lists the children of {parent}: {error}"));
    items(&list)
        .iter()
        .map(|item| item["leaf"].as_str().expect("a leaf").to_owned())
        .collect()
}

/// The reason of a `Conflict` error.
#[track_caller]
fn conflict(error: &Error) -> (String, Value) {
    assert_eq!(error.kind, ErrorKind::Conflict, "{error}");
    match &error.data {
        ErrorData::Conflict { reason, details } => (reason.clone(), details.clone()),
        other => panic!("not a conflict: {other:?}"),
    }
}

/// The usages of an `InUse` error as (leaf, site) pairs, and its total.
#[track_caller]
fn in_use(error: &Error) -> (Vec<(String, String)>, u32) {
    assert_eq!(error.kind, ErrorKind::InUse, "{error}");
    match &error.data {
        ErrorData::InUse { usages, total } => (
            usages
                .iter()
                .map(|usage| {
                    (
                        usage["leaf"].as_str().expect("a leaf").to_owned(),
                        usage["site"].as_str().expect("a site").to_owned(),
                    )
                })
                .collect(),
            *total,
        ),
        other => panic!("not in use: {other:?}"),
    }
}

/// The "Cleanup bot" of AC-BIN-10: `ada`'s token with every scope on every site, as a principal.
pub(crate) async fn cleanup_bot(app: &TestApp) -> Principal {
    let all = json!(["view", "edit", "publish", "delete"]);
    let created = app
        .as_user("ada")
        .dispatch_json(
            "token_create",
            json!({
                "name": "Cleanup bot",
                "scopes": { "demo-en": all, "demo-nl": all, "brand-b-en": all },
            }),
        )
        .await
        .expect("ada creates the cleanup bot");
    let token: TokenId = created["token"]
        .as_str()
        .expect("a token id")
        .parse()
        .expect("a token id");
    let ada: UserId = id("user.ada").parse().expect("a user id");
    Principal::mcp(token, ada)
}

/// `ada` replaces the assignments of `user` with one `publisher` assignment of `scope`, limited to
/// `panels`.
async fn reassign(app: &TestApp, user: &str, scope: Value, panels: Value) {
    let version = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": id(user) }))
        .await
        .expect("ada reads the user")["version"]
        .clone();
    app.as_user("ada")
        .dispatch_json(
            "user_update",
            json!({
                "user": id(user),
                "base_version": version,
                "assignments": [{ "role": "publisher", "scope": scope, "panels": panels }],
            }),
        )
        .await
        .unwrap_or_else(|error| panic!("ada reassigns {user}: {error}"));
}

/// The version and the revision count of a leaf on a site.
async fn version_and_revisions(app: &TestApp, leaf: &str, site: &str) -> (Value, usize) {
    let got = leaf_get(app, leaf, site).await.expect("the leaf");
    (
        got["version"].clone(),
        crate::revision::revision_count(app, leaf, site).await,
    )
}

#[laravel::test]
async fn ac_bin_01_deleting_spring_moves_it_to_the_trash_and_cancels_its_schedule() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let trashed = delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("paula deletes the spring campaign");

    assert_eq!(trashed["leaf"], id("leaf.spring"));
    assert_eq!(trashed["child_count"], 0);
    assert_eq!(trashed["purge_at"], "2026-12-31T12:00:00Z");
    assert_eq!(trashed["cancelled_schedules"], 1);
    for site in ["demo-en", "demo-nl"] {
        let error = leaf_get(&app, "leaf.spring", site)
            .await
            .expect_err("in the trash");
        assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    }
    let list = trash_list_as(&app, "paula", json!({}))
        .await
        .expect("paula reads the trash");
    let first = &items(&list)[0];
    assert_eq!(first["id"], id("leaf.spring"));
    assert_eq!(first["kind"], "leaf");
    assert_eq!(first["label"], "Spring campaign");
    assert_eq!(first["site_group"], "demo");
    assert_eq!(first["trashed_by"]["name"], "Paula Publisher");
    assert_eq!(first["trashed_at"], FIXTURE_NOW);
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "trashed", "{entry:#}");
    assert_eq!(entry["site"], Value::Null, "{entry:#}");
    assert_eq!(entry["site_group"], "demo", "{entry:#}");
    let events = events_named(&app, "LeafTrashed");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["leaf"], id("leaf.spring"));
    assert_eq!(events[0]["site_group"], "demo");
    assert_eq!(events[0]["child_count"], 0);
}

#[laravel::test]
async fn ac_bin_02_a_trashed_leaf_is_gone_from_trees_search_and_revisions() {
    let app = TestApp::fixture(Fixture::Ux).await;
    delete_as(&app, "paula", "leaf.services")
        .await
        .expect("paula deletes the services");

    for site in ["demo-en", "demo-nl"] {
        assert!(
            !children(&app, "leaf.home", site)
                .await
                .contains(&id("leaf.services")),
            "{site}"
        );
    }
    let found = app
        .as_user("ada")
        .read_json("leaf_search", json!({ "q": "Services", "site": "demo-en" }))
        .await
        .expect("ada searches");
    assert!(
        items(&found)
            .iter()
            .all(|item| item["leaf"] != id("leaf.services")),
        "{found:#}"
    );
    let revisions = app
        .as_user("ada")
        .read_json(
            "revision_list",
            json!({ "leaf": id("leaf.services"), "site": "demo-en" }),
        )
        .await
        .expect_err("in the trash");
    assert_eq!(revisions.kind, ErrorKind::NotFound, "{revisions}");
}

#[laravel::test]
async fn ac_bin_03_a_subtree_goes_to_the_trash_as_one_item() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let child = create_page(&app, "paula", "leaf.longPage", "Child").await;

    let trashed = delete_as(&app, "paula", "leaf.longPage")
        .await
        .expect("paula deletes the long page");

    assert_eq!(trashed["child_count"], 1);
    let list = trash_list_as(&app, "paula", json!({}))
        .await
        .expect("the trash");
    let ids: Vec<Value> = items(&list).iter().map(|item| item["id"].clone()).collect();
    assert_eq!(list["total"], 3, "{list:#}");
    assert!(ids.contains(&Value::from(id("leaf.longPage"))), "{list:#}");
    assert!(!ids.contains(&Value::from(child.clone())), "{list:#}");
    let item = items(&list)
        .into_iter()
        .find(|item| item["id"] == id("leaf.longPage"))
        .expect("the long page's item");
    assert_eq!(item["child_count"], 1);
    let error = leaf_get(&app, &child, "demo-en")
        .await
        .expect_err("the child is in the trash");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
}

#[laravel::test]
async fn ac_bin_04_a_referenced_leaf_cannot_be_deleted() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = delete_as(&app, "paula", "leaf.contact")
        .await
        .expect_err("contact is used");

    let (mut usages, total) = in_use(&error);
    usages.sort();
    let mut expected = vec![
        (id("leaf.mainMenu"), "demo-en".to_owned()),
        (id("leaf.mainMenu"), "demo-nl".to_owned()),
        (id("leaf.about"), "demo-en".to_owned()),
        (id("leaf.about"), "demo-nl".to_owned()),
    ];
    expected.sort();
    assert_eq!(usages, expected);
    assert_eq!(total, 4);
    assert!(leaf_get(&app, "leaf.contact", "demo-en").await.is_ok());
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn ac_bin_05_references_from_inside_the_subtree_do_not_count() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = delete_as(&app, "paula", "leaf.news")
        .await
        .expect_err("news is in the main menu");

    let (mut usages, total) = in_use(&error);
    usages.sort();
    assert_eq!(
        usages,
        [
            (id("leaf.mainMenu"), "demo-en".to_owned()),
            (id("leaf.mainMenu"), "demo-nl".to_owned()),
        ]
    );
    assert_eq!(total, 2);
}

#[laravel::test]
async fn ac_bin_06_a_reference_from_a_trashed_leaf_does_not_block() {
    let app = TestApp::fixture(Fixture::Ux).await;

    delete_as(&app, "paula", "leaf.catCommunity")
        .await
        .expect("only the trashed old promo references it");

    assert!(
        trash_ids(&app, "ada")
            .await
            .contains(&id("leaf.catCommunity"))
    );
}

#[laravel::test]
async fn ac_bin_07_a_referenced_descendant_blocks_the_delete() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = delete_as(&app, "paula", "leaf.categories")
        .await
        .expect_err("a category is used");

    assert_eq!(error.kind, ErrorKind::InUse, "{error}");
    let ErrorData::InUse { usages, .. } = &error.data else {
        panic!("not in use: {error:?}");
    };
    let hello = usages
        .iter()
        .find(|usage| usage["leaf"] == id("leaf.helloOxleaf") && usage["site"] == "demo-en")
        .unwrap_or_else(|| panic!("no usage of hello oxleaf: {usages:#?}"));
    let paths: Vec<&str> = hello["paths"]
        .as_array()
        .expect("paths")
        .iter()
        .map(|path| path["field_path"].as_str().expect("a field path"))
        .collect();
    assert!(paths.contains(&"category"), "{hello:#}");
}

#[laravel::test]
async fn ac_bin_08_an_editor_may_not_delete() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = delete_as(&app, "eddie", "leaf.spring")
        .await
        .expect_err("eddie has no delete");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert!(leaf_get(&app, "leaf.spring", "demo-en").await.is_ok());
}

#[laravel::test]
async fn ac_bin_09_delete_needs_the_permission_on_every_site_with_a_document() {
    let app = TestApp::fixture(Fixture::Ux).await;
    reassign(
        &app,
        "user.paula",
        json!({ "site": "demo-en" }),
        json!("all"),
    )
    .await;

    let spring = delete_as(&app, "paula", "leaf.spring").await;
    let notes = delete_as(&app, "paula", "leaf.releaseNotes").await;

    let error = spring.expect_err("spring has a document on demo-nl");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    notes.expect("the release notes live on demo-en only");
}

#[laravel::test]
async fn ac_bin_10_a_token_with_delete_trashes_and_restores() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let bot = cleanup_bot(&app).await;
    let input = json!({ "leaf": id("leaf.generated05") });

    app.as_principal(bot.clone())
        .dispatch_json("leaf_delete", input.clone())
        .await
        .expect("the bot deletes");
    let list = trash_list_as(&app, "ada", json!({}))
        .await
        .expect("the trash");
    let item = items(&list)
        .into_iter()
        .find(|item| item["id"] == id("leaf.generated05"))
        .expect("the item");
    assert_eq!(item["trashed_by"]["kind"], "token", "{item:#}");
    assert_eq!(item["trashed_by"]["name"], "Ada Admin", "{item:#}");
    assert_eq!(item["trashed_by"]["token_name"], "Cleanup bot", "{item:#}");
    app.as_principal(bot)
        .dispatch_json("leaf_restore", input)
        .await
        .expect("the bot restores");

    let got = leaf_get(&app, "leaf.generated05", "demo-en")
        .await
        .expect("back");
    assert_eq!(got["status"], "published");
}

#[laravel::test]
async fn ac_bin_11_the_content_agent_may_neither_delete_nor_restore() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let deleted = app
        .as_token("token.contentAgent")
        .dispatch_json("leaf_delete", json!({ "leaf": id("leaf.generated05") }))
        .await
        .expect_err("no delete scope");
    let restored = app
        .as_token("token.contentAgent")
        .dispatch_json("leaf_restore", json!({ "leaf": id("leaf.oldPromo") }))
        .await
        .expect_err("no delete scope");

    assert_eq!(deleted.kind, ErrorKind::PermissionDenied, "{deleted}");
    assert_eq!(restored.kind, ErrorKind::PermissionDenied, "{restored}");
}

#[laravel::test]
async fn ac_bin_12_a_trashed_leaf_cannot_be_deleted_again() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = delete_as(&app, "ada", "leaf.oldPromo")
        .await
        .expect_err("already in the trash");

    assert_eq!(error.kind, ErrorKind::Trashed, "{error}");
    assert_eq!(trash_ids(&app, "ada").await.len(), 2);
}

#[laravel::test]
async fn ac_bin_13_a_restore_brings_the_leaf_back_as_it_was() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let en = version_and_revisions(&app, "leaf.services", "demo-en").await;
    let nl = version_and_revisions(&app, "leaf.services", "demo-nl").await;
    delete_as(&app, "paula", "leaf.services")
        .await
        .expect("deleted");

    let restored = restore_as(&app, "paula", "leaf.services")
        .await
        .expect("restored");

    assert_eq!(
        restored["sites"],
        json!([
            { "site": "demo-en", "status": "changed" },
            { "site": "demo-nl", "status": "published" },
        ])
    );
    assert_eq!(
        version_and_revisions(&app, "leaf.services", "demo-en").await,
        en
    );
    assert_eq!(
        version_and_revisions(&app, "leaf.services", "demo-nl").await,
        nl
    );
    let home = children(&app, "leaf.home", "demo-en").await;
    assert_eq!(
        home[..3],
        [id("leaf.about"), id("leaf.services"), id("leaf.contact")]
    );
    assert!(!trash_ids(&app, "ada").await.contains(&id("leaf.services")));
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "restored_from_trash", "{entry:#}");
    assert_eq!(entry["site"], Value::Null, "{entry:#}");
    let events = events_named(&app, "LeafRestored");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["leaf"], id("leaf.services"));
}

#[laravel::test]
async fn ac_bin_14_a_restored_subtree_keeps_its_states_and_place() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let child = create_page(&app, "paula", "leaf.longPage", "Child").await;
    delete_as(&app, "paula", "leaf.longPage")
        .await
        .expect("deleted");

    restore_as(&app, "paula", "leaf.longPage")
        .await
        .expect("restored");

    assert_eq!(
        leaf_get(&app, &child, "demo-en").await.expect("the child")["status"],
        "draft"
    );
    assert_eq!(
        leaf_get(&app, "leaf.longPage", "demo-en")
            .await
            .expect("long page")["status"],
        "published"
    );
    assert_eq!(
        leaf_get(&app, "leaf.longPage", "demo-nl")
            .await
            .expect("long page")["status"],
        "disabled"
    );
    let home = children(&app, "leaf.home", "demo-en").await;
    let at = home
        .iter()
        .position(|leaf| *leaf == id("leaf.longPage"))
        .expect("long page");
    assert_eq!(home[at - 1], id("leaf.spring"));
    assert_eq!(home[at + 1], id("leaf.news"));
}

#[laravel::test]
async fn ac_bin_15_a_cancelled_schedule_does_not_come_back() {
    let app = TestApp::fixture(Fixture::Ux).await;
    delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("deleted");

    restore_as(&app, "paula", "leaf.spring")
        .await
        .expect("restored");
    let after_restore = leaf_get(&app, "leaf.spring", "demo-en")
        .await
        .expect("spring");
    let rows = app
        .database()
        .query(
            "SELECT leaf_id FROM oxleaf_schedules WHERE leaf_id = $1",
            &[Value::from(id("leaf.spring"))],
        )
        .await;
    app.clock()
        .set("2026-12-08T09:00:01Z".parse().expect("a time"));
    let jobs = app.run_scheduler().await;

    assert_eq!(after_restore["status"], "draft");
    assert_eq!(after_restore["schedule"], Value::Null);
    assert!(rows.is_empty(), "{rows:?}");
    let spring: oxleaf::id::LeafId = id("leaf.spring").parse().expect("a leaf");
    assert!(jobs.iter().all(|job| job.leaf != Some(spring)), "{jobs:?}");
    assert_eq!(
        leaf_get(&app, "leaf.spring", "demo-en")
            .await
            .expect("spring")["status"],
        "draft"
    );
}

#[laravel::test]
async fn ac_bin_16_an_editor_and_a_brand_publisher_may_not_restore() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for user in ["eddie", "bob"] {
        let error = restore_as(&app, user, "leaf.oldPromo")
            .await
            .expect_err("no delete on demo");
        assert_eq!(error.kind, ErrorKind::PermissionDenied, "{user}: {error}");
    }
    assert!(trash_ids(&app, "ada").await.contains(&id("leaf.oldPromo")));
}

/// The setup of AC-BIN-17: a child of the long page, deleted on its own, then the long page.
async fn two_items(app: &TestApp) -> String {
    let child = create_page(app, "paula", "leaf.longPage", "Child").await;
    delete_as(app, "paula", &child).await.expect("the child");
    delete_as(app, "paula", "leaf.longPage")
        .await
        .expect("the long page");
    child
}

/// The item of `id` in `paula`'s trash list.
async fn item_of(app: &TestApp, item: &str) -> Value {
    let list = trash_list_as(app, "paula", json!({}))
        .await
        .expect("the trash");
    items(&list)
        .into_iter()
        .find(|listed| listed["id"] == item)
        .unwrap_or_else(|| panic!("no item {item}: {list:#}"))
}

#[laravel::test]
async fn ac_bin_17_a_child_waits_for_its_parent_to_be_restored() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let child = two_items(&app).await;

    let first = restore_as(&app, "paula", &child)
        .await
        .expect_err("the parent is in the trash");
    let blocked = item_of(&app, &child).await;
    restore_as(&app, "paula", "leaf.longPage")
        .await
        .expect("the long page comes back");
    let still = leaf_get(&app, &child, "demo-en").await;
    let unblocked = item_of(&app, &child).await;
    let third = restore_as(&app, "paula", &child).await;

    let (reason, details) = conflict(&first);
    assert_eq!(reason, "parent_trashed");
    assert_eq!(details["parent"], id("leaf.longPage"));
    assert_eq!(blocked["restorable"], false);
    assert_eq!(blocked["blocked_by"]["label"], "Long page");
    assert_eq!(
        still.expect_err("still in the trash").kind,
        ErrorKind::NotFound
    );
    assert_eq!(unblocked["restorable"], true);
    third.expect("the child comes back");
}

#[laravel::test]
async fn ac_bin_18_a_slug_taken_meanwhile_blocks_the_restore() {
    let app = TestApp::fixture(Fixture::Ux).await;
    delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("deleted");
    app.as_user("paula")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-en",
                "content_type": "page",
                "parent": id("leaf.home"),
                "slug": "spring-campaign",
                "fields": { "title": "Spring again" },
            }),
        )
        .await
        .expect("a page takes the slug");

    let error = restore_as(&app, "paula", "leaf.spring")
        .await
        .expect_err("the slug is taken");

    let (reason, details) = conflict(&error);
    assert_eq!(reason, "slug_taken");
    let clashes = details["clashes"].as_array().expect("clashes");
    assert_eq!(clashes.len(), 1, "{details:#}");
    assert_eq!(clashes[0]["site"], "demo-en");
    assert_eq!(clashes[0]["path"], "/spring-campaign");
    assert!(trash_ids(&app, "ada").await.contains(&id("leaf.spring")));
}

#[laravel::test]
async fn ac_bin_19_a_leaf_outside_the_trash_cannot_be_restored() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = restore_as(&app, "paula", "leaf.contact")
        .await
        .expect_err("not in the trash");

    assert_eq!(conflict(&error).0, "not_in_trash");
}

#[laravel::test]
async fn ac_bin_20_the_scheduler_purges_an_item_at_its_purge_time() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .set("2026-12-12T10:00:00Z".parse().expect("a time"));

    let jobs = app.run_scheduler().await;

    let old_promo: oxleaf::id::LeafId = id("leaf.oldPromo").parse().expect("a leaf");
    let job = jobs
        .iter()
        .find(|job| job.operation.as_deref() == Some("PurgeTrashItem"))
        .unwrap_or_else(|| panic!("no purge: {jobs:?}"));
    assert_eq!(job.leaf, Some(old_promo));
    assert_eq!(job.outcome, oxleaf::editorial::JobOutcome::Done);
    assert_eq!(trash_ids(&app, "ada").await, [id("asset.oldBanner")]);
    let error = restore_as(&app, "paula", "leaf.oldPromo")
        .await
        .expect_err("purged");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "purged", "{entry:#}");
    assert_eq!(entry["source"], "scheduler", "{entry:#}");
    assert_eq!(entry["actor"]["user"], id("user.paula"), "{entry:#}");
    assert_eq!(entry["target"]["label"], "Old promo", "{entry:#}");
    assert_eq!(events_named(&app, "LeafPurged").len(), 1);
}

#[laravel::test]
async fn ac_bin_21_an_item_is_not_purged_a_second_early() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .set("2026-12-12T09:59:59Z".parse().expect("a time"));

    let jobs = app.run_scheduler().await;

    let item = item_of(&app, &id("leaf.oldPromo")).await;
    assert_eq!(item["restorable"], true);
    assert!(
        jobs.iter()
            .all(|job| job.operation.as_deref() != Some("PurgeTrashItem")),
        "{jobs:?}"
    );
    let purged = app
        .as_user("ada")
        .read_json("audit_list", json!({ "action": "purged" }))
        .await
        .expect("the audit log");
    assert_eq!(purged["total"], 0);
}

#[laravel::test]
async fn ac_bin_22_the_scheduler_purges_the_asset_after_its_thirty_days() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock()
        .set("2026-12-20T10:00:00Z".parse().expect("a time"));

    app.run_scheduler().await;

    assert!(trash_ids(&app, "ada").await.is_empty());
    let error = app
        .as_user("ada")
        .read_json("asset_get", json!({ "asset": id("asset.oldBanner") }))
        .await
        .expect_err("purged");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    let purged = app
        .as_user("ada")
        .read_json("audit_list", json!({ "action": "purged" }))
        .await
        .expect("the audit log");
    let entry = items(&purged)
        .into_iter()
        .find(|entry| entry["target"]["label"] == "old-banner.jpg")
        .unwrap_or_else(|| panic!("no purge of the banner: {purged:#}"));
    assert_eq!(entry["actor"]["user"], id("user.ada"), "{entry:#}");
    assert_eq!(events_named(&app, "AssetPurged").len(), 1);
}

#[laravel::test]
async fn ac_bin_23_an_administrator_empties_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let emptied = app
        .as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("ada empties the trash");

    assert_eq!(emptied["count"], 2);
    assert!(trash_ids(&app, "ada").await.is_empty());
    let error = restore_as(&app, "ada", "leaf.oldPromo")
        .await
        .expect_err("purged");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    assert_eq!(audit_count(&app).await, 11);
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "trash_emptied", "{entry:#}");
    assert_eq!(entry["details"]["count"], 2, "{entry:#}");
    let purged = app
        .as_user("ada")
        .read_json("audit_list", json!({ "action": "purged" }))
        .await
        .expect("the audit log");
    assert_eq!(purged["total"], 0);
    let events = events_named(&app, "TrashEmptied");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["count"], 2);
}

#[laravel::test]
async fn ac_bin_24_a_publisher_may_not_empty_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("paula")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect_err("no trash.empty");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(trash_ids(&app, "ada").await.len(), 2);
}

#[laravel::test]
async fn ac_bin_25_a_token_may_never_empty_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let bot = cleanup_bot(&app).await;
    let before = audit_count(&app).await;

    let error = app
        .as_principal(bot)
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect_err("user only");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(audit_count(&app).await, before);
    assert_eq!(trash_ids(&app, "ada").await.len(), 2);
}

#[laravel::test]
async fn ac_bin_26_emptying_counts_nested_items() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let child = two_items(&app).await;

    let emptied = app
        .as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("ada empties the trash");

    assert_eq!(emptied["count"], 4, "{emptied:#}");
    for leaf in [child.as_str(), "leaf.longPage"] {
        let error = restore_as(&app, "ada", leaf).await.expect_err("purged");
        assert_eq!(error.kind, ErrorKind::NotFound, "{leaf}: {error}");
    }
}

#[laravel::test]
async fn ac_bin_27_the_fixture_holds_two_items_newest_first() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let list = trash_list_as(&app, "ada", json!({}))
        .await
        .expect("ada reads the trash");

    assert_eq!(list["total"], 2);
    let listed = items(&list);
    assert_eq!(listed[0]["id"], id("asset.oldBanner"));
    assert_eq!(listed[0]["kind"], "asset");
    assert_eq!(listed[0]["label"], "old-banner.jpg");
    assert_eq!(listed[0]["site_group"], Value::Null);
    assert_eq!(listed[0]["trashed_at"], "2026-11-20T10:00:00Z");
    assert_eq!(listed[0]["purge_at"], "2026-12-20T10:00:00Z");
    assert_eq!(listed[1]["id"], id("leaf.oldPromo"));
    assert_eq!(listed[1]["kind"], "leaf");
    assert_eq!(listed[1]["label"], "Old promo");
    assert_eq!(listed[1]["content_type"], "article");
    assert_eq!(listed[1]["site_group"], "demo");
    assert_eq!(listed[1]["trashed_at"], "2026-11-12T10:00:00Z");
    assert_eq!(listed[1]["purge_at"], "2026-12-12T10:00:00Z");
}

#[laravel::test]
async fn ac_bin_28_the_trash_filters_by_kind_group_and_text() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let assets = trash_list_as(&app, "ada", json!({ "kind": "asset" }))
        .await
        .expect("assets");
    let brand = trash_list_as(&app, "ada", json!({ "site_group": "brand-b" }))
        .await
        .expect("brand b");
    let promo = trash_list_as(&app, "ada", json!({ "q": "PROMO" }))
        .await
        .expect("promo");

    assert_eq!(assets["total"], 1);
    assert_eq!(items(&assets)[0]["id"], id("asset.oldBanner"));
    assert_eq!(brand["total"], 0);
    assert_eq!(promo["total"], 1);
    assert_eq!(items(&promo)[0]["id"], id("leaf.oldPromo"));
}

#[laravel::test]
async fn ac_bin_29_the_trash_lists_what_each_user_may_restore() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let paula = trash_ids(&app, "paula").await;
    let bob = trash_ids(&app, "bob").await;
    let eddie = trash_list_as(&app, "eddie", json!({}))
        .await
        .expect_err("eddie may restore nothing");

    assert_eq!(paula, [id("asset.oldBanner"), id("leaf.oldPromo")]);
    assert_eq!(bob, [id("asset.oldBanner")]);
    assert_eq!(eddie.kind, ErrorKind::PermissionDenied, "{eddie}");
}

#[laravel::test]
async fn ac_bin_30_a_panel_limited_publisher_sees_the_items_of_her_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;
    reassign(
        &app,
        "user.nora",
        json!({ "site_group": "demo" }),
        json!(["news"]),
    )
    .await;
    delete_as(&app, "paula", "leaf.spring")
        .await
        .expect("paula deletes spring");

    delete_as(&app, "nora", "leaf.generated05")
        .await
        .expect("nora deletes an article of the news panel");
    let listed = trash_ids(&app, "nora").await;

    assert!(listed.contains(&id("leaf.generated05")), "{listed:?}");
    assert!(listed.contains(&id("leaf.oldPromo")), "{listed:?}");
    assert!(listed.contains(&id("asset.oldBanner")), "{listed:?}");
    assert!(!listed.contains(&id("leaf.spring")), "{listed:?}");
}

#[laravel::test]
async fn ac_bin_31_the_registry_holds_empty_trash_and_no_system_operation() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<oxleaf::action::ActionRegistry>();

    let names: Vec<&str> = registry.all().iter().map(|entry| entry.meta.name).collect();

    assert!(names.contains(&"EmptyTrash"), "{names:?}");
    for system in ["PurgeTrashItem", "PublishScheduled", "UnpublishScheduled"] {
        assert!(!names.contains(&system), "{system}: {names:?}");
    }
}

#[laravel::test]
async fn ac_bin_32_a_restored_leaf_with_a_purged_asset_cannot_be_published() {
    let app = TestApp::fixture(Fixture::Ux).await;
    restore_as(&app, "ada", "leaf.oldPromo")
        .await
        .expect("restored");
    app.as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("emptied");
    let version = leaf_get(&app, "leaf.oldPromo", "demo-en")
        .await
        .expect("old promo")["version"]
        .clone();

    let error = app
        .as_user("ada")
        .dispatch_json(
            "leaf_publish",
            json!({ "leaf": id("leaf.oldPromo"), "site": "demo-en", "base_version": version }),
        )
        .await
        .expect_err("the banner is gone");

    let problems = crate::publish::problems(&error);
    assert!(
        problems
            .iter()
            .any(|problem| problem["path"] == "hero_image"
                && problem["key"] == "validation.missingItem"),
        "{problems:#?}"
    );
}

#[laravel::test]
async fn ac_bin_33_an_asset_goes_to_the_trash_and_comes_back() {
    let app = TestApp::fixture(Fixture::Ux).await;

    app.as_user("ada")
        .dispatch_json("asset_delete", json!({ "asset": id("asset.unusedBanner") }))
        .await
        .expect("ada deletes the unused banner");
    let list = trash_list_as(&app, "ada", json!({}))
        .await
        .expect("the trash");
    let first = &items(&list)[0];
    assert_eq!(first["kind"], "asset");
    assert_eq!(first["id"], id("asset.unusedBanner"));
    assert_eq!(first["label"], "unused-banner.webp");
    assert_eq!(first["trashed_by"]["name"], "Ada Admin");
    assert_eq!(first["purge_at"], "2026-12-31T12:00:00Z");
    app.as_user("ada")
        .dispatch_json(
            "asset_restore",
            json!({ "asset": id("asset.unusedBanner") }),
        )
        .await
        .expect("ada restores it");

    assert!(
        !trash_ids(&app, "ada")
            .await
            .contains(&id("asset.unusedBanner"))
    );
}

#[laravel::test]
async fn ac_bin_34_the_check_before_a_delete_reads_without_writing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    create_page(&app, "paula", "leaf.longPage", "Child").await;

    let contact = app
        .as_user("paula")
        .read_json("leaf_delete_check", json!({ "leaf": id("leaf.contact") }))
        .await
        .expect("contact");
    let long_page = app
        .as_user("paula")
        .read_json("leaf_delete_check", json!({ "leaf": id("leaf.longPage") }))
        .await
        .expect("long page");

    assert_eq!(contact["child_count"], 0);
    assert_eq!(contact["blocking"].as_array().expect("blocking").len(), 4);
    assert_eq!(long_page["child_count"], 1);
    assert_eq!(long_page["blocking"], json!([]));
    let actions: Vec<&str> = app.write_log().iter().map(|entry| entry.action).collect();
    assert_eq!(actions, ["CreateLeaf"]);
}

#[laravel::test]
async fn a_blocked_delete_shows_only_the_usages_in_leaves_the_principal_may_view() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // Nora may delete pages but view nothing outside the Pages panel: `leaf.contact` is used by
    // `leaf.about` (Pages) and by `leaf.mainMenu` (the Main menu panel) on both sites.
    reassign(
        &app,
        "user.nora",
        json!({ "site_group": "demo" }),
        json!(["pages"]),
    )
    .await;
    let about = vec![
        (id("leaf.about"), "demo-en".to_owned()),
        (id("leaf.about"), "demo-nl".to_owned()),
    ];

    let error = delete_as(&app, "nora", "leaf.contact")
        .await
        .expect_err("contact is used");
    let check = app
        .as_user("nora")
        .read_json("leaf_delete_check", json!({ "leaf": id("leaf.contact") }))
        .await
        .expect("nora checks the delete");
    let usages = app
        .as_user("nora")
        .read_json("leaf_usages", json!({ "leaf": id("leaf.contact") }))
        .await
        .expect("nora reads the usages");

    let (mut rows, total) = in_use(&error);
    rows.sort();
    assert_eq!(rows, about, "{error:?}");
    assert_eq!(total, 4);
    let mut blocking: Vec<(String, String)> = check["blocking"]
        .as_array()
        .expect("blocking")
        .iter()
        .map(|row| {
            (
                row["leaf"].as_str().expect("a leaf").to_owned(),
                row["site"].as_str().expect("a site").to_owned(),
            )
        })
        .collect();
    blocking.sort();
    assert_eq!(blocking, about, "{check:#}");
    assert_eq!(check["total"], 4, "{check:#}");
    // The same rows as `leaf_usages`, in the same order.
    assert_eq!(check["blocking"], usages["items"], "{check:#} {usages:#}");
}

#[laravel::test]
async fn a_delete_stays_blocked_when_the_principal_may_view_none_of_its_usages() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // Nora may delete categories and view nothing else: `leaf.catProduct` is used only by
    // articles of the News panel, so every usage of it is hidden from her.
    reassign(
        &app,
        "user.nora",
        json!({ "site_group": "demo" }),
        json!(["categories"]),
    )
    .await;

    let check = app
        .as_user("nora")
        .read_json(
            "leaf_delete_check",
            json!({ "leaf": id("leaf.catProduct") }),
        )
        .await
        .expect("nora checks the delete");
    let error = delete_as(&app, "nora", "leaf.catProduct")
        .await
        .expect_err("the category is used");

    assert_eq!(check["blocking"], json!([]), "{check:#}");
    let total = check["total"].as_u64().expect("a total");
    assert!(total > 0, "{check:#}");
    let (rows, error_total) = in_use(&error);
    assert!(rows.is_empty(), "{error:?}");
    assert_eq!(u64::from(error_total), total);
    let actions: Vec<&str> = app.write_log().iter().map(|entry| entry.action).collect();
    assert!(!actions.contains(&"DeleteLeaf"), "{actions:?}");
}

#[laravel::test]
async fn a_trashed_leaf_carries_who_trashed_it_on_every_write() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch_json(
            "leaf_move",
            json!({ "leaf": id("leaf.oldPromo"), "parent": id("leaf.home") }),
        )
        .await
        .expect_err("in the trash");

    assert_eq!(error.kind, ErrorKind::Trashed, "{error}");
    let json = error.to_json();
    assert_eq!(json["error"]["trashed_by"]["name"], "Paula Publisher");
    assert_eq!(json["error"]["trashed_at"], "2026-11-12T10:00:00Z");
}

#[laravel::test]
async fn an_empty_trash_changes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("first");
    let before = audit_count(&app).await;
    let logged = app.write_log().len();

    let again = app
        .as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("second");

    assert_eq!(again, json!({ "count": 0, "items": [] }));
    assert_eq!(audit_count(&app).await, before);
    assert_eq!(app.write_log().len(), logged);
}

/// The sessions of the app's Postgres database that wait for a lock.
async fn lock_waiters(app: &TestApp) -> u64 {
    app.database()
        .query(
            "SELECT count(*) AS waiting FROM pg_stat_activity \
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
            &[],
        )
        .await[0]["waiting"]
        .as_u64()
        .expect("a count")
}

/// Waits up to ten seconds until at least `n` sessions of the app's Postgres database wait for a
/// lock; whether they did.
pub(crate) async fn waited_for_locks(app: &TestApp, n: u64) -> bool {
    for _ in 0..500 {
        if lock_waiters(app).await >= n {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    false
}

/// Runs `statements` in a transaction of their own connection and leaves it open: a write that
/// another transaction has to wait for until the caller commits it.
pub(crate) async fn open_write(
    connection: &laravel::db::Connection,
    statements: &[String],
) -> laravel::db::Transaction<'static> {
    let mut open = connection.begin().await.expect("a transaction");
    for statement in statements {
        open.query(laravel::db::AssertSqlSafe(statement.clone()))
            .statement()
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error:#}"));
    }
    open
}

#[laravel::test]
async fn the_purge_job_leaves_an_asset_alone_that_a_restore_committed_meanwhile() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != oxleaf::testing::Db::Postgres {
        // On SQLite a write transaction holds the database's write lock from its start, so no
        // restore commits between a purge's read and its delete.
        return;
    }
    let banner = id("asset.oldBanner");
    let token = trash_columns(&app, &banner).await.expect("the row")["trash_token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let objects = live_keys(&app, &banner).await;
    // The asset's purge time has come; a restore has written its row and removed its trash item,
    // and commits once the purge waits for it.
    app.clock()
        .set("2026-12-20T10:00:00Z".parse().expect("a time"));
    let connection = app.database().connection().await;
    let restore = open_write(
        &connection,
        &[
            format!(
                "UPDATE oxleaf_assets SET trashed_at = NULL, version = version + 1 \
                 WHERE id = '{banner}'"
            ),
            format!("DELETE FROM oxleaf_trash_items WHERE id = '{banner}'"),
        ],
    )
    .await;

    let waiting = &app;
    let (_, waited) = tokio::join!(app.run_scheduler(), async move {
        let waited = waited_for_locks(waiting, 1).await;
        restore.commit().await.expect("the restore commits");
        waited
    });
    connection.close().await;

    assert!(waited, "the purge never reached the asset");
    let row = trash_columns(&app, &banner)
        .await
        .expect("the restored asset keeps its row");
    assert_eq!(row["trashed_at"], Value::Null);
    // The sweep of the next run brings the objects back to their live keys, as after a restore.
    app.run_scheduler().await;
    for live in &objects {
        assert!(
            crate::assets_support::size_of(&app, live).await.is_some(),
            "{live}"
        );
        let hidden = hidden(&token, live);
        assert_eq!(
            crate::assets_support::size_of(&app, &hidden).await,
            None,
            "{hidden}"
        );
    }
    assert!(events_named(&app, "AssetPurged").is_empty());
    let purged = app
        .as_user("ada")
        .read_json("audit_list", json!({ "action": "purged" }))
        .await
        .expect("the audit log");
    assert!(
        items(&purged)
            .iter()
            .all(|entry| entry["target"]["label"] != "old-banner.jpg"),
        "{purged:#}"
    );
}

#[laravel::test]
async fn emptying_the_trash_skips_a_leaf_that_a_restore_committed_meanwhile() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != oxleaf::testing::Db::Postgres {
        // On SQLite a write transaction holds the database's write lock from its start, so no
        // restore commits between the read of a trash item and its purge.
        return;
    }
    let promo = id("leaf.oldPromo");
    // A restore of `leaf.oldPromo` holds its tree and has taken the leaf out of the trash.
    let connection = app.database().connection().await;
    let restore = open_write(
        &connection,
        &[
            "UPDATE oxleaf_trees SET tree_version = tree_version + 1 WHERE site_group = 'demo'"
                .to_owned(),
            format!(
                "UPDATE oxleaf_localizations SET trashed = FALSE WHERE leaf_id IN \
                 (SELECT id FROM oxleaf_leaves WHERE trashed_in = '{promo}')"
            ),
            format!("UPDATE oxleaf_leaves SET trashed_in = NULL WHERE trashed_in = '{promo}'"),
            format!("DELETE FROM oxleaf_trash_items WHERE id = '{promo}'"),
        ],
    )
    .await;

    let ada = app.as_user("ada");
    let waiting = &app;
    let (emptied, waited) = tokio::join!(ada.dispatch_json("trash_empty", json!({})), async move {
        let waited = waited_for_locks(waiting, 1).await;
        restore.commit().await.expect("the restore commits");
        waited
    });
    connection.close().await;

    assert!(waited, "the purge never reached the tree");
    let emptied = emptied.expect("the trash is emptied");
    assert_eq!(
        emptied,
        json!({
            "count": 1,
            "items": [{ "id": id("asset.oldBanner"), "kind": "asset", "label": "old-banner.jpg" }],
        })
    );
    let rows = app
        .database()
        .query(
            "SELECT id FROM oxleaf_leaves WHERE id = $1",
            &[Value::from(promo.clone())],
        )
        .await;
    assert_eq!(rows.len(), 1, "the restored leaf is kept");
    let event = events_named(&app, "TrashEmptied");
    assert_eq!(event.len(), 1);
    assert_eq!(event[0]["count"], 1, "{event:?}");
}

/// Counts every statement the app's database runs from now on.
async fn statements(app: &TestApp) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&count);
    app.app()
        .resolve::<laravel::db::DatabaseManager>()
        .await
        .listen(move |_| {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
    count
}

/// How many statements `run` made the app's database run.
async fn statements_of<T>(
    count: &std::sync::atomic::AtomicUsize,
    run: impl std::future::Future<Output = T>,
) -> (usize, T) {
    let before = count.load(std::sync::atomic::Ordering::SeqCst);
    let value = run.await;
    (
        count.load(std::sync::atomic::Ordering::SeqCst) - before,
        value,
    )
}

#[laravel::test]
async fn a_trash_list_page_costs_the_same_however_many_items_the_trash_holds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let count = statements(&app).await;
    let (small, listed) = statements_of(&count, trash_list_as(&app, "ada", json!({}))).await;
    assert_eq!(listed.expect("ada lists the trash")["total"], 2);
    for n in 1..=20 {
        delete_as(&app, "paula", &format!("leaf.generated{n:02}"))
            .await
            .unwrap_or_else(|error| panic!("paula deletes generated{n:02}: {error}"));
    }

    let (large, listed) = statements_of(&count, trash_list_as(&app, "ada", json!({}))).await;

    assert_eq!(listed.expect("ada lists the trash")["total"], 22);
    assert!(small > 0, "the statements are counted");
    assert_eq!(large, small, "statements for 22 items against 2");
}

#[laravel::test]
async fn purging_a_subtree_costs_the_same_however_many_leaves_it_holds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("the fixture's trash is emptied");
    let count = statements(&app).await;
    // A page with `children` child pages, moved to the trash as one item.
    let trashed_with = async |title: &str, children: u32| {
        let parent = create_page(&app, "paula", "leaf.home", title).await;
        for n in 1..=children {
            app.as_user("paula")
                .dispatch_json(
                    "leaf_create",
                    json!({
                        "site": "demo-en",
                        "content_type": "page",
                        "parent": parent,
                        "fields": { "title": format!("{title} {n}") },
                    }),
                )
                .await
                .unwrap_or_else(|error| panic!("paula creates {title} {n}: {error}"));
        }
        delete_as(&app, "paula", &parent).await.expect("deleted");
    };
    trashed_with("Small", 1).await;
    let (small, emptied) = statements_of(
        &count,
        app.as_user("ada").dispatch_json("trash_empty", json!({})),
    )
    .await;
    assert_eq!(emptied.expect("emptied")["count"], 1);
    trashed_with("Large", 10).await;

    let (large, emptied) = statements_of(
        &count,
        app.as_user("ada").dispatch_json("trash_empty", json!({})),
    )
    .await;

    assert_eq!(emptied.expect("emptied")["count"], 1);
    assert!(small > 0, "the statements are counted");
    assert_eq!(large, small, "statements for 11 leaves against 2");
}

/// `DeleteAsset` of an asset (a symbolic name of the UX fixture or an id) as `acting`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn asset_delete(
    acting: &oxleaf::testing::Acting<'_>,
    asset: &str,
) -> Result<Value, Error> {
    acting
        .dispatch_json("asset_delete", json!({ "asset": asset_ref(asset) }))
        .await
}

/// `RestoreAsset` of an asset (a symbolic name of the UX fixture or an id) as `acting`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn asset_restore(
    acting: &oxleaf::testing::Acting<'_>,
    asset: &str,
) -> Result<Value, Error> {
    acting
        .dispatch_json("asset_restore", json!({ "asset": asset_ref(asset) }))
        .await
}

/// `asset_get` of an asset as `ada`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
pub(crate) async fn asset_get(app: &TestApp, asset: &str) -> Result<Value, Error> {
    app.as_user("ada")
        .read_json("asset_get", json!({ "asset": asset_ref(asset) }))
        .await
}

/// A symbolic name of the UX fixture as its id; an asset id as it is.
fn asset_ref(asset: &str) -> String {
    if asset.starts_with("asset.") {
        id(asset)
    } else {
        asset.to_owned()
    }
}

/// The trash columns of an asset's row of `oxleaf_assets`: `trashed_at`, `trash_token`,
/// `objects_in_trash`, `folder`, `version`; `None` without a row.
pub(crate) async fn trash_columns(
    app: &TestApp,
    asset: &str,
) -> Option<serde_json::Map<String, Value>> {
    app.database()
        .query(
            "SELECT trashed_at, trash_token, objects_in_trash, folder, version, filename, \
             storage_name FROM oxleaf_assets WHERE id = $1",
            &[Value::from(asset_ref(asset))],
        )
        .await
        .into_iter()
        .next()
}

/// Every key an asset's objects have under its live prefix: its original and each `ready`
/// derivative, as the rows hold them now.
pub(crate) async fn live_keys(app: &TestApp, asset: &str) -> Vec<String> {
    let asset = asset_ref(asset);
    let row = trash_columns(app, &asset).await.expect("the asset's row");
    let mut keys = vec![format!(
        "assets/{asset}/{}",
        row["storage_name"].as_str().expect("a storage name")
    )];
    for derivative in crate::assets_support::derivative_rows(app, &asset).await {
        if derivative["state"] == "ready" {
            keys.push(format!(
                "assets/{asset}/{}",
                derivative["storage_key"].as_str().expect("a key")
            ));
        }
    }
    keys
}

/// A live key under the trash prefix of `token`.
pub(crate) fn hidden(token: &str, live: &str) -> String {
    format!(
        "_trash/{token}/{}",
        live.strip_prefix("assets/").expect("a live key")
    )
}

#[laravel::test]
async fn the_trash_events_name_the_descendants_that_moved_with_a_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = app
        .as_user("ada")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-en",
                "content_type": "page",
                "parent": id("leaf.services"),
                "fields": { "title": "Below services" }
            }),
        )
        .await
        .expect("ada creates a child of the services");
    let child = created["leaf"].clone();

    delete_as(&app, "ada", "leaf.services")
        .await
        .expect("ada deletes the services");
    restore_as(&app, "ada", "leaf.services")
        .await
        .expect("ada restores them");
    delete_as(&app, "ada", "leaf.services")
        .await
        .expect("ada deletes them again");
    app.as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("ada empties the trash");

    let trashed = events_named(&app, "LeafTrashed");
    let restored = events_named(&app, "LeafRestored");
    let emptied = events_named(&app, "TrashEmptied");
    assert_eq!(trashed.len(), 2, "{trashed:#?}");
    for event in &trashed {
        assert_eq!(event["descendants"], json!([child]), "{event:#}");
    }
    assert_eq!(restored[0]["descendants"], json!([child]));
    assert_eq!(emptied[0]["descendants"], json!([child]));
}
