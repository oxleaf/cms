//! FOLLOW: following a site. The sync of a save into the working drafts of the sites that follow
//! the saved site, what a save reports, the shared sync revision of a follower, the lock that
//! serializes the draft writes of one leaf, and the comparison `leaf_get` returns.
//!
//! The tests whose names start with `ac_` are the checks of their ACs; the others test the merge
//! itself, on documents of the schema `Follow`, and carry no AC ID. Every test runs on both
//! databases, except the checks of AC-FOLLOW-31 that hold the draft lock, which need PostgreSQL's
//! row locks (SQLite has one writer).

use oxleaf::action::ErrorData;
use oxleaf::audit::{AuditList, AuditLog};
use oxleaf::id::LeafId;
use oxleaf::schema::{Fields, SchemaDescription};
use oxleaf::site::follow::{compare, merge};
use oxleaf::storage::{DraftWrite, Variant};
use oxleaf::testing::ux::{FIXTURE_AGENT_TOKEN, configure_following};
use oxleaf::testing::{Db, Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::mcp::{call_tool, result, structured};
use crate::publish::{audit_count, events_named, get_live, id, newest_entry};
use crate::schemas::follow::{self, Base, base, base_fields, paragraph, text_block, uid, wide};
use crate::schemas::lab;
use crate::store::warm_pool;

/// "The UX fixture with following".
pub(crate) async fn ux_following() -> TestApp {
    TestApp::builder()
        .configure(configure_following)
        .seed(Fixture::Ux)
        .env(
            "OXLEAF_SITE_BRAND_B_EN_URL",
            "http://brand-b.localhost:8000",
        )
        .build()
        .await
}

/// `leaf_get` of a leaf on a site as `user`.
async fn read(app: &TestApp, user: &str, leaf: LeafId, site: &str) -> Value {
    app.as_user(user)
        .read_json("leaf_get", json!({ "leaf": leaf, "site": site }))
        .await
        .unwrap_or_else(|error| panic!("{user} reads {leaf} on {site}: {error}"))
}

/// `leaf_get` as `root`.
async fn doc(app: &TestApp, leaf: LeafId, site: &str) -> Value {
    read(app, "root", leaf, site).await
}

/// The working draft's version on a site.
async fn version(app: &TestApp, leaf: LeafId, site: &str) -> u64 {
    doc(app, leaf, site).await["version"]
        .as_u64()
        .expect("a version")
}

/// `UpdateLeaf` as `user` on `site` at the current version with `fields`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn try_update(
    app: &TestApp,
    user: &str,
    leaf: LeafId,
    site: &str,
    fields: Value,
) -> Result<Value, Error> {
    let base = version(app, leaf, site).await;
    app.as_user(user)
        .dispatch_json(
            "leaf_update",
            json!({ "leaf": leaf, "site": site, "base_version": base, "fields": fields }),
        )
        .await
}

/// [`try_update`] as `root`, which succeeds.
async fn update(app: &TestApp, leaf: LeafId, site: &str, fields: Value) -> Value {
    try_update(app, "root", leaf, site, fields.clone())
        .await
        .unwrap_or_else(|error| panic!("root saves {fields} on {site}: {error}"))
}

/// The stored list `field` of the working draft on `site`, changed by `change`.
async fn stored_with(
    app: &TestApp,
    leaf: LeafId,
    site: &str,
    field: &str,
    change: impl FnOnce(&mut Vec<Value>),
) -> Value {
    let mut list = doc(app, leaf, site).await["fields"][field]
        .as_array()
        .expect("a list")
        .clone();
    change(&mut list);
    Value::Array(list)
}

/// The position of the item `name` in a list.
fn at(list: &[Value], name: &str) -> usize {
    list.iter()
        .position(|item| item["_uid"] == uid(name))
        .unwrap_or_else(|| panic!("uid.{name} is in the list"))
}

/// The item `name` of a list.
fn item<'a>(list: &'a mut [Value], name: &str) -> &'a mut Value {
    let index = at(list, name);
    &mut list[index]
}

/// The `_uid`s of a list, as names of `uid.<name>` where one matches (else the raw `_uid`).
fn names(list: &Value) -> Vec<String> {
    const NAMES: [&str; 18] = [
        "h", "a", "b", "g", "g1", "g2", "g3", "n", "x", "x1", "x2", "l1", "l2", "l3", "o1", "o2",
        "n2", "y",
    ];
    list.as_array()
        .expect("a list")
        .iter()
        .map(|item| {
            let raw = item["_uid"].as_str().expect("a _uid").to_owned();
            NAMES
                .iter()
                .find(|name| uid(name) == raw)
                .map_or(raw, |name| (*name).to_owned())
        })
        .collect()
}

/// The block `name` of the top-level `blocks` of a document.
fn block<'a>(document: &'a Value, name: &str) -> &'a Value {
    document["fields"]["blocks"]
        .as_array()
        .expect("blocks")
        .iter()
        .find(|block| block["_uid"] == uid(name))
        .unwrap_or_else(|| panic!("the block uid.{name}"))
}

/// How often a `_uid` occurs anywhere in a value.
fn occurrences(value: &Value, uid: &str) -> usize {
    match value {
        Value::Object(object) => {
            usize::from(object.get("_uid").and_then(Value::as_str) == Some(uid))
                + object
                    .values()
                    .map(|value| occurrences(value, uid))
                    .sum::<usize>()
        }
        Value::Array(items) => items.iter().map(|value| occurrences(value, uid)).sum(),
        _ => 0,
    }
}

/// `revision_list` of a leaf on a site, newest first.
async fn revisions(app: &TestApp, leaf: LeafId, site: &str) -> Vec<Value> {
    app.as_user("root")
        .read_json("revision_list", json!({ "leaf": leaf, "site": site }))
        .await
        .expect("root lists the revisions")["items"]
        .as_array()
        .expect("items")
        .clone()
}

/// `revision_get` of one revision.
async fn revision(app: &TestApp, leaf: LeafId, site: &str, number: u32) -> Value {
    app.as_user("root")
        .read_json(
            "revision_get",
            json!({ "leaf": leaf, "site": site, "revision": number }),
        )
        .await
        .expect("root reads the revision")
}

/// The audit log's first page, newest first, as JSON: read through the audit log itself, because
/// no role of the schema `Follow` holds `audit.view`.
async fn audit_page(app: &TestApp) -> Value {
    let page = app
        .resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("the audit log reads");
    serde_json::to_value(page).expect("JSON")
}

/// The newest audit entry of the app.
async fn newest_audit(app: &TestApp) -> Value {
    audit_page(app).await["items"][0].clone()
}

/// The number of audit entries.
async fn audit_total(app: &TestApp) -> u64 {
    audit_page(app).await["total"].as_u64().expect("a total")
}

/// AC-FOLLOW-05's When: a new `text` block `uid.n` between `uid.a` and `uid.b` on `hq-en`.
async fn insert_n(app: &TestApp, base: &Base) -> Value {
    let blocks = stored_with(app, base.base, "hq-en", "blocks", |list| {
        let after = at(list, "a") + 1;
        list.insert(after, text_block("n", "New", "n-new"));
    })
    .await;
    update(app, base.base, "hq-en", json!({ "blocks": blocks })).await
}

