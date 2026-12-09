//! RELIDX: the relation index, its maintenance and its reads `usages` and `targets`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use std::collections::BTreeSet;

use oxleaf::id::{AssetId, LeafId, UserId};
use oxleaf::query::{Load, QuerySpec, ReadScope};
use oxleaf::storage::{
    DraftWrite, ParentRef, RefTarget, Stamp, StampActor, StampNames, StampSource, StorageRead,
    TargetRow, UsageList, UsageQuery, UsageTarget, Variant,
};
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use serde_json::{Value, json};

use crate::schemas::lab::{self, document, id};

/// The leaf of a symbolic name of the UX fixture.
fn ux_leaf(app: &TestApp, name: &str) -> LeafId {
    LeafId::from_uuid(app.id(name)).expect("a fixture id is never nil")
}

/// The asset of a symbolic name of the UX fixture.
fn ux_asset(app: &TestApp, name: &str) -> AssetId {
    AssetId::from_uuid(app.id(name)).expect("a fixture id is never nil")
}

/// The rows of `oxleaf_relations` of a source on a site and a variant as (ord, field key,
/// target kind, target id), ordered by `ord`.
async fn relation_rows(
    app: &TestApp,
    source: LeafId,
    site: &str,
    variant: &str,
) -> Vec<(i64, Option<String>, String, String)> {
    app.database()
        .query(
            "SELECT ord, field_key, target_kind, target_id FROM oxleaf_relations \
             WHERE source_leaf_id = $1 AND site = $2 AND variant = $3 ORDER BY ord",
            &[json!(source.to_string()), json!(site), json!(variant)],
        )
        .await
        .iter()
        .map(|row| {
            (
                row["ord"].as_i64().expect("ord"),
                row["field_key"].as_str().map(str::to_owned),
                row["target_kind"].as_str().expect("kind").to_owned(),
                row["target_id"].as_str().expect("target").to_owned(),
            )
        })
        .collect()
}

/// (field key, target kind, target id) of rows, sorted: a multiset as a sorted list.
fn multiset(
    rows: &[(i64, Option<String>, String, String)],
) -> Vec<(Option<String>, String, String)> {
    let mut set: Vec<_> = rows
        .iter()
        .map(|(_, key, kind, target)| (key.clone(), kind.clone(), target.clone()))
        .collect();
    set.sort();
    set
}

fn leaf_ref(key: Option<&str>, leaf: &str) -> (Option<String>, String, String) {
    (
        key.map(str::to_owned),
        "leaf".to_owned(),
        id(leaf).to_string(),
    )
}

fn asset_ref(key: Option<&str>, asset: &str) -> (Option<String>, String, String) {
    (
        key.map(str::to_owned),
        "asset".to_owned(),
        lab::asset(asset).to_string(),
    )
}

/// The items of a usage list as (source, site).
fn items(list: &UsageList) -> Vec<(LeafId, String)> {
    list.items
        .iter()
        .map(|usage| (usage.source.id, usage.source.site.clone()))
        .collect()
}

async fn usages(app: &TestApp, target: UsageTarget, limit: Option<u32>) -> UsageList {
    app.storage()
        .usages(&UsageQuery { target, limit })
        .await
        .expect("usages")
}

#[laravel::test]
async fn ac_relidx_01_every_reference_of_a_document_is_a_row_in_document_order() {
    let app = lab::base_app().await;

    let rows = relation_rows(&app, id("lab.a"), "lab-en", "draft").await;

    assert_eq!(
        rows.iter().map(|row| row.0).collect::<Vec<_>>(),
        (0..9).collect::<Vec<_>>()
    );
    let mut expected = vec![
        leaf_ref(Some("owner"), "lab.b"),
        leaf_ref(Some("friends"), "lab.b"),
        leaf_ref(Some("friends"), "lab.c"),
        asset_ref(Some("picture"), "lab.asset1"),
        leaf_ref(Some("more"), "lab.c"),
        leaf_ref(None, "lab.c"),
        leaf_ref(None, "lab.b"),
        asset_ref(None, "lab.asset2"),
        leaf_ref(None, "lab.d"),
    ];
    expected.sort();
    assert_eq!(multiset(&rows), expected);
}

#[laravel::test]
async fn ac_relidx_02_draft_rows_follow_the_working_draft_and_live_rows_the_live_version() {
    let app = lab::base_app().await;

    let draft = relation_rows(&app, id("lab.d"), "lab-en", "draft").await;
    let live = relation_rows(&app, id("lab.d"), "lab-en", "live").await;

    assert_eq!(multiset(&draft), [leaf_ref(Some("friends"), "lab.a")]);
    assert_eq!(multiset(&live), [leaf_ref(Some("owner"), "lab.a")]);
}

