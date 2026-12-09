//! AFOLD: the folders of the asset library.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use oxleaf::action::ContentEvent as _;
use oxleaf::testing::{Fixture, TestApp};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

async fn ux() -> TestApp {
    TestApp::fixture(Fixture::Ux).await
}

/// The paths of `ada`'s `folder_list`, in order.
async fn paths(app: &TestApp) -> Vec<String> {
    app.as_user("ada")
        .read_json("folder_list", json!({}))
        .await
        .expect("folder_list")["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["path"].as_str().expect("a path").to_owned())
        .collect()
}

/// `CreateFolder` as `user`.
#[allow(
    clippy::result_large_err,
    reason = "it returns the action's oxleaf::Error"
)]
async fn create(app: &TestApp, user: &str, folder: &str) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json("folder_create", json!({ "folder": folder }))
        .await
}

/// `DeleteFolder` as `user`.
#[allow(
    clippy::result_large_err,
    reason = "it returns the action's oxleaf::Error"
)]
async fn delete(app: &TestApp, user: &str, folder: &str) -> Result<Value, Error> {
    app.as_user(user)
        .dispatch_json("folder_delete", json!({ "folder": folder }))
        .await
}

/// The one problem of a `ValidationFailed` error: its path, its key and its arguments.
fn only_problem(error: &Error) -> (String, String, Value) {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    let json = error.to_json();
    let problems = json["error"]["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{json:#}");
    (
        problems[0]["path"].as_str().expect("a path").to_owned(),
        problems[0]["key"].as_str().expect("a key").to_owned(),
        problems[0]["args"].clone(),
    )
}

/// The newest audit entry, as `ada` reads it.
async fn newest_audit_entry(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada holds audit.view")["items"][0]
        .clone()
}

/// The JSON forms of the emitted events with this name, oldest first.
fn events_named(app: &TestApp, name: &str) -> Vec<Value> {
    app.events()
        .iter()
        .filter(|event| event.name() == name)
        .map(|event| event.to_json())
        .collect()
}

const FIXTURE_FOLDERS: [&str; 4] = ["archive", "documents", "images", "images/team"];

#[laravel::test]
async fn ac_afold_01_folder_list_walks_the_four_folders_depth_first_with_their_counts() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let listing = app
        .as_user("ada")
        .read_json("folder_list", json!({}))
        .await
        .expect("folder_list");

    let items = listing["items"].as_array().expect("items");
    let rows: Vec<(&str, u64, u64)> = items
        .iter()
        .map(|item| {
            (
                item["path"].as_str().expect("a path"),
                item["asset_count"].as_u64().expect("asset_count"),
                item["folder_count"].as_u64().expect("folder_count"),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("archive", 0, 0),
            ("documents", 1, 0),
            ("images", 3, 1),
            ("images/team", 1, 0)
        ],
        "{listing:#}"
    );
    assert_eq!(
        items[3],
        json!({
            "path": "images/team",
            "name": "team",
            "parent": "images",
            "asset_count": 1,
            "folder_count": 0,
        })
    );
}

#[laravel::test]
async fn ac_afold_02_an_empty_folder_is_a_row_of_its_own() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let folders = app
        .database()
        .query(
            "SELECT path FROM oxleaf_asset_folders WHERE path = $1",
            &[json!("archive")],
        )
        .await;
    let assets = app
        .database()
        .query(
            "SELECT id FROM oxleaf_assets WHERE folder = $1",
            &[json!("archive")],
        )
        .await;

    assert_eq!(folders.len(), 1, "{folders:?}");
    assert_eq!(folders[0]["path"], Value::from("archive"));
    assert!(assets.is_empty(), "{assets:?}");
}

#[laravel::test]
async fn ac_afold_03_eddie_creates_a_folder_in_the_root() {
    let app = ux().await;

    let created = create(&app, "eddie", "press")
        .await
        .expect("eddie holds assets.upload");

    assert_eq!(created["folder"]["path"], "press", "{created:#}");
    assert_eq!(created["folder"]["parent"], "");
    assert_eq!(created["folder"]["asset_count"], 0);
    assert!(paths(&app).await.contains(&"press".to_owned()));
    let entry = newest_audit_entry(&app).await;
    assert_eq!(entry["code"], "folder_created", "{entry:#}");
    assert_eq!(entry["target"]["label"], "press");
    let events = events_named(&app, "FolderCreated");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["folder"], "press");
}

#[laravel::test]
async fn ac_afold_04_a_subfolder_sorts_before_its_siblings_by_name() {
    let app = ux().await;

    create(&app, "ada", "images/press")
        .await
        .expect("ada creates images/press");

    let listing = app
        .as_user("ada")
        .read_json("folder_list", json!({}))
        .await
        .expect("folder_list");
    let items = listing["items"].as_array().expect("items");
    let at = items
        .iter()
        .position(|item| item["path"] == "images/press")
        .expect("listed");
    assert_eq!(items[at]["parent"], "images", "{listing:#}");
    assert_eq!(items[at + 1]["path"], "images/team", "{listing:#}");
}

#[laravel::test]
async fn ac_afold_05_a_folder_without_its_parent_is_not_found() {
    let app = ux().await;

    let error = create(&app, "ada", "missing/child")
        .await
        .expect_err("missing has no row");

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    assert_eq!(paths(&app).await.len(), 4);
}