/// AC-FOLLOW-13's When: `uid.g1` taken out of `uid.g` and placed after `uid.b`, on `hq-en`.
async fn move_g1(app: &TestApp, base: &Base) -> Value {
    let blocks = stored_with(app, base.base, "hq-en", "blocks", |list| {
        let items = item(list, "g")["items"].as_array_mut().expect("items");
        let index = items
            .iter()
            .position(|inner| inner["_uid"] == uid("g1"))
            .expect("uid.g1");
        let g1 = items.remove(index);
        let after = at(list, "b") + 1;
        list.insert(after, g1);
    })
    .await;
    update(app, base.base, "hq-en", json!({ "blocks": blocks })).await
}

/// AC-FOLLOW-22's Given: two new `text` blocks appended on `hq-nl` (six, the maximum).
async fn fill_hq_nl(app: &TestApp, base: &Base) {
    let blocks = stored_with(app, base.base, "hq-nl", "blocks", |list| {
        list.push(text_block("x1", "Eigen 1", ""));
        list.push(text_block("x2", "Eigen 2", ""));
    })
    .await;
    update(app, base.base, "hq-nl", json!({ "blocks": blocks })).await;
}

/// `blocks` of `hq-en` with a new `text` block `uid.n` appended.
async fn with_n_appended(app: &TestApp, base: &Base) -> Value {
    stored_with(app, base.base, "hq-en", "blocks", |list| {
        list.push(text_block("n", "New", ""));
    })
    .await
}

#[laravel::test]
async fn ac_follow_01_a_save_carries_into_both_followers_and_not_into_another_site() {
    let (app, base) = base().await;
    let de_before = doc(&app, base.base, "hq-de").await;

    let saved = update(
        &app,
        base.base,
        "hq-en",
        json!({ "intro": "Intro 2", "body": paragraph("Body 2") }),
    )
    .await;

    assert_eq!(
        saved["synced_sites"],
        json!(["shop-en", "hq-nl"]),
        "{saved:#}"
    );
    let en = doc(&app, base.base, "hq-en").await;
    for site in ["shop-en", "hq-nl"] {
        let follower = doc(&app, base.base, site).await;
        assert_eq!(follower["fields"]["intro"], "Intro 2", "{site}");
        assert_eq!(follower["fields"]["body"], en["fields"]["body"], "{site}");
        assert_eq!(follower["version"], 2, "{site}");
    }
    let de = doc(&app, base.base, "hq-de").await;
    assert_eq!(de["fields"], de_before["fields"]);
    assert_eq!(de["version"], 1);
}

#[laravel::test]
async fn ac_follow_02_a_translated_value_stays() {
    let (app, base) = base().await;
    update(
        &app,
        base.base,
        "hq-nl",
        json!({ "intro": "Inleiding", "body": paragraph("Tekst") }),
    )
    .await;

    let saved = update(
        &app,
        base.base,
        "hq-en",
        json!({ "intro": "Intro 2", "body": paragraph("Body 2") }),
    )
    .await;

    assert_eq!(saved["synced_sites"], json!(["shop-en"]), "{saved:#}");
    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(nl["fields"]["intro"], "Inleiding");
    assert_eq!(nl["fields"]["body"], paragraph("Tekst"));
    assert_eq!(nl["version"], 2);
}

#[laravel::test]
async fn ac_follow_03_a_value_that_is_equal_again_follows_again() {
    let (app, base) = base().await;
    update(
        &app,
        base.base,
        "hq-nl",
        json!({ "intro": "Inleiding", "body": paragraph("Tekst") }),
    )
    .await;
    update(
        &app,
        base.base,
        "hq-en",
        json!({ "intro": "Intro 2", "body": paragraph("Body 2") }),
    )
    .await;
    update(&app, base.base, "hq-nl", json!({ "intro": "Intro 2" })).await;

    update(&app, base.base, "hq-en", json!({ "intro": "Intro 3" })).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(nl["fields"]["intro"], "Intro 3");
    assert_eq!(nl["fields"]["body"], paragraph("Tekst"));
}

#[laravel::test]
async fn ac_follow_04_values_inside_blocks_follow_where_the_follower_held_the_old_one() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        item(list, "a")["body"] = json!("Alfa");
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        item(list, "a")["body"] = json!("Alpha 2");
        item(list, "h")["heading"] = json!("Welcome 2");
    })
    .await;
    update(&app, base.base, "hq-en", json!({ "blocks": blocks })).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(block(&nl, "a")["body"], "Alfa");
    assert_eq!(block(&nl, "h")["heading"], "Welcome 2");
    let shop = doc(&app, base.base, "shop-en").await;
    assert_eq!(block(&shop, "a")["body"], "Alpha 2");
    assert_eq!(block(&shop, "h")["heading"], "Welcome 2");
}

#[laravel::test]
async fn ac_follow_05_a_new_block_arrives_whole_on_the_followers() {
    let (app, base) = base().await;

    insert_n(&app, &base).await;

    for site in ["shop-en", "hq-nl"] {
        let follower = doc(&app, base.base, site).await;
        assert_eq!(
            names(&follower["fields"]["blocks"]),
            ["h", "a", "n", "b", "g"],
            "{site}"
        );
        assert_eq!(block(&follower, "n")["body"], "New", "{site}");
        assert_eq!(block(&follower, "n")["note"], "n-new", "{site}");
    }
}

#[laravel::test]
async fn ac_follow_06_a_new_block_sits_after_the_nearest_block_the_follower_has() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        let index = at(list, "a");
        list.remove(index);
        list.push(text_block("x", "Eigen", ""));
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    insert_n(&app, &base).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(
        names(&nl["fields"]["blocks"]),
        ["h", "n", "b", "g", "x"],
        "{nl:#}"
    );
}

#[laravel::test]
async fn ac_follow_07_a_removed_block_goes_and_its_revisions_keep_it() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        item(list, "b")["body"] = json!("Bèta");
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        let index = at(list, "b");
        list.remove(index);
    })
    .await;
    update(&app, base.base, "hq-en", json!({ "blocks": blocks })).await;

    for site in ["shop-en", "hq-nl"] {
        let follower = doc(&app, base.base, site).await;
        assert_eq!(
            occurrences(&follower["fields"]["blocks"], &uid("b")),
            0,
            "{site}"
        );
    }
    let kept = revision(&app, base.base, "hq-nl", 2).await;
    let b = kept["fields"]["blocks"]
        .as_array()
        .expect("blocks")
        .iter()
        .find(|block| block["_uid"] == uid("b"))
        .expect("revision 2 holds uid.b")
        .clone();
    assert_eq!(b["body"], "Bèta");
}

#[laravel::test]
async fn ac_follow_08_a_new_order_arrives_and_the_followers_own_block_stays_after_its_block() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        let after = at(list, "a") + 1;
        list.insert(after, text_block("x", "Eigen", ""));
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        let order = ["g", "b", "a", "h"];
        let mut reordered: Vec<Value> = order
            .iter()
            .map(|name| list[at(list, name)].clone())
            .collect();
        std::mem::swap(list, &mut reordered);
    })
    .await;
    update(&app, base.base, "hq-en", json!({ "blocks": blocks })).await;

    let shop = doc(&app, base.base, "shop-en").await;
    assert_eq!(names(&shop["fields"]["blocks"]), ["g", "b", "a", "h"]);
    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(names(&nl["fields"]["blocks"]), ["g", "b", "a", "x", "h"]);
}