#[laravel::test]
async fn ac_relidx_03_an_external_link_is_no_reference() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let settings = ux_leaf(&app, "leaf.settings");

    let rows = app
        .database()
        .query(
            "SELECT ord FROM oxleaf_relations WHERE source_leaf_id = $1 AND site = 'demo-en'",
            &[json!(settings.to_string())],
        )
        .await;

    assert!(rows.is_empty(), "{rows:?}");
    // The settings do hold a link: an external URL.
    let stored = app
        .storage()
        .load(settings, "demo-en", Variant::Draft)
        .await
        .expect("load")
        .expect("the settings");
    assert_eq!(
        stored.document.fields["social_links"][0]["link"]["type"],
        "url"
    );
}

#[laravel::test]
async fn ac_relidx_04_a_new_working_draft_replaces_its_draft_rows_only() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut fields = lab::fields("lab.a", "lab-en");
    let object = fields.as_object_mut().expect("an object");
    object.remove("picture");
    object.remove("friends");

    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        id("lab.a"),
        "lab-en",
        DraftWrite {
            expected: None,
            document: document("alpha", fields),
            stamp: lab::stamp(),
        },
    )
    .await
    .expect("written");
    tx.commit().await.expect("committed");

    let draft = relation_rows(&app, id("lab.a"), "lab-en", "draft").await;
    assert_eq!(draft.len(), 6, "{draft:?}");
    assert!(
        draft
            .iter()
            .all(|(_, key, ..)| !matches!(key.as_deref(), Some("picture" | "friends")))
    );
    assert_eq!(
        draft.iter().map(|row| row.0).collect::<Vec<_>>(),
        (0..6).collect::<Vec<_>>()
    );
    assert_eq!(
        relation_rows(&app, id("lab.a"), "lab-en", "live")
            .await
            .len(),
        9
    );
}

#[laravel::test]
async fn ac_relidx_05_usages_of_an_asset_are_ordered_by_source() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = ux_asset(&app, "asset.heroMountains");

    let list = usages(&app, UsageTarget::Asset(hero), None).await;

    assert_eq!(list.total, 5);
    let expected = [
        ("leaf.about", "demo-en"),
        ("leaf.about", "demo-nl"),
        ("leaf.helloOxleaf", "demo-en"),
        ("leaf.helloOxleaf", "demo-nl"),
        ("leaf.longPage", "demo-en"),
    ]
    .map(|(name, site)| (ux_leaf(&app, name), site.to_owned()));
    assert_eq!(items(&list), expected);
}

#[laravel::test]
async fn ac_relidx_06_a_usage_lists_each_path_once_with_its_variants() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = ux_asset(&app, "asset.heroMountains");

    let list = usages(&app, UsageTarget::Asset(hero), None).await;

    let usage = |name: &str, site: &str| {
        let leaf = ux_leaf(&app, name);
        list.items
            .iter()
            .find(|usage| usage.source.id == leaf && usage.source.site == site)
            .unwrap_or_else(|| panic!("no usage of {name} on {site}"))
    };
    let long_page = usage("leaf.longPage", "demo-en");
    assert_eq!(long_page.paths.len(), 10, "{:?}", long_page.paths);
    let distinct: BTreeSet<&str> = long_page
        .paths
        .iter()
        .map(|path| path.field_path.as_str())
        .collect();
    assert_eq!(distinct.len(), 10);
    for path in &long_page.paths {
        assert!(path.in_draft && path.in_live, "{path:?}");
        assert_eq!(path.target, RefTarget::Asset(hero));
    }
    let hello = usage("leaf.helloOxleaf", "demo-en");
    assert_eq!(hello.paths.len(), 1, "{:?}", hello.paths);
    assert_eq!(hello.paths[0].field_path, "hero_image");
    assert_eq!(hello.paths[0].target, RefTarget::Asset(hero));
}

#[laravel::test]
async fn ac_relidx_07_usages_of_a_subtree_put_data_leaves_first() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let contact = ux_leaf(&app, "leaf.contact");

    let list = usages(&app, UsageTarget::LeafSubtree(contact), None).await;

    assert_eq!(list.total, 4);
    let expected = [
        ("leaf.mainMenu", "demo-en"),
        ("leaf.mainMenu", "demo-nl"),
        ("leaf.about", "demo-en"),
        ("leaf.about", "demo-nl"),
    ]
    .map(|(name, site)| (ux_leaf(&app, name), site.to_owned()));
    assert_eq!(items(&list), expected);
}

