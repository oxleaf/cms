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
async fn asset_usages_carry_the_schema_paths_the_admin_labels_them_by() {
    let app = ux().await;
    let leaf = |name: &str| app.id(name).to_string();

    let answer = usages(&app, "ada", &leaf("asset.heroMountains")).await;

    // Through a block, a plain field, and ten blocks of one type: one schema path each, so the
    // admin needs no document to label a usage.
    let schema_paths = |name: &str| {
        let item = items(&answer)
            .iter()
            .find(|item| item["leaf"] == leaf(name) && item["site"] == "demo-en")
            .unwrap_or_else(|| panic!("{name} on demo-en: {answer:#}"));
        item["schema_paths"].clone()
    };
    assert_eq!(schema_paths("leaf.about"), json!(["blocks.hero.image"]));
    assert_eq!(schema_paths("leaf.helloOxleaf"), json!(["hero_image"]));
    assert_eq!(schema_paths("leaf.longPage"), json!(["blocks.image.image"]));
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

/// The setup of AC-AUSE-06: an `AssetLab` app in which `uma` uploaded `quad.png`, created the `doc`
/// "One" on `lab-en` with `image` set to it, published it and then saved the working draft with
/// `image` empty. Returns the app, the asset and the leaf.
async fn live_only() -> (TestApp, String, String) {
    let app = asset_lab::builder().build().await;
    let uma = app.as_user("uma");
    let uploaded = crate::assets_support::uploads(&app, &uma, "quad.png", "")
        .await
        .expect("uma uploads quad.png");
    let asset = uploaded.id().to_owned();
    let created = uma
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "lab-en",
                "content_type": "doc",
                "fields": { "title": "One", "image": asset },
            }),
        )
        .await
        .expect("uma creates One");
    let leaf = created["leaf"].as_str().expect("a leaf").to_owned();
    let published = uma
        .dispatch_json(
            "leaf_publish",
            json!({ "leaf": leaf, "site": "lab-en", "base_version": created["version"] }),
        )
        .await
        .expect("uma publishes One");
    uma.dispatch_json(
        "leaf_update",
        json!({
            "leaf": leaf,
            "site": "lab-en",
            "base_version": published["version"],
            "fields": { "image": null },
        }),
    )
    .await
    .expect("uma empties the image");
    (app, asset, leaf)
}

#[laravel::test]
async fn ac_ause_06_a_reference_in_the_live_version_blocks_a_delete() {
    let (app, asset, _) = live_only().await;

    let answer = usages(&app, "uma", &asset).await;
    let error = crate::bin::asset_delete(&app.as_user("uma"), &asset)
        .await
        .expect_err("the live version uses it");

    assert_eq!(answer["total"], 1, "{answer:#}");
    let only = &items(&answer)[0];
    assert_eq!(only["in_draft"], false);
    assert_eq!(only["in_live"], true);
    assert_eq!(error.kind, ErrorKind::InUse, "{error}");
}

#[laravel::test]
async fn ac_ause_07_once_the_live_version_drops_it_the_asset_can_be_deleted() {
    let (app, asset, leaf) = live_only().await;
    let uma = app.as_user("uma");
    let version = uma
        .read_json("leaf_get", json!({ "leaf": leaf, "site": "lab-en" }))
        .await
        .expect("One")["version"]
        .clone();

    uma.dispatch_json(
        "leaf_publish",
        json!({ "leaf": leaf, "site": "lab-en", "base_version": version }),
    )
    .await
    .expect("uma publishes One again");
    crate::bin::asset_delete(&uma, &asset)
        .await
        .expect("nothing uses it any more");
}

#[laravel::test]
async fn ac_ause_09_a_used_asset_cannot_be_deleted() {
    let app = ux().await;
    let hero = app.id("asset.heroMountains").to_string();
    let version = crate::bin::asset_get(&app, &hero).await.expect("hero")["version"].clone();

    let error = crate::bin::asset_delete(&app.as_user("ada"), &hero)
        .await
        .expect_err("used in five places");

    assert_eq!(error.kind, ErrorKind::InUse, "{error}");
    let oxleaf::action::ErrorData::InUse { usages, total } = &error.data else {
        panic!("not in use: {error:?}");
    };
    assert_eq!(*total, 5);
    assert_eq!(usages.len(), 5, "{usages:#?}");
    assert_eq!(
        crate::bin::asset_get(&app, &hero).await.expect("hero")["version"],
        version
    );
    assert_eq!(crate::publish::audit_count(&app).await, 10);
}

#[laravel::test]
async fn ac_ause_10_a_reference_from_a_trashed_leaf_is_no_usage() {
    let app = ux().await;
    let banner = app.id("asset.oldBanner").to_string();
    let paula = app.as_user("paula");
    crate::bin::asset_restore(&paula, &banner)
        .await
        .expect("restored");

    let answer = usages(&app, "paula", &banner).await;
    crate::bin::asset_delete(&paula, &banner)
        .await
        .expect("only a trashed leaf refers to it");

    assert_eq!(answer["total"], 0, "{answer:#}");
}

#[laravel::test]
async fn ac_ause_11_a_restored_leaf_uses_the_asset_again() {
    let app = ux().await;
    let banner = app.id("asset.oldBanner").to_string();
    let paula = app.as_user("paula");
    crate::bin::asset_restore(&paula, &banner)
        .await
        .expect("the banner is back");
    crate::bin::restore_as(&app, "paula", "leaf.oldPromo")
        .await
        .expect("the old promo is back");

    let error = crate::bin::asset_delete(&paula, &banner)
        .await
        .expect_err("the old promo uses it");

    let oxleaf::action::ErrorData::InUse { usages, total } = &error.data else {
        panic!("not in use: {error:?}");
    };
    assert_eq!(*total, 1);
    assert_eq!(usages.len(), 1, "{usages:#?}");
    assert_eq!(usages[0]["leaf"], app.id("leaf.oldPromo").to_string());
    assert_eq!(usages[0]["site"], "demo-en");
}

#[laravel::test]
async fn ac_ause_12_the_delete_command_exits_6_for_a_used_asset() {
    let app = ux().await;
    let hero = app.id("asset.heroMountains").to_string();

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:asset:delete",
            "--as",
            "ada@oxleaf.test",
            "--asset",
            &hero,
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 6, "{output:?}");
    let error = crate::cli::one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "in_use", "{error:#}");
    assert!(crate::bin::asset_get(&app, &hero).await.is_ok());
}

#[laravel::test]
async fn ac_ause_13_the_delete_tool_answers_in_use_for_a_used_asset() {
    let app = ux().await;
    let created = app
        .as_user("ada")
        .dispatch_json(
            "token_create",
            json!({ "name": "Asset bot", "scopes": { "demo-en": ["view", "edit", "delete"] } }),
        )
        .await
        .expect("ada creates the token");
    let secret = created["secret"].as_str().expect("a secret").to_owned();
    let hero = app.id("asset.heroMountains").to_string();

    let answer =
        crate::mcp::call_tool(&app, &secret, "asset_delete", json!({ "asset": hero })).await;

    let error = crate::mcp::tool_error(&answer);
    assert_eq!(error["kind"], "in_use", "{:#}", answer.message);
    assert!(crate::bin::asset_get(&app, &hero).await.is_ok());
}