#[laravel::test]
async fn ac_follow_09_an_own_order_stands_and_values_still_follow() {
    let (app, base) = base().await;
    let reorder = |order: [&'static str; 4]| {
        move |list: &mut Vec<Value>| {
            let mut reordered: Vec<Value> = order
                .iter()
                .map(|name| list[at(list, name)].clone())
                .collect();
            std::mem::swap(list, &mut reordered);
        }
    };
    let nl_blocks = stored_with(
        &app,
        base.base,
        "hq-nl",
        "blocks",
        reorder(["b", "a", "h", "g"]),
    )
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        reorder(["g", "h", "a", "b"])(list);
        item(list, "h")["heading"] = json!("Welcome 2");
    })
    .await;
    update(&app, base.base, "hq-en", json!({ "blocks": blocks })).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(names(&nl["fields"]["blocks"]), ["b", "a", "h", "g"]);
    assert_eq!(block(&nl, "h")["heading"], "Welcome 2");
}

#[laravel::test]
async fn ac_follow_10_nested_items_are_removed_and_added_inside_their_container() {
    let (app, base) = base().await;

    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        let items = item(list, "g")["items"].as_array_mut().expect("items");
        items.retain(|inner| inner["_uid"] != uid("g1"));
        items.push(text_block("g3", "Inner three", ""));
    })
    .await;
    update(&app, base.base, "hq-en", json!({ "blocks": blocks })).await;

    for site in ["shop-en", "hq-nl"] {
        let follower = doc(&app, base.base, site).await;
        assert_eq!(
            names(&block(&follower, "g")["items"]),
            ["g2", "g3"],
            "{site}"
        );
        assert_eq!(occurrences(&follower["fields"], &uid("g1")), 0, "{site}");
    }
}

#[laravel::test]
async fn ac_follow_11_list_items_follow_like_blocks() {
    let (app, base) = base().await;
    let nl_links = stored_with(&app, base.base, "hq-nl", "links", |list| {
        item(list, "l1")["label"] = json!("Een");
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "links": nl_links })).await;

    let links = stored_with(&app, base.base, "hq-en", "links", |list| {
        let mut l1 = item(list, "l1").clone();
        l1["weight"] = json!(10);
        *list = vec![
            json!({ "_uid": uid("l3"), "label": "Three", "weight": 3 }),
            l1,
        ];
    })
    .await;
    update(&app, base.base, "hq-en", json!({ "links": links })).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(names(&nl["fields"]["links"]), ["l3", "l1"]);
    let nl_links = nl["fields"]["links"].as_array().expect("links");
    assert_eq!(nl_links[1]["label"], "Een");
    assert_eq!(nl_links[1]["weight"], 10);
    let shop = doc(&app, base.base, "shop-en").await;
    let shop_links = shop["fields"]["links"].as_array().expect("links");
    let shop_l1 = &shop_links[at(shop_links, "l1")];
    assert_eq!(shop_l1["label"], "One");
    assert_eq!(shop_l1["weight"], 10);
}

#[laravel::test]
async fn ac_follow_12_a_block_of_another_type_with_the_same_uid_replaces_the_followers() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        item(list, "b")["body"] = json!("Bèta");
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        *item(list, "b") = json!({ "_type": "hero", "_uid": uid("b"), "heading": "Now a hero" });
    })
    .await;
    update(&app, base.base, "hq-en", json!({ "blocks": blocks })).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(names(&nl["fields"]["blocks"]), ["h", "a", "b", "g"]);
    assert_eq!(block(&nl, "b")["_type"], "hero");
    assert_eq!(block(&nl, "b")["heading"], "Now a hero");
}

#[laravel::test]
async fn ac_follow_13_a_moved_block_takes_the_followers_own_values_along() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        let items = item(list, "g")["items"].as_array_mut().expect("items");
        let g1 = items
            .iter_mut()
            .find(|inner| inner["_uid"] == uid("g1"))
            .expect("uid.g1");
        g1["body"] = json!("Binnen een");
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    move_g1(&app, &base).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(names(&nl["fields"]["blocks"]), ["h", "a", "b", "g1", "g"]);
    assert_eq!(block(&nl, "g1")["body"], "Binnen een");
    assert_eq!(names(&block(&nl, "g")["items"]), ["g2"]);
    assert_eq!(occurrences(&nl["fields"], &uid("g1")), 1);
}

#[laravel::test]
async fn ac_follow_14_a_block_the_follower_removed_does_not_come_back_by_a_move() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        let items = item(list, "g")["items"].as_array_mut().expect("items");
        items.retain(|inner| inner["_uid"] != uid("g1"));
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    let saved = move_g1(&app, &base).await;

    assert_eq!(saved["synced_sites"], json!(["shop-en"]), "{saved:#}");
    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(occurrences(&nl["fields"], &uid("g1")), 0);
    assert_eq!(nl["version"], 2);
}

#[laravel::test]
async fn ac_follow_15_fields_that_do_not_follow_are_never_carried() {
    let (app, base) = base().await;
    let before: Vec<Value> = [
        doc(&app, base.base, "shop-en").await,
        doc(&app, base.base, "hq-nl").await,
    ]
    .to_vec();
    let own_blocks = stored_with(&app, base.base, "hq-en", "own_blocks", |list| {
        item(list, "o1")["body"] = json!("Own 2");
        list.push(text_block("o2", "Own two", ""));
    })
    .await;
    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        item(list, "a")["note"] = json!("n-a2");
    })
    .await;

    let saved = update(
        &app,
        base.base,
        "hq-en",
        json!({ "local_note": "Note 2", "own_blocks": own_blocks, "blocks": blocks }),
    )
    .await;

    assert_eq!(saved["synced_sites"], json!([]), "{saved:#}");
    for (site, before) in ["shop-en", "hq-nl"].into_iter().zip(before) {
        let after = doc(&app, base.base, site).await;
        assert_eq!(after["fields"], before["fields"], "{site}");
        assert_eq!(after["version"], 1, "{site}");
    }
}

#[laravel::test]
async fn ac_follow_16_a_content_type_that_does_not_follow_carries_only_its_opted_in_field() {
    let (app, base) = base().await;

    let saved = update(
        &app,
        base.memo,
        "hq-en",
        json!({ "text": "T2", "pinned": "P2" }),
    )
    .await;

    assert_eq!(saved["synced_sites"], json!(["hq-nl"]), "{saved:#}");
    let nl = doc(&app, base.memo, "hq-nl").await;
    assert_eq!(nl["fields"]["text"], "T");
    assert_eq!(nl["fields"]["pinned"], "P2");
    let shop = nl["localizations"]
        .as_array()
        .expect("localizations")
        .iter()
        .find(|entry| entry["site"] == "shop-en")
        .expect("an entry for shop-en")
        .clone();
    assert_eq!(shop["state"], "absent");
}

#[laravel::test]
async fn ac_follow_17_one_write_per_site_carries_shared_and_followed_values() {
    let (app, base) = base().await;

    let saved = update(
        &app,
        base.base,
        "hq-en",
        json!({ "code": "C-2", "intro": "Intro 2" }),
    )
    .await;

    assert_eq!(
        saved["synced_sites"],
        json!(["hq-de", "shop-en", "hq-nl"]),
        "{saved:#}"
    );
    let de = doc(&app, base.base, "hq-de").await;
    assert_eq!(de["fields"]["code"], "C-2");
    assert_eq!(de["fields"]["intro"], "Intro");
    assert_eq!(de["version"], 2);
    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(nl["fields"]["code"], "C-2");
    assert_eq!(nl["fields"]["intro"], "Intro 2");
    assert_eq!(nl["version"], 2);
    let list = revisions(&app, base.base, "hq-nl").await;
    assert_eq!(list.len(), 2, "{list:#?}");
    assert_eq!(list[0]["event"], "updated");
    assert_eq!(list[0]["detail"], json!({ "synced_from": "hq-en" }));
}