#[laravel::test]
async fn ac_relidx_08_references_from_inside_the_subtree_do_not_count() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let news = ux_leaf(&app, "leaf.news");

    let list = usages(&app, UsageTarget::LeafSubtree(news), None).await;

    assert_eq!(list.total, 2);
    let expected = [("leaf.mainMenu", "demo-en"), ("leaf.mainMenu", "demo-nl")]
        .map(|(name, site)| (ux_leaf(&app, name), site.to_owned()));
    assert_eq!(items(&list), expected);
    // helloOxleaf does refer to winterSale, inside the subtree.
    let hello = ux_leaf(&app, "leaf.helloOxleaf");
    let winter = ux_leaf(&app, "leaf.winterSale");
    let targets = app
        .storage()
        .targets(&[hello], "demo-en", Variant::Draft)
        .await
        .expect("targets");
    assert!(targets.contains(&TargetRow {
        source: hello,
        target: RefTarget::Leaf(winter)
    }));
}

#[laravel::test]
async fn ac_relidx_11_paths_say_in_which_variant_they_occur() {
    let app = lab::base_app().await;

    let list = usages(&app, UsageTarget::LeafSubtree(id("lab.a")), None).await;

    assert_eq!(list.total, 1);
    assert_eq!(items(&list), [(id("lab.d"), "lab-en".to_owned())]);
    let paths: BTreeSet<(String, bool, bool)> = list.items[0]
        .paths
        .iter()
        .map(|path| {
            assert_eq!(path.target, RefTarget::Leaf(id("lab.a")));
            (path.field_path.clone(), path.in_draft, path.in_live)
        })
        .collect();
    let expected: BTreeSet<(String, bool, bool)> = [
        ("owner".to_owned(), false, true),
        ("friends".to_owned(), true, false),
    ]
    .into_iter()
    .collect();
    assert_eq!(paths, expected);
    assert_eq!(list.items[0].paths.len(), 2);
}

#[laravel::test]
async fn ac_relidx_12_a_subtree_used_only_from_inside_has_no_usages() {
    let app = lab::base_app().await;

    let list = usages(&app, UsageTarget::LeafSubtree(id("lab.box")), None).await;

    assert_eq!(list.total, 0);
    assert!(list.items.is_empty());
    // The leaves of the subtree are referenced, from inside it.
    let inside = usages(&app, UsageTarget::LeafSubtree(id("lab.b")), None).await;
    assert_eq!(items(&inside), [(id("lab.a"), "lab-en".to_owned())]);
}

#[laravel::test]
async fn ac_relidx_13_the_limit_cuts_the_items_but_not_the_total() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = ux_asset(&app, "asset.heroMountains");

    let list = usages(&app, UsageTarget::Asset(hero), Some(2)).await;

    assert_eq!(list.total, 5);
    let expected = [("leaf.about", "demo-en"), ("leaf.about", "demo-nl")]
        .map(|(name, site)| (ux_leaf(&app, name), site.to_owned()));
    assert_eq!(items(&list), expected);
}

#[laravel::test]
async fn ac_relidx_14_targets_are_read_in_one_statement() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let hello = ux_leaf(&app, "leaf.helloOxleaf");

    let before = storage.statements_executed();
    let targets = storage
        .targets(&[hello], "demo-en", Variant::Live)
        .await
        .expect("targets");
    let statements = storage.statements_executed() - before;

    let found: Vec<RefTarget> = targets.iter().map(|row| row.target).collect();
    let expected = [
        RefTarget::Leaf(ux_leaf(&app, "leaf.catProduct")),
        RefTarget::Leaf(ux_leaf(&app, "leaf.winterSale")),
        RefTarget::Asset(ux_asset(&app, "asset.heroMountains")),
    ];
    assert_eq!(found.len(), 3, "{found:?}");
    for target in expected {
        assert_eq!(
            found.iter().filter(|found| **found == target).count(),
            1,
            "{target:?} once in {found:?}"
        );
    }
    assert!(targets.iter().all(|row| row.source == hello));
    assert_eq!(statements, 1);
}

/// A stamp of `paula` in the admin of the UX fixture.
fn paula() -> Stamp {
    Stamp {
        actor: StampActor::User(UserId::from_uuid(fixture_id("user.paula")).expect("never nil")),
        source: StampSource::Admin,
        at: "2026-12-01T12:00:00Z".parse().expect("a time"),
        names: StampNames {
            user: Some(UserId::from_uuid(fixture_id("user.paula")).expect("never nil")),
            name: Some("Paula Publisher".to_owned()),
            token_name: None,
        },
    }
}