#[laravel::test]
async fn ac_afold_06_a_segment_outside_the_characters_is_an_invalid_name() {
    let app = ux().await;

    for folder in ["bad name", "images/bad.name"] {
        let error = create(&app, "ada", folder).await.expect_err("invalid");

        let (path, key, _) = only_problem(&error);
        assert_eq!(path, "folder", "{folder}");
        assert_eq!(key, "asset.folder.invalidName", "{folder}");
    }
}

#[laravel::test]
async fn ac_afold_07_a_folder_that_exists_without_case_is_refused() {
    let app = ux().await;

    let error = create(&app, "ada", "Images")
        .await
        .expect_err("images exists");

    let (path, key, _) = only_problem(&error);
    assert_eq!(path, "folder");
    assert_eq!(key, "asset.folder.exists");
}

#[laravel::test]
async fn ac_afold_08_folders_nest_eight_levels_deep_at_most() {
    let app = ux().await;
    let mut path = String::new();
    for segment in ["a", "b", "c", "d", "e", "f", "g", "h"] {
        if !path.is_empty() {
            path.push('/');
        }
        path.push_str(segment);
        create(&app, "ada", &path)
            .await
            .unwrap_or_else(|error| panic!("{path}: {error}"));
    }

    let error = create(&app, "ada", "a/b/c/d/e/f/g/h/i")
        .await
        .expect_err("nine levels");

    let (path, key, args) = only_problem(&error);
    assert_eq!(path, "folder");
    assert_eq!(key, "asset.folder.tooDeep");
    assert_eq!(args, json!({ "max": 8 }));
}

#[laravel::test]
async fn ac_afold_09_creating_and_deleting_folders_need_assets_upload() {
    let app = ux().await;

    let created = create(&app, "tess", "press")
        .await
        .expect_err("tess holds no assets.upload");
    let deleted = delete(&app, "tess", "archive")
        .await
        .expect_err("tess holds no assets.upload");

    assert_eq!(created.kind, ErrorKind::PermissionDenied, "{created}");
    assert_eq!(deleted.kind, ErrorKind::PermissionDenied, "{deleted}");
    assert_eq!(paths(&app).await, FIXTURE_FOLDERS);
}

#[laravel::test]
async fn ac_afold_10_folders_never_touch_the_disk() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;

    create(&app, "ada", "press").await.expect("created");
    delete(&app, "ada", "press").await.expect("deleted");

    let operations = app.asset_faults().operations();
    assert!(operations.is_empty(), "{operations:?}");
}

#[laravel::test]
async fn ac_afold_11_eddie_deletes_the_empty_archive() {
    let app = ux().await;

    delete(&app, "eddie", "archive")
        .await
        .expect("archive is empty");

    assert!(!paths(&app).await.contains(&"archive".to_owned()));
    let entry = newest_audit_entry(&app).await;
    assert_eq!(entry["code"], "folder_deleted", "{entry:#}");
    assert_eq!(entry["target"]["label"], "archive");
    let events = events_named(&app, "FolderDeleted");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["folder"], "archive");
}

#[laravel::test]
async fn ac_afold_12_a_folder_with_an_asset_is_not_empty() {
    let app = ux().await;

    let error = delete(&app, "ada", "documents")
        .await
        .expect_err("documents holds price-list.pdf");

    assert_eq!(error.kind, ErrorKind::Conflict, "{error}");
    assert_eq!(error.to_json()["error"]["reason"], "folder_not_empty");
    assert!(paths(&app).await.contains(&"documents".to_owned()));
}

#[laravel::test]
async fn ac_afold_13_a_folder_with_a_subfolder_is_not_empty() {
    let app = ux().await;
    create(&app, "ada", "press").await.expect("press");
    create(&app, "ada", "press/2026").await.expect("press/2026");

    let error = delete(&app, "ada", "press")
        .await
        .expect_err("press holds press/2026");

    assert_eq!(error.kind, ErrorKind::Conflict, "{error}");
    assert_eq!(error.to_json()["error"]["reason"], "folder_not_empty");
}

#[laravel::test]
async fn ac_afold_15_an_unknown_folder_is_not_found_and_the_root_is_invalid_input() {
    let app = ux().await;

    let unknown = delete(&app, "ada", "no-such-folder")
        .await
        .expect_err("no such folder");
    let root = delete(&app, "ada", "").await.expect_err("the root");

    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
    assert_eq!(root.kind, ErrorKind::InvalidInput, "{root}");
}

#[laravel::test]
async fn a_new_folder_keeps_the_spelling_of_its_parent_and_creating_the_root_is_invalid_input() {
    let app = ux().await;

    let created = create(&app, "ada", "IMAGES/Press")
        .await
        .expect("the parent is found without case");
    let root = create(&app, "ada", "").await.expect_err("the root");

    assert_eq!(created["folder"]["path"], "images/Press", "{created:#}");
    assert_eq!(created["folder"]["parent"], "images");
    assert_eq!(created["folder"]["name"], "Press");
    assert_eq!(root.kind, ErrorKind::InvalidInput, "{root}");
}

#[laravel::test]
async fn ac_afold_14_a_trashed_asset_does_not_keep_a_folder_from_being_deleted() {
    let app = ux().await;
    let ada = app.as_user("ada");
    let banner = app.id("asset.unusedBanner").to_string();
    ada.dispatch_json(
        "asset_move",
        json!({ "asset": banner, "folder": "archive" }),
    )
    .await
    .expect("moved");
    crate::bin::asset_delete(&ada, &banner)
        .await
        .expect("deleted");

    delete(&app, "ada", "archive")
        .await
        .expect("only a trashed asset is in it");

    assert!(!paths(&app).await.contains(&"archive".to_owned()));
}