#[laravel::test]
async fn ac_follow_18_a_followers_save_carries_nowhere() {
    let (app, base) = base().await;
    let en_before = doc(&app, base.base, "hq-en").await;
    let nl_before = doc(&app, base.base, "hq-nl").await;

    let saved = update(&app, base.base, "shop-en", json!({ "intro": "Shop intro" })).await;

    assert_eq!(saved["synced_sites"], json!([]), "{saved:#}");
    for (site, before) in [("hq-en", en_before), ("hq-nl", nl_before)] {
        let after = doc(&app, base.base, site).await;
        assert_eq!(after["fields"], before["fields"], "{site}");
        assert_eq!(after["version"], before["version"], "{site}");
    }
}

#[laravel::test]
async fn ac_follow_19_a_restore_carries_into_the_followers() {
    let (app, base) = base().await;
    update(&app, base.base, "hq-en", json!({ "intro": "Intro 2" })).await;
    let v = version(&app, base.base, "hq-en").await;

    let restored = app
        .as_user("root")
        .dispatch_json(
            "revision_restore",
            json!({ "leaf": base.base, "site": "hq-en", "base_version": v, "revision": 1 }),
        )
        .await
        .expect("root restores revision 1");

    assert_eq!(
        restored["synced_sites"],
        json!(["shop-en", "hq-nl"]),
        "{restored:#}"
    );
    for site in ["shop-en", "hq-nl"] {
        assert_eq!(
            doc(&app, base.base, site).await["fields"]["intro"],
            "Intro",
            "{site}"
        );
    }
}

#[laravel::test]
async fn ac_follow_20_a_translation_into_the_followed_site_carries_into_the_followers() {
    let (app, base) = base().await;
    update(&app, base.base, "hq-de", json!({ "intro": "Einleitung" })).await;
    let v = version(&app, base.base, "hq-en").await;

    let translated = app
        .as_user("root")
        .dispatch_json(
            "leaf_translate",
            json!({
                "leaf": base.base, "site": "hq-en", "source": "hq-de", "mode": "replace",
                "base_version": v,
            }),
        )
        .await
        .expect("root copies hq-de into hq-en");

    for site in ["hq-en", "shop-en", "hq-nl"] {
        assert_eq!(
            doc(&app, base.base, site).await["fields"]["intro"],
            "Einleitung",
            "{site}"
        );
    }
    assert_eq!(
        translated["synced_sites"],
        json!(["shop-en", "hq-nl"]),
        "{translated:#}"
    );
    assert!(translated.get("sync_skipped").is_none(), "{translated:#}");
    let newest = newest_audit(&app).await;
    assert_eq!(newest["code"], "translated", "{newest:#}");
    assert_eq!(
        newest["details"]["synced_sites"],
        json!(["shop-en", "hq-nl"]),
        "{newest:#}"
    );
}

#[laravel::test]
async fn ac_follow_21_a_disabled_localization_keeps_following() {
    let (app, base) = base().await;
    app.as_user("root")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": base.base, "site": "hq-nl" }),
        )
        .await
        .expect("root disables follow.base on hq-nl");

    let saved = update(&app, base.base, "hq-en", json!({ "intro": "Intro 2" })).await;
    app.as_user("root")
        .dispatch_json("leaf_enable", json!({ "leaf": base.base, "site": "hq-nl" }))
        .await
        .expect("root enables follow.base on hq-nl");

    assert_eq!(
        saved["synced_sites"],
        json!(["shop-en", "hq-nl"]),
        "{saved:#}"
    );
    assert_eq!(
        doc(&app, base.base, "hq-nl").await["fields"]["intro"],
        "Intro 2"
    );
}

#[laravel::test]
async fn ac_follow_22_a_follower_that_cannot_take_the_change_is_skipped_and_reported() {
    let (app, base) = base().await;
    fill_hq_nl(&app, &base).await;
    let nl_before = doc(&app, base.base, "hq-nl").await;
    let blocks = with_n_appended(&app, &base).await;

    let saved = update(
        &app,
        base.base,
        "hq-en",
        json!({ "intro": "Intro 2", "blocks": blocks }),
    )
    .await;

    assert_eq!(saved["synced_sites"], json!(["shop-en"]), "{saved:#}");
    let skipped = saved["sync_skipped"].as_array().expect("sync_skipped");
    assert_eq!(skipped.len(), 1, "{saved:#}");
    assert_eq!(skipped[0]["site"], "hq-nl");
    let problems = skipped[0]["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{saved:#}");
    assert_eq!(problems[0]["path"], "blocks");
    assert_eq!(problems[0]["key"], "blocks.max");
    assert_eq!(problems[0]["tier"], "save");
    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(nl["fields"], nl_before["fields"]);
    assert_eq!(nl["fields"]["intro"], "Intro");
    assert_eq!(nl["version"], 2);
    let shop = doc(&app, base.base, "shop-en").await;
    assert_eq!(shop["fields"]["intro"], "Intro 2");
    assert_eq!(occurrences(&shop["fields"]["blocks"], &uid("n")), 1);
    let newest = newest_audit(&app).await;
    assert_eq!(
        newest["details"]["synced_sites"],
        json!(["shop-en"]),
        "{newest:#}"
    );
    assert_eq!(
        newest["details"]["sync_skipped"],
        json!(["hq-nl"]),
        "{newest:#}"
    );
}

#[laravel::test]
async fn ac_follow_23_a_skipped_follower_still_gets_the_shared_value() {
    let (app, base) = base().await;
    fill_hq_nl(&app, &base).await;
    let blocks = with_n_appended(&app, &base).await;

    let saved = update(
        &app,
        base.base,
        "hq-en",
        json!({ "code": "C-2", "blocks": blocks }),
    )
    .await;

    assert_eq!(
        saved["synced_sites"],
        json!(["hq-de", "shop-en", "hq-nl"]),
        "{saved:#}"
    );
    let skipped: Vec<&Value> = saved["sync_skipped"]
        .as_array()
        .expect("sync_skipped")
        .iter()
        .map(|entry| &entry["site"])
        .collect();
    assert_eq!(skipped, [&json!("hq-nl")], "{saved:#}");
    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(nl["fields"]["code"], "C-2");
    let nl_blocks = nl["fields"]["blocks"].as_array().expect("blocks");
    assert_eq!(nl_blocks.len(), 6);
    assert_eq!(occurrences(&nl["fields"], &uid("n")), 0);
    assert_eq!(nl["version"], 3);
}

#[laravel::test]
async fn ac_follow_24_a_skipped_change_is_not_retried() {
    let (app, base) = base().await;
    fill_hq_nl(&app, &base).await;
    let blocks = with_n_appended(&app, &base).await;
    update(
        &app,
        base.base,
        "hq-en",
        json!({ "intro": "Intro 2", "blocks": blocks }),
    )
    .await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        list.pop();
    })
    .await;
    update(&app, base.base, "hq-nl", json!({ "blocks": nl_blocks })).await;

    update(&app, base.base, "hq-en", json!({ "title": "Base 2" })).await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(nl["fields"]["title"], "Base 2");
    assert_eq!(nl["fields"]["intro"], "Intro");
    assert_eq!(occurrences(&nl["fields"], &uid("n")), 0);
}

/// The `_uid` of the block AC-FOLLOW-25 and AC-FOLLOW-37 append to About us.
fn appended_uid() -> String {
    fixture_id("follow.test.appended").to_string()
}