/// Every row of `oxleaf_relations` that points at a target, whole, in a fixed order.
async fn rows_pointing_at(app: &TestApp, target: LeafId) -> Vec<Value> {
    app.database()
        .query(
            "SELECT source_leaf_id, site, variant, ord, field_key, field_path, target_kind, \
             target_id FROM oxleaf_relations WHERE target_id = $1 \
             ORDER BY source_leaf_id, site, variant, ord",
            &[json!(target.to_string())],
        )
        .await
        .into_iter()
        .map(Value::Object)
        .collect()
}

#[laravel::test]
async fn ac_relidx_10_a_trashed_source_stops_counting_and_counts_again_when_restored() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let winter = ux_leaf(&app, "leaf.winterSale");
    let hello = ux_leaf(&app, "leaf.helloOxleaf");

    let before = usages(&app, UsageTarget::LeafSubtree(winter), None).await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(hello, paula()).await.expect("trashed");
    tx.commit().await.expect("committed");
    let trashed = usages(&app, UsageTarget::LeafSubtree(winter), None).await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.restore(hello, paula()).await.expect("restored");
    tx.commit().await.expect("committed");
    let restored = usages(&app, UsageTarget::LeafSubtree(winter), None).await;

    assert_eq!(before.total, 2);
    assert_eq!(
        items(&before),
        [(hello, "demo-en".to_owned()), (hello, "demo-nl".to_owned())]
    );
    assert_eq!(trashed.total, 0);
    assert!(trashed.items.is_empty());
    assert_eq!(restored.total, 2);
    assert_eq!(items(&restored), items(&before));
}

#[laravel::test]
async fn ac_relidx_15_references_to_a_purged_leaf_stay() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let summaries = |ids: Vec<LeafId>| QuerySpec {
        site: Some("lab-en".to_owned()),
        variant: Variant::Draft,
        include_absent: false,
        content_types: None,
        ids: Some(ids),
        tree: None,
        scope: ReadScope::all(),
        filters: Vec::new(),
        statuses: None,
        matching: None,
        order: Vec::new(),
        limit: None,
        offset: 0,
        load: Load::Summaries,
        child_count: false,
        values: Vec::new(),
    };
    let found = storage
        .find(&summaries(vec![id("lab.b")]))
        .await
        .expect("find");
    assert_eq!(found.summaries.len(), 1, "lab.b is read before the purge");
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.b"), lab::stamp()).await.expect("trashed");

    let purged = tx.purge(id("lab.b")).await.expect("purged");
    tx.commit().await.expect("committed");

    assert_eq!(purged, vec![id("lab.b")]);
    let to_b: Vec<_> = relation_rows(&app, id("lab.a"), "lab-en", "draft")
        .await
        .into_iter()
        .filter(|row| row.3 == id("lab.b").to_string())
        .collect();
    assert_eq!(to_b.len(), 3);
    let targets = storage
        .targets(&[id("lab.a")], "lab-en", Variant::Draft)
        .await
        .expect("targets");
    assert!(targets.contains(&TargetRow {
        source: id("lab.a"),
        target: RefTarget::Leaf(id("lab.b"))
    }));
    let found = storage
        .find(&summaries(vec![id("lab.b")]))
        .await
        .expect("find");
    assert!(found.summaries.is_empty());
}

#[laravel::test]
async fn ac_relidx_16_a_move_leaves_the_relation_index_alone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let contact = ux_leaf(&app, "leaf.contact");
    let before_rows = rows_pointing_at(&app, contact).await;
    let before = usages(&app, UsageTarget::LeafSubtree(contact), None).await;
    let mut tx = storage.begin().await.expect("a transaction");

    tx.move_leaf(
        contact,
        ParentRef::Leaf(ux_leaf(&app, "leaf.services")),
        None,
        paula(),
    )
    .await
    .expect("moved");
    tx.commit().await.expect("committed");

    let after = usages(&app, UsageTarget::LeafSubtree(contact), None).await;
    assert_eq!(before.total, 4);
    assert_eq!(after.total, 4);
    assert_eq!(items(&after), items(&before));
    assert!(!before_rows.is_empty());
    assert_eq!(rows_pointing_at(&app, contact).await, before_rows);
    assert_eq!(
        storage
            .head(contact, "demo-en")
            .await
            .expect("head")
            .and_then(|summary| summary.path),
        Some("/services/contact".to_owned())
    );
}

