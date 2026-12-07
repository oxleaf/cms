//! AUSE: where an asset is used, from the relation index.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use oxleaf::ErrorKind;
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::schemas::asset_lab;

async fn ux() -> TestApp {
    TestApp::fixture(Fixture::Ux).await
}

/// `asset_usages` as `user` that must succeed.
async fn usages(app: &TestApp, user: &str, asset: &str) -> Value {
    app.as_user(user)
        .read_json("asset_usages", json!({ "asset": asset }))
        .await
        .unwrap_or_else(|error| panic!("asset_usages as {user}: {error}"))
}

/// The items of an `asset_usages` answer.
fn items(answer: &Value) -> &Vec<Value> {
    answer["items"].as_array().expect("items")
}

/// An `AssetLab` app in which `uma` uploaded `quad.png` and created the `doc` leaf with this title
/// and these fields on `lab-en` (not published), and the asset's identifier.
async fn lab_doc(title: &str, fields: impl FnOnce(&str) -> Value) -> (TestApp, String) {
    let app = asset_lab::builder().build().await;
    let uma = app.as_user("uma");
    let uploaded = crate::assets_support::uploads(&app, &uma, "quad.png", "")
        .await
        .expect("uma uploads quad.png");
    let asset = uploaded.id().to_owned();
    let mut document = fields(&asset);
    document["title"] = Value::from(title);
    uma.dispatch_json(
        "leaf_create",
        json!({ "site": "lab-en", "content_type": "doc", "fields": document }),
    )
    .await
    .expect("uma creates the leaf");
    (app, asset)
}

#[laravel::test]
async fn ac_ause_01_the_hero_image_is_used_on_five_leaf_sites_in_order() {
    let app = ux().await;

    let answer = usages(&app, "ada", &app.id("asset.heroMountains").to_string()).await;

    assert_eq!(answer["total"], 5, "{answer:#}");
    assert_eq!(answer["hidden"], 0);
    let found: Vec<(String, &str, &str)> = items(&answer)
        .iter()
        .map(|item| {
            (
                item["leaf"].as_str().expect("a leaf").to_owned(),
                item["site"].as_str().expect("a site"),
                item["title"].as_str().expect("a title"),
            )
        })
        .collect();
    let leaf = |name: &str| app.id(name).to_string();
    assert_eq!(
        found,
        [
            (leaf("leaf.about"), "demo-en", "About us"),
            (leaf("leaf.about"), "demo-nl", "Over ons"),
            (leaf("leaf.helloOxleaf"), "demo-en", "Hello Oxleaf"),
            (leaf("leaf.helloOxleaf"), "demo-nl", "Hallo Oxleaf"),
            (leaf("leaf.longPage"), "demo-en", "Long page"),
        ]
    );
}

#[laravel::test]
async fn ac_ause_02_field_paths_per_usage_and_both_variants() {
    let app = ux().await;
    let about = app.id("leaf.about").to_string();
    let long_page = app.id("leaf.longPage").to_string();

    let answer = usages(&app, "ada", &app.id("asset.heroMountains").to_string()).await;

    let item = |leaf: &str| {
        items(&answer)
            .iter()
            .find(|item| item["leaf"] == leaf && item["site"] == "demo-en")
            .unwrap_or_else(|| panic!("{leaf} on demo-en: {answer:#}"))
    };
    let long_paths = item(&long_page)["field_paths"]
        .as_array()
        .expect("field_paths");
    assert_eq!(long_paths.len(), 10, "{answer:#}");
    let mut sorted = long_paths.clone();
    sorted.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    sorted.dedup();
    assert_eq!(&sorted, long_paths, "sorted and without duplicates");
    assert_eq!(
        item(&about)["field_paths"]
            .as_array()
            .expect("field_paths")
            .len(),
        1
    );
    for item in items(&answer) {
        assert_eq!(item["in_draft"], true, "{item:#}");
        assert_eq!(item["in_live"], true, "{item:#}");
    }
}

#[laravel::test]
async fn ac_ause_03_an_unused_asset_has_no_usage() {
    let app = ux().await;

    let answer = usages(&app, "ada", &app.id("asset.office").to_string()).await;

    assert_eq!(answer["total"], 0, "{answer:#}");
    assert_eq!(answer["hidden"], 0);
    assert!(items(&answer).is_empty());
}

#[laravel::test]
async fn ac_ause_04_usages_bob_may_not_view_are_hidden() {
    let app = ux().await;

    let answer = usages(&app, "bob", &app.id("asset.heroMountains").to_string()).await;

    assert_eq!(answer["total"], 5, "{answer:#}");
    assert_eq!(answer["hidden"], 5);
    assert!(items(&answer).is_empty());
}

#[laravel::test]
async fn ac_ause_05_a_reference_in_a_working_draft_only_is_in_draft() {
    let (app, asset) = lab_doc("One", |asset| json!({ "image": asset })).await;

    let answer = usages(&app, "uma", &asset).await;

    assert_eq!(answer["total"], 1, "{answer:#}");
    let only = &items(&answer)[0];
    assert_eq!(only["site"], "lab-en");
    assert_eq!(only["title"], "One");
    assert_eq!(only["in_draft"], true);
    assert_eq!(only["in_live"], false);
}

#[laravel::test]
async fn ac_ause_08_an_image_in_rich_text_is_a_usage_of_the_body() {
    let (app, asset) = lab_doc("Two", |asset| {
        json!({ "body": { "type": "doc", "content": [
            { "type": "image", "attrs": { "asset": asset } }
        ] } })
    })
    .await;

    let answer = usages(&app, "uma", &asset).await;

    assert_eq!(answer["total"], 1, "{answer:#}");
    let paths = items(&answer)[0]["field_paths"]
        .as_array()
        .expect("field_paths");
    assert_eq!(paths.len(), 1, "{answer:#}");
    assert!(
        paths[0]
            .as_str()
            .is_some_and(|path| path.starts_with("body")),
        "{answer:#}"
    );
}

#[laravel::test]
async fn asset_usages_needs_assets_view_and_an_asset_of_the_library() {
    let app = asset_lab::builder().build().await;
    let uploaded = crate::assets_support::uploads(&app, &app.as_user("uma"), "quad.png", "")
        .await
        .expect("uma uploads quad.png");

    let denied = app
        .as_user("vic")
        .read_json("asset_usages", json!({ "asset": uploaded.id() }))
        .await
        .expect_err("vic holds no assets.view");
    let unknown = app
        .as_user("uma")
        .read_json(
            "asset_usages",
            json!({ "asset": "00000000-0000-4000-8000-000000000001" }),
        )
        .await
        .expect_err("unknown");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
}