/// AC-FOLLOW-25's When: `ada` appends a new `text` block to `leaf.about` (`demo-en`).
async fn append_to_about(app: &TestApp) -> Value {
    let about: LeafId = serde_json::from_value(json!(id("leaf.about"))).expect("an id");
    let en = read(app, "ada", about, "demo-en").await;
    let mut blocks = en["fields"]["blocks"].as_array().expect("blocks").clone();
    blocks.push(json!({
        "_type": "text", "_uid": appended_uid(), "body": paragraph("A new paragraph."),
    }));
    app.as_user("ada")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": about, "site": "demo-en", "base_version": en["version"],
                "fields": { "blocks": blocks },
            }),
        )
        .await
        .expect("ada appends a block to About us")
}

/// `leaf.about` of the UX fixture.
fn about() -> LeafId {
    serde_json::from_value(json!(id("leaf.about"))).expect("an id")
}

#[laravel::test]
async fn ac_follow_25_a_save_in_the_ux_fixture_with_following_reaches_the_dutch_draft() {
    let app = ux_following().await;
    let live_before = get_live(&app, "leaf.about", "demo-nl").await;
    let nl_before = read(&app, "ada", about(), "demo-nl").await;

    append_to_about(&app).await;

    let nl = read(&app, "ada", about(), "demo-nl").await;
    let blocks = nl["fields"]["blocks"].as_array().expect("blocks");
    assert_eq!(blocks.len(), 6, "{nl:#}");
    assert_eq!(blocks[5]["_uid"], appended_uid());
    assert_eq!(
        nl["version"],
        nl_before["version"].as_u64().expect("a version") + 1
    );
    assert_eq!(nl["status"], "changed");
    let list = app
        .as_user("ada")
        .read_json(
            "revision_list",
            json!({ "leaf": about(), "site": "demo-nl" }),
        )
        .await
        .expect("ada lists the revisions")["items"]
        .as_array()
        .expect("items")
        .clone();
    assert_eq!(list.len(), 4, "{list:#?}");
    assert_eq!(list[0]["event"], "updated");
    assert_eq!(list[0]["detail"], json!({ "synced_from": "demo-en" }));
    assert_eq!(list[0]["actor"]["user"], id("user.ada"));
    assert_eq!(list[0]["is_draft"], true);
    let live_after = get_live(&app, "leaf.about", "demo-nl").await;
    assert_eq!(live_after["fields"], live_before["fields"]);
}

#[laravel::test]
async fn ac_follow_26_one_write_one_audit_entry_one_event_and_no_sync_skipped() {
    let app = ux_following().await;
    let saved = append_to_about(&app).await;

    let writes = app.write_log();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].action, "UpdateLeaf");
    assert_eq!(writes[0].site.as_deref(), Some("demo-en"));
    assert_eq!(audit_count(&app).await, 11);
    let newest = newest_entry(&app).await;
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(newest["site"], "demo-en", "{newest:#}");
    assert_eq!(newest["details"]["synced_sites"], json!(["demo-nl"]));
    assert!(
        newest["details"].get("sync_skipped").is_none(),
        "{newest:#}"
    );
    let events = events_named(&app, "LeafUpdated");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["synced_sites"], json!(["demo-nl"]));
    assert!(saved.get("sync_skipped").is_none(), "{saved:#}");
}

#[laravel::test]
async fn ac_follow_27_without_following_the_dutch_draft_stays() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl_before = read(&app, "ada", about(), "demo-nl").await;

    let saved = append_to_about(&app).await;

    assert_eq!(saved["synced_sites"], json!([]), "{saved:#}");
    let nl = read(&app, "ada", about(), "demo-nl").await;
    assert_eq!(nl["fields"], nl_before["fields"]);
    assert_eq!(nl["version"], nl_before["version"]);
}

#[laravel::test]
async fn ac_follow_28_a_save_that_changes_nothing_writes_no_follower() {
    let (app, base) = base().await;

    let saved = update(&app, base.base, "hq-en", json!({ "intro": "Intro" })).await;

    assert_eq!(version(&app, base.base, "hq-en").await, 2);
    assert_eq!(saved["synced_sites"], json!([]), "{saved:#}");
    for site in ["shop-en", "hq-nl"] {
        assert_eq!(version(&app, base.base, site).await, 1, "{site}");
    }
}

#[laravel::test]
async fn ac_follow_29_a_translator_of_the_followed_site_carries_into_the_followers() {
    let (app, base) = base().await;

    try_update(
        &app,
        "tom",
        base.base,
        "hq-en",
        json!({ "intro": "Intro T" }),
    )
    .await
    .expect("tom saves on hq-en");

    for site in ["shop-en", "hq-nl"] {
        assert_eq!(
            doc(&app, base.base, site).await["fields"]["intro"],
            "Intro T",
            "{site}"
        );
    }
    let newest = &revisions(&app, base.base, "shop-en").await[0];
    assert_eq!(newest["actor"]["name"], "Tom", "{newest:#}");
}

#[laravel::test]
async fn ac_follow_30_an_editor_of_the_follower_meets_the_new_version() {
    let (app, base) = base().await;
    let v = version(&app, base.base, "hq-nl").await;
    update(&app, base.base, "hq-en", json!({ "intro": "Intro 2" })).await;

    let error = app
        .as_user("root")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": base.base, "site": "hq-nl", "base_version": v,
                "fields": { "title": "Basis" },
            }),
        )
        .await
        .expect_err("a stale version");

    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    match error.data {
        ErrorData::StaleVersion {
            current_version, ..
        } => assert_eq!(current_version.get(), v + 1),
        other => panic!("{other:?}"),
    }
}

#[laravel::test]
async fn ac_follow_31_the_sync_never_overwrites_a_followers_own_save() {
    let (app, base) = base().await;
    let root = app.as_user("root");
    for round in 1..=20 {
        warm_pool(&app, 2).await;
        let en = version(&app, base.base, "hq-en").await;
        let nl = version(&app, base.base, "hq-nl").await;
        let (followed, follower) = tokio::join!(
            root.dispatch_json(
                "leaf_update",
                json!({
                    "leaf": base.base, "site": "hq-en", "base_version": en,
                    "fields": { "intro": format!("S{round}") },
                }),
            ),
            root.dispatch_json(
                "leaf_update",
                json!({
                    "leaf": base.base, "site": "hq-nl", "base_version": nl,
                    "fields": { "local_note": format!("L{round}") },
                }),
            )
        );
        assert!(followed.is_ok(), "round {round}: {followed:?}");
        let own_saved = match &follower {
            Ok(_) => true,
            Err(error) if error.kind == ErrorKind::StaleVersion => false,
            Err(error) => panic!("round {round}: {error}"),
        };
        let after = doc(&app, base.base, "hq-nl").await;
        assert_eq!(
            after["fields"]["intro"],
            format!("S{round}"),
            "round {round}"
        );
        if own_saved {
            assert_eq!(
                after["fields"]["local_note"],
                format!("L{round}"),
                "round {round}"
            );
        }
    }
}