#[laravel::test]
async fn targets_follow_the_sources_order_then_the_lowest_ord_and_leave_the_trash_out() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let targets = storage
        .targets(&[id("lab.d"), id("lab.a")], "lab-en", Variant::Draft)
        .await
        .expect("targets");

    let leaf = |name: &str| RefTarget::Leaf(id(name));
    let asset = |name: &str| RefTarget::Asset(lab::asset(name));
    let expected = [
        (id("lab.d"), leaf("lab.a")),
        // lab.a in document order, each target at its lowest ord: owner lab.b (0), friends
        // lab.c (2), picture (3), the card's image (7) and its rich text link to lab.d (8).
        (id("lab.a"), leaf("lab.b")),
        (id("lab.a"), leaf("lab.c")),
        (id("lab.a"), asset("lab.asset1")),
        (id("lab.a"), asset("lab.asset2")),
        (id("lab.a"), leaf("lab.d")),
    ]
    .map(|(source, target)| TargetRow { source, target });
    assert_eq!(targets, expected);
    assert!(
        storage
            .targets(&[], "lab-en", Variant::Draft)
            .await
            .expect("targets")
            .is_empty()
    );

    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.d"), lab::stamp()).await.expect("trashed");
    let trashed = tx
        .targets(&[id("lab.d")], "lab-en", Variant::Live)
        .await
        .expect("targets");
    assert!(trashed.is_empty(), "{trashed:?}");
    // A source in the trash is no usage either.
    let list = tx
        .usages(&UsageQuery {
            target: UsageTarget::LeafSubtree(id("lab.a")),
            limit: None,
        })
        .await
        .expect("usages");
    assert_eq!(list.total, 0);
    tx.rollback().await.expect("rolled back");
}

#[laravel::test]
async fn usages_of_an_asset_and_a_leaf_without_references_are_empty() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let unused = AssetId::from_uuid(fixture_id("lab.unused")).expect("never nil");
    let before = storage.statements_executed();
    let list = usages(&app, UsageTarget::Asset(unused), None).await;
    assert_eq!((list.total, list.items.len()), (0, 0));
    assert_eq!(storage.statements_executed() - before, 1);

    // lab.asset2 is used only inside the card block of lab.a: once per variant, one path.
    let list = usages(&app, UsageTarget::Asset(lab::asset("lab.asset2")), None).await;
    assert_eq!(items(&list), [(id("lab.a"), "lab-en".to_owned())]);
    let path = &list.items[0].paths;
    assert_eq!(path.len(), 1);
    assert!(path[0].in_draft && path[0].in_live);
    let card = fixture_id("uid.lab.card1");
    assert_eq!(path[0].field_path, format!("blocks.{card}.image"));
    let before = storage.statements_executed();
    usages(&app, UsageTarget::Asset(lab::asset("lab.asset2")), Some(1)).await;
    assert_eq!(storage.statements_executed() - before, 2);
}

#[laravel::test]
async fn a_reference_inside_a_block_or_list_item_has_no_field_key() {
    let app = lab::base_app().await;

    let rows = app
        .database()
        .query(
            "SELECT field_key, field_path FROM oxleaf_relations WHERE source_leaf_id = $1 \
             AND site = 'lab-en' AND variant = 'draft' ORDER BY ord",
            &[json!(id("lab.a").to_string())],
        )
        .await;

    let row1 = fixture_id("uid.lab.row1");
    let card = fixture_id("uid.lab.card1");
    let paths: Vec<(Value, String)> = rows
        .iter()
        .map(|row| {
            (
                row["field_key"].clone(),
                row["field_path"].as_str().expect("path").to_owned(),
            )
        })
        .collect();
    assert_eq!(
        paths,
        [
            (json!("owner"), "owner".to_owned()),
            (json!("friends"), "friends".to_owned()),
            (json!("friends"), "friends".to_owned()),
            (json!("picture"), "picture".to_owned()),
            (json!("more"), "more".to_owned()),
            (Value::Null, format!("rows.{row1}.target")),
            (Value::Null, format!("blocks.{card}.target")),
            (Value::Null, format!("blocks.{card}.image")),
            (Value::Null, format!("blocks.{card}.text")),
        ]
    );
}

#[laravel::test]
async fn ac_relidx_09_a_source_in_the_trash_is_no_usage() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let community = usages(
        &app,
        UsageTarget::LeafSubtree(ux_leaf(&app, "leaf.catCommunity")),
        None,
    )
    .await;
    let banner = usages(
        &app,
        UsageTarget::Asset(ux_asset(&app, "asset.oldBanner")),
        None,
    )
    .await;
    let office = usages(
        &app,
        UsageTarget::Asset(ux_asset(&app, "asset.office")),
        None,
    )
    .await;

    for list in [&community, &banner, &office] {
        assert_eq!(list.total, 0);
        assert!(list.items.is_empty());
    }
}