/// Dispatches `action` as `root` from another task while a transaction holds the draft lock of
/// `leaf` (`Tx::lock_drafts`) and has written its working draft on `hq-nl` with `intro` "Synced",
/// as the sync of a save on `hq-en` does; then commits. `input` gets the version that write makes:
/// an action that reads the draft only after the lock accepts it, one that read the draft before
/// would refuse it as stale at once. Returns that version, whether the action was still pending
/// after 300 ms, and its result.
async fn behind_the_draft_lock(
    app: &TestApp,
    leaf: LeafId,
    action: &'static str,
    input: impl FnOnce(u64) -> Value,
) -> (u64, bool, Result<Value, Error>) {
    let storage = app.storage();
    let mut draft = storage
        .load(leaf, "hq-nl", Variant::Draft)
        .await
        .expect("load reads")
        .expect("a working draft on hq-nl")
        .document;
    draft.fields.insert("intro".to_owned(), json!("Synced"));
    warm_pool(app, 2).await;

    let mut tx = storage.begin().await.expect("a transaction");
    tx.lock_drafts(leaf).await.expect("the lock");
    let synced = tx
        .write_draft(
            leaf,
            "hq-nl",
            DraftWrite {
                expected: None,
                document: draft,
                stamp: lab::stamp(),
            },
        )
        .await
        .expect("the synced draft is written")
        .get();
    let dispatched = {
        let app = app.clone();
        let input = input(synced);
        tokio::spawn(async move { app.as_user("root").dispatch_json(action, input).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let pending = !dispatched.is_finished();
    tx.commit().await.expect("committed");
    let result = dispatched.await.expect("the task ran");
    (synced, pending, result)
}

#[laravel::test]
async fn ac_follow_31_a_followers_save_waits_for_the_draft_lock() {
    oxleaf::testing::skip_unless_db!(Db::Postgres);
    let (app, base) = base().await;
    let leaf = base.base;

    let (synced, pending, saved) = behind_the_draft_lock(&app, leaf, "leaf_update", |v| {
        json!({
            "leaf": leaf, "site": "hq-nl", "base_version": v,
            "fields": { "local_note": "Own" },
        })
    })
    .await;

    assert!(pending, "the save finished while the draft lock was held");
    saved.expect("the save succeeds after the commit");
    let after = doc(&app, leaf, "hq-nl").await;
    assert_eq!(after["version"], synced + 1, "{after:#}");
    assert_eq!(after["fields"]["intro"], "Synced", "{after:#}");
    assert_eq!(after["fields"]["local_note"], "Own", "{after:#}");
}

#[laravel::test]
async fn ac_follow_31_a_followers_restore_waits_for_the_draft_lock() {
    oxleaf::testing::skip_unless_db!(Db::Postgres);
    let (app, base) = base().await;
    let leaf = base.base;

    let (synced, pending, restored) = behind_the_draft_lock(
        &app,
        leaf,
        "revision_restore",
        |v| json!({ "leaf": leaf, "site": "hq-nl", "base_version": v, "revision": 1 }),
    )
    .await;

    assert!(
        pending,
        "the restore finished while the draft lock was held"
    );
    restored.expect("the restore succeeds after the commit");
    let after = doc(&app, leaf, "hq-nl").await;
    assert_eq!(after["version"], synced + 1, "{after:#}");
    assert_eq!(after["fields"]["intro"], "Intro", "{after:#}");
    assert_eq!(revisions(&app, leaf, "hq-nl").await[0]["event"], "restored");
}

#[laravel::test]
async fn ac_follow_31_a_followers_translation_waits_for_the_draft_lock() {
    oxleaf::testing::skip_unless_db!(Db::Postgres);
    let (app, base) = base().await;
    let leaf = base.base;
    update(&app, leaf, "hq-de", json!({ "intro": "Einleitung" })).await;

    let (synced, pending, translated) = behind_the_draft_lock(&app, leaf, "leaf_translate", |v| {
        json!({
            "leaf": leaf, "site": "hq-nl", "source": "hq-de", "mode": "replace",
            "base_version": v,
        })
    })
    .await;

    assert!(
        pending,
        "the translation finished while the draft lock was held"
    );
    translated.expect("the translation succeeds after the commit");
    let after = doc(&app, leaf, "hq-nl").await;
    assert_eq!(after["version"], synced + 1, "{after:#}");
    assert_eq!(after["fields"]["intro"], "Einleitung", "{after:#}");
}

#[laravel::test]
async fn ac_follow_32_thirty_one_followers_in_one_action() {
    let (app, wide) = wide().await;
    let audit_before = audit_total(&app).await;
    let writes_before = app.write_log().len();

    let saved = update(&app, wide.note, "wide-00", json!({ "text": "B" })).await;

    let expected: Vec<String> = (1..32).map(|n| format!("wide-{n:02}")).collect();
    assert_eq!(saved["synced_sites"], json!(expected));
    for site in &expected {
        let follower = doc(&app, wide.note, site).await;
        assert_eq!(follower["fields"]["text"], "B", "{site}");
        assert_eq!(follower["version"], 2, "{site}");
    }
    assert_eq!(audit_total(&app).await, audit_before + 1);
    assert_eq!(app.write_log().len(), writes_before + 1);
}

#[laravel::test]
async fn ac_follow_33_each_follower_costs_at_most_ten_statements() {
    let (app, wide) = wide().await;
    let storage = app.storage();
    let v_solo = version(&app, wide.solo, "wide-00").await;
    let v_note = version(&app, wide.note, "wide-00").await;
    let root = app.as_user("root");

    let before = storage.statements_executed();
    root.dispatch_json(
        "leaf_update",
        json!({ "leaf": wide.solo, "site": "wide-00", "base_version": v_solo, "fields": { "text": "B" } }),
    )
    .await
    .expect("root saves wide.solo");
    let solo = storage.statements_executed() - before;
    let before = storage.statements_executed();
    root.dispatch_json(
        "leaf_update",
        json!({ "leaf": wide.note, "site": "wide-00", "base_version": v_note, "fields": { "text": "B" } }),
    )
    .await
    .expect("root saves wide.note");
    let note = storage.statements_executed() - before;

    assert!(
        note <= solo + 315,
        "wide.solo took {solo} statements, wide.note {note}: more than 10 per follower plus 5"
    );
}

/// The paths of AC-FOLLOW-34's `untranslated` on `hq-nl`.
fn untranslated_of_base() -> Vec<String> {
    vec![
        "title".to_owned(),
        "intro".to_owned(),
        "body".to_owned(),
        format!("blocks.{}.heading", uid("h")),
        format!("blocks.{}.body", uid("a")),
        format!("blocks.{}.body", uid("b")),
        format!("blocks.{}.items.{}.body", uid("g"), uid("g1")),
        format!("blocks.{}.items.{}.body", uid("g"), uid("g2")),
        format!("links.{}.label", uid("l1")),
        format!("links.{}.label", uid("l2")),
    ]
}

#[laravel::test]
async fn ac_follow_34_leaf_get_tells_a_follower_which_texts_are_not_translated() {
    let (app, base) = base().await;

    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(
        nl["follows"],
        json!({ "site": "hq-en", "differs": [], "untranslated": untranslated_of_base() }),
        "{:#}",
        nl["follows"]
    );
    let shop = doc(&app, base.base, "shop-en").await;
    assert_eq!(
        shop["follows"],
        json!({ "site": "hq-en", "differs": [], "untranslated": [] })
    );
    for site in ["hq-en", "hq-de"] {
        let other = doc(&app, base.base, site).await;
        assert!(other.get("follows").is_none(), "{site}: {other:#}");
    }
}

#[laravel::test]
async fn ac_follow_35_differs_lists_what_is_no_translation() {
    let (app, base) = base().await;
    let nl_blocks = stored_with(&app, base.base, "hq-nl", "blocks", |list| {
        item(list, "a")["body"] = json!("Alfa");
        item(list, "h")["level"] = json!(2);
    })
    .await;
    update(
        &app,
        base.base,
        "hq-nl",
        json!({ "intro": "Inleiding", "blocks": nl_blocks }),
    )
    .await;
    let shop_blocks = stored_with(&app, base.base, "shop-en", "blocks", |list| {
        item(list, "h")["level"] = json!(3);
    })
    .await;
    update(
        &app,
        base.base,
        "shop-en",
        json!({ "intro": "Shop intro", "blocks": shop_blocks }),
    )
    .await;

    let level = format!("blocks.{}.level", uid("h"));
    let nl = doc(&app, base.base, "hq-nl").await;
    assert_eq!(nl["follows"]["differs"], json!([level]));
    let expected: Vec<String> = untranslated_of_base()
        .into_iter()
        .filter(|path| *path != "intro" && *path != format!("blocks.{}.body", uid("a")))
        .collect();
    assert_eq!(nl["follows"]["untranslated"], json!(expected));
    let shop = doc(&app, base.base, "shop-en").await;
    assert_eq!(shop["follows"]["differs"], json!(["intro", level]));
    assert_eq!(shop["follows"]["untranslated"], json!([]));
    // The public function answers in a transaction what `leaf_get` shows.
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let state = oxleaf::site::follow::follow_state(&mut tx, base.base, "hq-nl")
        .await
        .expect("the follow state")
        .expect("hq-nl follows a site");
    assert_eq!(
        serde_json::to_value(&state).expect("its JSON form"),
        nl["follows"]
    );
}

#[laravel::test]
async fn ac_follow_36_follows_is_null_for_live_without_view_and_without_a_followed_document() {
    let (app, base) = base().await;
    let root = app.as_user("root");
    root.dispatch_json(
        "leaf_publish",
        json!({ "leaf": base.base, "site": "hq-nl", "base_version": 1 }),
    )
    .await
    .expect("root publishes follow.base on hq-nl");
    let created = root
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "shop-en", "content_type": "page", "parent": base.base,
                "fields": { "title": "Solo" },
            }),
        )
        .await
        .expect("root creates Solo on shop-en");
    let solo: LeafId = serde_json::from_value(created["leaf"].clone()).expect("a leaf id");

    let by_vic = read(&app, "vic", base.base, "hq-nl").await;
    let live = root
        .read_json(
            "leaf_get",
            json!({ "leaf": base.base, "site": "hq-nl", "variant": "live" }),
        )
        .await
        .expect("root reads the live version");
    let new_leaf = doc(&app, solo, "shop-en").await;

    for (what, output) in [("vic", by_vic), ("live", live), ("solo", new_leaf)] {
        let object = output.as_object().expect("an object");
        assert!(object.contains_key("follows"), "{what}: {output:#}");
        assert_eq!(output["follows"], Value::Null, "{what}");
    }
}

#[laravel::test]
async fn ac_follow_37_an_agent_reads_which_texts_a_sync_brought_in() {
    let app = ux_following().await;
    let en = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_get",
        json!({ "leaf": about(), "site": "demo-en" }),
    )
    .await;
    let en = structured(&en);
    let mut blocks = en["fields"]["blocks"].as_array().expect("blocks").clone();
    blocks.push(json!({
        "_type": "text", "_uid": appended_uid(), "body": paragraph("Agent paragraph."),
    }));

    let updated = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        json!({
            "leaf": about(), "site": "demo-en", "base_version": en["version"],
            "fields": { "blocks": blocks },
        }),
    )
    .await;
    let nl = call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_get",
        json!({ "leaf": about(), "site": "demo-nl" }),
    )
    .await;

    assert_eq!(result(&updated)["isError"], false, "{:#}", updated.message);
    assert_eq!(result(&nl)["isError"], false, "{:#}", nl.message);
    let nl = structured(&nl);
    let nl_blocks = nl["fields"]["blocks"].as_array().expect("blocks");
    assert_eq!(nl_blocks.len(), 6);
    assert_eq!(nl_blocks[5]["_uid"], appended_uid());
    let body = format!("blocks.{}.body", appended_uid());
    assert!(
        nl["follows"]["untranslated"]
            .as_array()
            .expect("untranslated")
            .contains(&json!(body)),
        "{:#}",
        nl["follows"]
    );
    let newest = newest_entry(&app).await;
    assert_eq!(newest["actor"]["kind"], "token", "{newest:#}");
    assert_eq!(newest["source"], "mcp", "{newest:#}");
    assert_eq!(newest["code"], "updated", "{newest:#}");
    assert_eq!(newest["details"]["synced_sites"], json!(["demo-nl"]));
}

#[laravel::test]
async fn ac_follow_38_the_fixture_with_following_lists_the_words_that_are_the_same() {
    let app = ux_following().await;
    let menu: LeafId = serde_json::from_value(json!(id("leaf.mainMenu"))).expect("an id");

    let menu_nl = read(&app, "ada", menu, "demo-nl").await;
    assert_eq!(
        menu_nl["follows"],
        json!({
            "site": "demo-en",
            "differs": [],
            "untranslated": [
                format!("items.{}.label", id("uid.menuItem1")),
                format!("items.{}.label", id("uid.menuItem4")),
            ],
        }),
        "{:#}",
        menu_nl["follows"]
    );
    let about_nl = read(&app, "ada", about(), "demo-nl").await;
    assert_eq!(
        about_nl["follows"]["untranslated"],
        json!([format!("blocks.{}.author", id("uid.aboutQuote"))]),
        "{:#}",
        about_nl["follows"]
    );

    let plain = TestApp::fixture(Fixture::Ux).await;
    let menu_plain = read(&plain, "ada", menu, "demo-nl").await;
    assert!(menu_plain.get("follows").is_none(), "{menu_plain:#}");
}

#[laravel::test]
async fn ac_follow_39_a_run_of_syncs_shares_one_revision_on_a_follower() {
    let (app, base) = base().await;

    for intro in ["A", "B", "C"] {
        update(&app, base.base, "hq-en", json!({ "intro": intro })).await;
    }

    assert_eq!(version(&app, base.base, "shop-en").await, 4);
    let list = revisions(&app, base.base, "shop-en").await;
    assert_eq!(list.len(), 2, "{list:#?}");
    assert_eq!(list[0]["number"], 2);
    assert_eq!(list[0]["event"], "updated");
    assert_eq!(list[0]["detail"], json!({ "synced_from": "hq-en" }));
    assert_eq!(list[0]["is_draft"], true);
    assert_eq!(
        revision(&app, base.base, "shop-en", 2).await["fields"]["intro"],
        "C"
    );
    assert_eq!(revisions(&app, base.base, "hq-en").await.len(), 4);
}

#[laravel::test]
async fn ac_follow_40_a_publish_ends_the_shared_revision() {
    let (app, base) = base().await;
    update(&app, base.base, "hq-en", json!({ "intro": "A" })).await;
    let v = version(&app, base.base, "shop-en").await;
    app.as_user("root")
        .dispatch_json(
            "leaf_publish",
            json!({ "leaf": base.base, "site": "shop-en", "base_version": v }),
        )
        .await
        .expect("root publishes on shop-en");

    update(&app, base.base, "hq-en", json!({ "intro": "B" })).await;

    let list = revisions(&app, base.base, "shop-en").await;
    let events: Vec<&Value> = list.iter().map(|revision| &revision["event"]).collect();
    assert_eq!(
        events,
        [
            &json!("updated"),
            &json!("published"),
            &json!("updated"),
            &json!("copied")
        ],
        "{list:#?}"
    );
    assert_eq!(
        revision(&app, base.base, "shop-en", 2).await["fields"]["intro"],
        "A"
    );
    let live = app
        .as_user("root")
        .read_json(
            "leaf_get",
            json!({ "leaf": base.base, "site": "shop-en", "variant": "live" }),
        )
        .await
        .expect("root reads the live version");
    assert_eq!(live["fields"]["intro"], "A");
}

#[laravel::test]
async fn ac_follow_41_another_actor_starts_another_revision() {
    let (app, base) = base().await;
    update(&app, base.base, "hq-en", json!({ "intro": "A" })).await;

    try_update(&app, "tom", base.base, "hq-en", json!({ "intro": "B" }))
        .await
        .expect("tom saves on hq-en");

    let list = revisions(&app, base.base, "shop-en").await;
    assert_eq!(list.len(), 3, "{list:#?}");
    assert_eq!(list[0]["number"], 3);
    assert_eq!(list[0]["actor"]["name"], "Tom");
    assert_eq!(list[1]["number"], 2);
    assert_eq!(list[1]["actor"]["name"], "Root");
    assert_eq!(
        revision(&app, base.base, "shop-en", 2).await["fields"]["intro"],
        "A"
    );
}

/// The stored working draft of a leaf on a site, unknown keys included.
async fn stored_draft(app: &TestApp, leaf: LeafId, site: &str) -> Value {
    let draft = app
        .storage()
        .load(leaf, site, Variant::Draft)
        .await
        .expect("load reads")
        .unwrap_or_else(|| panic!("{leaf} has no working draft on {site}"));
    json!({ "fields": draft.document.fields })
}

#[laravel::test]
async fn ac_follow_42_keys_and_blocks_the_schema_no_longer_has_do_not_stop_a_follower() {
    let (app, base) = base().await;
    let storage = app.storage();
    let mut draft = storage
        .load(base.base, "hq-nl", Variant::Draft)
        .await
        .expect("load reads")
        .expect("a working draft on hq-nl")
        .document;
    draft.fields.insert("retired".to_owned(), json!("Old"));
    let blocks = draft
        .fields
        .get_mut("blocks")
        .and_then(Value::as_array_mut)
        .expect("blocks");
    item(blocks, "a")["retired"] = json!("Old a");
    blocks.push(json!({ "_type": "quote", "_uid": uid("y"), "text": "Old quote" }));
    draft
        .fields
        .get_mut("own_blocks")
        .and_then(Value::as_array_mut)
        .expect("own_blocks")
        .push(json!({ "_type": "quote", "_uid": uid("o2"), "text": "Old quote" }));
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        base.base,
        "hq-nl",
        DraftWrite {
            expected: None,
            document: draft,
            stamp: lab::stamp(),
        },
    )
    .await
    .expect("the stored draft is written");
    tx.commit().await.expect("committed");
    let blocks = stored_with(&app, base.base, "hq-en", "blocks", |list| {
        item(list, "a")["body"] = json!("Alpha 2");
        list.push(text_block("n", "New", ""));
    })
    .await;

    let saved = update(&app, base.base, "hq-en", json!({ "blocks": blocks })).await;

    assert_eq!(
        saved["synced_sites"],
        json!(["shop-en", "hq-nl"]),
        "{saved:#}"
    );
    assert!(saved.get("sync_skipped").is_none(), "{saved:#}");
    let nl = stored_draft(&app, base.base, "hq-nl").await;
    assert_eq!(block(&nl, "a")["body"], "Alpha 2");
    assert_eq!(block(&nl, "a")["retired"], "Old a");
    assert_eq!(block(&nl, "n")["body"], "New");
    assert_eq!(
        names(&nl["fields"]["blocks"]),
        ["h", "a", "b", "g", "n"],
        "the block of a removed type goes, as with a save of blocks on hq-nl"
    );
    assert_eq!(
        names(&nl["fields"]["own_blocks"]),
        ["o1", "o2"],
        "a field the sync does not write keeps its stored value"
    );
    assert_eq!(nl["fields"]["retired"], "Old");
}

// The merge on its own, as a pure function: the cases of the actions above on the documents of
// `Follow`, without storage.

/// The description of `Follow`, and `Follow/base`'s `page` document in its read form.
async fn merge_inputs() -> (std::sync::Arc<SchemaDescription>, Fields) {
    let app = follow::builder().build().await;
    let schema = app.resolve::<SchemaDescription>();
    let fields: Fields = serde_json::from_value(base_fields()).expect("fields");
    let fields = schema.read("page", &fields).expect("a read form");
    (schema, fields)
}

/// `base` with the blocks changed by `change`.
fn blocks_changed(base: &Fields, change: impl FnOnce(&mut Vec<Value>)) -> Fields {
    let mut changed = base.clone();
    let blocks = changed
        .get_mut("blocks")
        .and_then(Value::as_array_mut)
        .expect("blocks");
    change(blocks);
    changed
}

#[laravel::test]
async fn the_merge_of_an_unchanged_save_is_the_followers_document() {
    let (schema, base) = merge_inputs().await;
    let theirs = blocks_changed(&base, |list| {
        list.reverse();
        item(list, "a")["body"] = json!("Alfa");
    });

    let merged = merge(&schema, "page", &base, &base, &theirs);

    assert_eq!(merged, theirs);
}

#[laravel::test]
async fn the_merge_carries_values_inserts_removes_and_reorders() {
    let (schema, base) = merge_inputs().await;
    let theirs = blocks_changed(&base, |list| {
        item(list, "a")["body"] = json!("Alfa");
        let after = at(list, "a") + 1;
        list.insert(after, text_block("x", "Eigen", ""));
    });
    let ours = blocks_changed(&base, |list| {
        item(list, "a")["body"] = json!("Alpha 2");
        item(list, "h")["heading"] = json!("Welcome 2");
        let index = at(list, "b");
        list.remove(index);
        list.push(text_block("n", "New", "n-new"));
        list.reverse();
    });

    let merged = merge(&schema, "page", &base, &ours, &theirs);

    let blocks = Value::Array(merged["blocks"].as_array().expect("blocks").clone());
    // `ours` is n, g, a, h: the held items take that order, `x` stays after `a`, and `n` goes to
    // the start, before the first item it has no predecessor for.
    assert_eq!(names(&blocks), ["n", "g", "a", "x", "h"]);
    let document = json!({ "fields": merged });
    assert_eq!(block(&document, "a")["body"], "Alfa");
    assert_eq!(block(&document, "h")["heading"], "Welcome 2");
    assert_eq!(block(&document, "n")["note"], "n-new");
}

#[laravel::test]
async fn the_comparison_ignores_shared_fields_and_fields_that_do_not_follow() {
    let (schema, base) = merge_inputs().await;
    let mut own = blocks_changed(&base, |list| {
        item(list, "a")["note"] = json!("other note");
    });
    own.insert("code".to_owned(), json!("C-9"));
    own.insert("local_note".to_owned(), json!("Other"));
    own.insert("intro".to_owned(), json!("Inleiding"));

    let (differs, untranslated) = compare(&schema, "page", &base, &own, false);
    assert_eq!(
        differs.iter().map(|path| path.as_str()).collect::<Vec<_>>(),
        ["intro"]
    );
    assert!(untranslated.is_empty());

    let (differs, untranslated) = compare(&schema, "page", &base, &own, true);
    assert!(differs.is_empty(), "{differs:?}");
    assert!(
        !untranslated.iter().any(|path| path.as_str() == "intro"),
        "{untranslated:?}"
    );
}
