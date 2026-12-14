//! AST: the asset primitive, its settings, the asset disk and the reads of the library.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use oxleaf::ErrorKind;
use oxleaf::asset::{AssetKind, AssetStore, FileType};
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::assets_support::bytes_of;
use crate::schemas::asset_lab;

async fn ux() -> TestApp {
    TestApp::fixture(Fixture::Ux).await
}

/// A read as a user that must succeed.
async fn read(app: &TestApp, user: &str, operation: &str, input: Value) -> Value {
    app.as_user(user)
        .read_json(operation, input.clone())
        .await
        .unwrap_or_else(|error| panic!("{operation} {input} as {user}: {error}"))
}

/// The kind of the error of a read that must fail.
async fn refused(app: &TestApp, user: &str, operation: &str, input: Value) -> ErrorKind {
    app.as_user(user)
        .read_json(operation, input.clone())
        .await
        .map(|value| panic!("{operation} {input} as {user} succeeded: {value:#}"))
        .unwrap_or_else(|error| error.kind)
}

/// The filenames of a page of `asset_list`, in order.
fn filenames(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["filename"].as_str().expect("a filename"))
        .collect()
}

/// A registration of a variant of a test schema.
type Registration = fn(&mut oxleaf::Oxleaf);

/// The message of a boot that must fail.
async fn boot_failure(configure: Registration) -> String {
    match asset_lab::with(configure).try_build().await {
        Ok(_) => panic!("the app booted"),
        Err(failure) => failure.message,
    }
}

#[laravel::test]
async fn ac_ast_01_an_asset_id_is_no_leaf() {
    let app = ux().await;
    let hero = app.id("asset.heroMountains");

    let error = app
        .as_user("ada")
        .read_json("leaf_get", json!({ "leaf": hero, "site": "demo-en" }))
        .await
        .expect_err("an asset is no leaf");

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
}

#[laravel::test]
async fn ac_ast_02_bob_on_brand_b_sees_the_whole_library() {
    let app = ux().await;

    let page = read(&app, "bob", "asset_list", json!({})).await;

    assert_eq!(page["total"], 5, "{page:#}");
    let mut names = filenames(&page);
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "ada.jpg",
            "hero-mountains.jpg",
            "office.png",
            "price-list.pdf",
            "unused-banner.webp"
        ]
    );
}

#[laravel::test]
async fn ac_ast_03_asset_get_returns_the_hero_image_with_its_metadata() {
    let app = ux().await;

    let asset = read(
        &app,
        "ada",
        "asset_get",
        json!({ "asset": app.id("asset.heroMountains") }),
    )
    .await;

    assert_eq!(asset["filename"], "hero-mountains.jpg", "{asset:#}");
    assert_eq!(asset["folder"], "images");
    assert_eq!(asset["kind"], "image");
    assert_eq!(asset["file_type"], "jpeg");
    assert_eq!(asset["media_type"], "image/jpeg");
    assert_eq!(asset["width"], 2400);
    assert_eq!(asset["height"], 1600);
    assert_eq!(asset["transformable"], true);
    assert_eq!(asset["focal_point"], json!({ "x": 50, "y": 40 }));
    assert_eq!(asset["credit"], "");
    assert_eq!(
        asset["meta"]["demo-en"]["alt"],
        "Snowy mountains at sunrise"
    );
    assert_eq!(
        asset["meta"]["demo-nl"]["alt"],
        "Besneeuwde bergen bij zonsopgang"
    );
    assert_eq!(
        asset["meta"]["brand-b-en"]["alt"],
        "Snowy mountains at sunrise"
    );
}

#[laravel::test]
async fn ac_ast_04_an_asset_without_alt_text_has_no_meta_row_and_empty_meta() {
    let app = ux().await;
    let office = app.id("asset.office");

    let rows = app
        .database()
        .query(
            "SELECT site FROM oxleaf_asset_meta WHERE asset_id = $1",
            &[json!(office.to_string())],
        )
        .await;
    let asset = read(&app, "ada", "asset_get", json!({ "asset": office })).await;

    assert!(rows.is_empty(), "{rows:?}");
    let meta = asset["meta"].as_object().expect("meta");
    let sites: Vec<&str> = meta.keys().map(String::as_str).collect();
    assert_eq!(sites, ["demo-en", "demo-nl", "brand-b-en"]);
    for site in sites {
        assert_eq!(
            asset["meta"][site],
            json!({ "alt": "", "title": "" }),
            "{site}"
        );
    }
}

#[laravel::test]
async fn ac_ast_06_a_custom_type_with_an_html_extension_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::sites_types_and_roles(ox);
        ox.assets(|assets| {
            assets.allow([FileType::custom(
                "page",
                &["html"],
                "text/html",
                AssetKind::Document,
            )]);
        });
    })
    .await;

    assert!(
        message.contains("extension \"html\" is never allowed"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_ast_07_an_upload_limit_of_0_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.assets(|assets| {
            assets.max_upload_bytes(0);
        });
    })
    .await;

    assert!(
        message.contains("max_upload_bytes is out of range"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_ast_08_two_types_with_one_extension_stop_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::sites_types_and_roles(ox);
        ox.assets(|assets| {
            assets.allow([
                FileType::JPEG,
                FileType::custom("photo", &["jpg"], "image/x-photo", AssetKind::Other),
            ]);
        });
    })
    .await;

    assert!(
        message.contains("extension \"jpg\" is declared twice"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_ast_09_an_app_without_the_asset_disk_does_not_boot() {
    let failure = asset_lab::builder()
        .without_asset_disk()
        .try_build()
        .await
        .map(|_| panic!("the app booted"))
        .unwrap_or_else(|failure| failure);

    assert!(
        failure
            .message
            .contains("storage disk \"oxleaf-assets\" is not configured"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_ast_15_the_type_filter_finds_the_one_document() {
    let app = ux().await;

    let page = read(&app, "ada", "asset_list", json!({ "type": "document" })).await;

    assert_eq!(page["total"], 1, "{page:#}");
    assert_eq!(filenames(&page), ["price-list.pdf"]);
    assert_eq!(page["items"][0]["width"], Value::Null);
    assert_eq!(page["items"][0]["thumbnail_url"], Value::Null);
}

#[laravel::test]
async fn ac_ast_16_a_folder_filter_lists_that_folder_only() {
    let app = ux().await;

    let page = read(
        &app,
        "ada",
        "asset_list",
        json!({ "folder": "images/team" }),
    )
    .await;

    assert_eq!(page["total"], 1, "{page:#}");
    assert_eq!(filenames(&page), ["ada.jpg"]);
}

#[laravel::test]
async fn ac_ast_17_a_folder_filter_leaves_out_the_subfolders() {
    let app = ux().await;

    let page = read(&app, "ada", "asset_list", json!({ "folder": "images" })).await;

    assert_eq!(page["total"], 3, "{page:#}");
    let mut names = filenames(&page);
    names.sort_unstable();
    assert_eq!(
        names,
        ["hero-mountains.jpg", "office.png", "unused-banner.webp"]
    );
}

#[laravel::test]
async fn ac_ast_18_the_root_folder_holds_no_asset() {
    let app = ux().await;

    let page = read(&app, "ada", "asset_list", json!({ "folder": "" })).await;

    assert_eq!(page["total"], 0, "{page:#}");
    assert_eq!(page["items"], json!([]));
}

#[laravel::test]
async fn ac_ast_19_missing_alt_on_demo_nl_lists_the_images_without_dutch_alt_text() {
    let app = ux().await;

    let page = read(
        &app,
        "ada",
        "asset_list",
        json!({ "missing_alt": "demo-nl" }),
    )
    .await;

    let mut names = filenames(&page);
    names.sort_unstable();
    assert_eq!(names, ["ada.jpg", "office.png"], "{page:#}");
    assert_eq!(page["total"], 2);
}

#[laravel::test]
async fn ac_ast_20_q_finds_an_asset_by_its_dutch_alt_text() {
    let app = ux().await;

    let page = read(&app, "ada", "asset_list", json!({ "q": "bergen" })).await;

    assert_eq!(page["total"], 1, "{page:#}");
    assert_eq!(filenames(&page), ["hero-mountains.jpg"]);
}

#[laravel::test]
async fn ac_ast_21_assets_with_one_time_are_ordered_by_filename_and_paged() {
    let app = ux().await;

    let page = read(
        &app,
        "ada",
        "asset_list",
        json!({ "per_page": 2, "page": 2 }),
    )
    .await;

    assert_eq!(page["total"], 5, "{page:#}");
    assert_eq!(filenames(&page), ["office.png", "price-list.pdf"]);
    assert_eq!(page["page"], 2);
    assert_eq!(page["per_page"], 2);
}

#[laravel::test]
async fn ac_ast_24_tess_sees_the_meta_of_her_two_sites_and_edits_the_dutch_one() {
    let app = ux().await;

    let asset = read(
        &app,
        "tess",
        "asset_get",
        json!({ "asset": app.id("asset.teamAda") }),
    )
    .await;

    let sites: Vec<&str> = asset["meta"]
        .as_object()
        .expect("meta")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(sites, ["demo-en", "demo-nl"], "{asset:#}");
    assert_eq!(asset["editable_meta_sites"], json!(["demo-nl"]));
}

#[laravel::test]
async fn ac_ast_27_missing_alt_on_a_site_tess_may_not_view_or_no_site_is_refused() {
    let app = ux().await;

    let hidden = refused(
        &app,
        "tess",
        "asset_list",
        json!({ "missing_alt": "brand-b-en" }),
    )
    .await;
    let unknown = refused(
        &app,
        "ada",
        "asset_list",
        json!({ "missing_alt": "no-such-site" }),
    )
    .await;

    assert_eq!(hidden, ErrorKind::PermissionDenied);
    assert_eq!(unknown, ErrorKind::InvalidInput);
}

#[laravel::test]
async fn ac_ast_28_an_unknown_folder_is_not_found() {
    let app = ux().await;

    let kind = refused(
        &app,
        "ada",
        "asset_list",
        json!({ "folder": "no-such-folder" }),
    )
    .await;

    assert_eq!(kind, ErrorKind::NotFound);
}

#[laravel::test]
async fn ac_ast_78_types_lists_the_assets_of_several_kinds_and_counts_only_those() {
    let app = ux().await;

    let documents = read(
        &app,
        "ada",
        "asset_list",
        json!({ "types": ["document", "video"] }),
    )
    .await;
    let paged = read(
        &app,
        "ada",
        "asset_list",
        json!({ "types": ["image", "document"], "per_page": 2 }),
    )
    .await;
    let empty = refused(&app, "ada", "asset_list", json!({ "types": [] })).await;

    assert_eq!(documents["total"], 1, "{documents:#}");
    assert_eq!(filenames(&documents), ["price-list.pdf"]);
    assert_eq!(paged["total"], 5, "{paged:#}");
    assert_eq!(filenames(&paged).len(), 2);
    assert_eq!(empty, ErrorKind::InvalidInput);
}

#[laravel::test]
async fn ac_ast_74_no_item_is_private_or_signed() {
    let app = ux().await;

    let page = read(&app, "ada", "asset_list", json!({})).await;

    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 5, "{page:#}");
    for item in items {
        for member in ["visibility", "private", "signed_url"] {
            assert!(item.get(member).is_none(), "{member}: {item:#}");
        }
        for member in ["url", "thumbnail_url"] {
            if let Some(url) = item[member].as_str() {
                assert!(!url.contains('?'), "{member}: {url}");
            }
        }
        assert!(item["url"].as_str().is_some_and(|url| !url.is_empty()));
    }
}

#[laravel::test]
async fn ac_ast_76_the_other_rules_of_the_asset_settings_stop_the_boot() {
    let cases: [(Registration, &str); 4] = [
        (
            |ox| {
                asset_lab::sites_types_and_roles(ox);
                ox.assets(|assets| {
                    assets.allow([FileType::custom(
                        "Bad Handle",
                        &["bh"],
                        "application/x-bh",
                        AssetKind::Other,
                    )]);
                });
            },
            "invalid file type handle \"Bad Handle\"",
        ),
        (
            |ox| {
                asset_lab::sites_types_and_roles(ox);
                ox.assets(|assets| {
                    assets.allow([FileType::custom(
                        "jpeg",
                        &["jx"],
                        "image/x-jx",
                        AssetKind::Other,
                    )]);
                });
            },
            "invalid file type handle \"jpeg\"",
        ),
        (
            |ox| {
                asset_lab::sites_types_and_roles(ox);
                ox.assets(|assets| {
                    assets.allow([FileType::custom(
                        "raw",
                        &["raw"],
                        "image/x-raw",
                        AssetKind::Image,
                    )]);
                });
            },
            "custom file type \"raw\" cannot be an image",
        ),
        (
            |ox| {
                asset_lab::sites_types_and_roles(ox);
                ox.assets(|assets| {
                    assets.allow([]);
                });
            },
            "no file types allowed",
        ),
    ];
    for (configure, expected) in cases {
        let message = boot_failure(configure).await;

        assert!(message.starts_with("oxleaf: assets:"), "{message}");
        assert!(message.contains(expected), "{expected}: {message}");
    }
}

#[laravel::test]
async fn ac_ast_05_schema_describe_carries_the_asset_settings_and_the_transforms() {
    let app = ux().await;

    let view = read(&app, "ada", "schema_describe", json!({})).await;

    let assets = &view["assets"];
    assert_eq!(assets["max_upload_bytes"], 52_428_800, "{assets:#}");
    assert_eq!(assets["max_image_pixels"], 50_000_000);
    let handles: Vec<&str> = assets["file_types"]
        .as_array()
        .expect("file_types")
        .iter()
        .map(|file_type| file_type["handle"].as_str().expect("a handle"))
        .collect();
    assert_eq!(handles, ["jpeg", "png", "webp", "gif", "svg", "pdf", "mp4"]);
    assert_eq!(
        assets["file_types"][0],
        json!({
            "handle": "jpeg",
            "extensions": ["jpg", "jpeg"],
            "media_type": "image/jpeg",
            "kind": "image",
        })
    );
    let transforms: Vec<&str> = assets["transforms"]
        .as_array()
        .expect("transforms")
        .iter()
        .map(|transform| transform["handle"].as_str().expect("a handle"))
        .collect();
    assert_eq!(transforms, ["card", "square", "wide"]);
    assert_eq!(
        assets["transforms"][0],
        json!({
            "handle": "card", "width": 600, "height": 400, "fit": "cover",
            "densities": [1, 2], "format": "auto", "quality": null,
        })
    );
}

#[laravel::test]
async fn ac_ast_11_the_urls_come_from_the_disk_and_the_rows_hold_keys_only() {
    let app = ux().await;
    let office = app.id("asset.office");
    let rows = app
        .database()
        .query(
            "SELECT storage_key FROM oxleaf_asset_derivatives \
             WHERE asset_id = $1 AND transform = 'oxleaf-thumb'",
            &[json!(office.to_string())],
        )
        .await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    let thumb_key = format!(
        "assets/{office}/{}",
        rows[0]["storage_key"].as_str().expect("a key")
    );

    let (asset, url, thumbnail_url) = app
        .scope(async || {
            let asset = app
                .as_user("ada")
                .read_json("asset_get", json!({ "asset": office }))
                .await
                .expect("ada reads the office photo");
            let disk = laravel::storage::disk(AssetStore::DISK).expect("the asset disk");
            let url = disk.url(&format!("assets/{office}/office.png")).await;
            let thumbnail_url = disk.url(&thumb_key).await;
            (asset, url, thumbnail_url)
        })
        .await;
    let url = url.expect("a URL");
    let thumbnail_url = thumbnail_url.expect("a URL");

    assert_eq!(asset["url"], url, "{asset:#}");
    assert_eq!(asset["thumbnail_url"], thumbnail_url, "{asset:#}");
    let prefix = format!("http://localhost:8000/storage/oxleaf-assets/assets/{office}/");
    assert!(url.starts_with(&prefix), "{url}");
    assert!(thumbnail_url.starts_with(&prefix), "{thumbnail_url}");
    assert_eq!(asset["version"], 1);
    assert_eq!(asset["created_at"], "2026-11-25T10:00:00Z");
    assert_eq!(asset["uploaded_by"]["name"], "Ada Admin");
    let assets = app
        .database()
        .query(
            "SELECT * FROM oxleaf_assets WHERE id = $1",
            &[json!(office.to_string())],
        )
        .await;
    let derivatives = app
        .database()
        .query(
            "SELECT * FROM oxleaf_asset_derivatives WHERE asset_id = $1",
            &[json!(office.to_string())],
        )
        .await;
    assert_eq!(assets.len(), 1);
    assert!(!derivatives.is_empty());
    for row in assets.iter().chain(&derivatives) {
        for value in row.values() {
            assert!(!value.to_string().contains("://"), "{value}");
        }
    }
}

#[laravel::test]
async fn ac_ast_26_asset_get_lists_the_three_fixture_transforms_and_not_the_thumbnail() {
    let app = ux().await;
    let hero = app.id("asset.heroMountains");

    let asset = read(&app, "ada", "asset_get", json!({ "asset": hero })).await;

    let transforms = asset["transforms"].as_array().expect("transforms");
    let found: Vec<(&str, u64, u64, &str)> = transforms
        .iter()
        .map(|entry| {
            let declared = &entry["declared"];
            (
                entry["transform"].as_str().expect("a handle"),
                declared["width"].as_u64().expect("a width"),
                declared["height"].as_u64().expect("a height"),
                declared["fit"].as_str().expect("a fit"),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("card", 600, 400, "cover"),
            ("square", 400, 400, "cover"),
            ("wide", 1200, 500, "cover")
        ]
    );
    assert!(
        transforms
            .iter()
            .all(|entry| entry["transform"] != "oxleaf-thumb")
    );
}

#[laravel::test]
async fn ac_ast_71_a_video_is_a_plain_asset_without_derivatives() {
    let app = ux().await;

    let uploaded =
        crate::assets_support::uploads(&app, &app.as_user("ada"), "clip.mp4", "documents")
            .await
            .expect("ada uploads clip.mp4");

    let asset = uploaded.asset();
    assert_eq!(asset["kind"], "video", "{asset:#}");
    assert_eq!(asset["media_type"], "video/mp4");
    for member in ["width", "height", "focal_point", "thumbnail_url"] {
        assert_eq!(asset[member], Value::Null, "{member}");
    }
    assert_eq!(asset["transformable"], false);
    assert_eq!(asset["transforms"], json!([]));
    let read_back = read(&app, "ada", "asset_get", json!({ "asset": uploaded.id() })).await;
    assert_eq!(read_back["transforms"], json!([]));
    assert!(
        crate::assets_support::derivative_rows(&app, uploaded.id())
            .await
            .is_empty()
    );
}

#[laravel::test]
async fn ac_ast_72_a_resolved_video_has_its_url_and_no_transforms() {
    use crate::assets_support::{file, resolved, uploads, url_of};
    let app = ux().await;
    let uploaded = uploads(&app, &app.as_user("ada"), "clip.mp4", "")
        .await
        .expect("ada uploads clip.mp4");
    let id = uploaded.id();

    let asset = resolved(&app, id, "demo-en").await;
    let videos = read(&app, "ada", "asset_list", json!({ "type": "video" })).await;

    assert_eq!(asset.kind, AssetKind::Video);
    let base = url_of(&app, "assets")
        .await
        .strip_suffix("assets")
        .expect("the URL ends with its key")
        .to_owned();
    let key = asset
        .url
        .strip_prefix(&base)
        .unwrap_or_else(|| panic!("{} is a URL of the asset disk ({base})", asset.url));
    assert_eq!(bytes_of(&app, key).await, Some(file("clip.mp4")));
    assert!(asset.transforms.is_empty());
    assert_eq!(videos["total"], 1, "{videos:#}");
}

#[laravel::test]
async fn the_seed_stores_the_fixture_files_byte_for_byte_on_the_asset_disk() {
    let app = ux().await;
    let hero = app.id("asset.heroMountains");
    let key = format!("assets/{hero}/hero-mountains.jpg");

    let (stored, size) = app
        .scope(async || {
            let store = AssetStore::current().await;
            (
                store.get(&key, 52_428_800).await.expect("read"),
                store.size(&key).await.expect("size"),
            )
        })
        .await;

    let file = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/ux/assets/images/hero-mountains.jpg"),
    )
    .expect("the fixture file");
    assert_eq!(size, Some(421_888));
    assert_eq!(stored.as_deref(), Some(file.as_slice()));
    assert!(app.asset_root().join(&key).is_file());
}

#[laravel::test]
async fn a_read_without_assets_view_is_refused() {
    let app = asset_lab::builder().build().await;

    assert_eq!(
        refused(&app, "vic", "asset_list", json!({})).await,
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        refused(&app, "vic", "folder_list", json!({})).await,
        ErrorKind::PermissionDenied
    );
}

#[laravel::test]
async fn the_fake_disk_starts_with_the_seed_objects_and_records_every_operation() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let faults = app.asset_faults();
    let office = app.id("asset.office");
    let key = format!("assets/{office}/office.png");

    assert!(faults.operations().is_empty(), "{:?}", faults.operations());
    let size = app
        .scope(async || AssetStore::current().await.size(&key).await)
        .await
        .expect("size");
    assert_eq!(size, Some(983_040));
    faults.fail_next(oxleaf::asset::testing::DiskOp::Url);
    let failed = app
        .as_user("ada")
        .read_json("asset_get", json!({ "asset": office }))
        .await
        .expect_err("the disk fails");

    assert_eq!(failed.kind, ErrorKind::Unavailable);
    assert_eq!(
        faults.operations(),
        [
            (oxleaf::asset::testing::DiskOp::Size, key.clone()),
            (oxleaf::asset::testing::DiskOp::Url, key)
        ]
    );
}

#[laravel::test]
async fn ac_ast_10_an_upload_keeps_its_name_as_storage_name_and_its_url_from_the_disk() {
    let app = ux().await;

    let uploaded = crate::assets_support::uploads(&app, &app.as_user("ada"), "quad.png", "images")
        .await
        .expect("ada uploads quad.png");

    let id = uploaded.id().to_owned();
    let key = format!("assets/{id}/quad.png");
    let rows = app
        .database()
        .query(
            "SELECT storage_name FROM oxleaf_assets WHERE id = $1",
            &[json!(id)],
        )
        .await;
    assert_eq!(rows[0]["storage_name"], "quad.png");
    assert_eq!(
        crate::assets_support::size_of(&app, &key).await,
        Some(crate::assets_support::file("quad.png").len() as u64)
    );
    let asset = read(&app, "ada", "asset_get", json!({ "asset": id })).await;
    let expected = app
        .scope(async || AssetStore::current().await.url(&key).await)
        .await
        .expect("a URL");
    assert_eq!(asset["url"], expected, "{asset:#}");
    assert!(!expected.contains('?'), "{expected}");
}

#[laravel::test]
async fn ac_ast_14_every_put_of_an_upload_is_under_its_own_prefix() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;

    let uploaded = crate::assets_support::uploads(&app, &app.as_user("ada"), "quad.jpg", "")
        .await
        .expect("ada uploads quad.jpg");
    app.run_queue().await;

    let prefix = format!("assets/{}/", uploaded.id());
    let operations = app.asset_faults().operations();
    let puts: Vec<&String> = operations
        .iter()
        .filter(|(op, _)| *op == oxleaf::asset::testing::DiskOp::Put)
        .map(|(_, key)| key)
        .collect();
    assert!(!puts.is_empty(), "{operations:?}");
    for key in puts {
        assert!(key.starts_with(&prefix), "{key}");
    }
    for (op, key) in &operations {
        assert!(key.starts_with("assets/"), "{op:?} {key}");
    }
}

#[laravel::test]
async fn ac_ast_23_a_role_without_asset_capabilities_reads_nothing_of_the_library() {
    let app = asset_lab::builder().build().await;
    let uploaded = crate::assets_support::uploads(&app, &app.as_user("uma"), "quad.png", "")
        .await
        .expect("uma uploads quad.png");

    let listed = refused(&app, "vic", "asset_list", json!({})).await;
    let got = refused(&app, "vic", "asset_get", json!({ "asset": uploaded.id() })).await;

    assert_eq!(listed, ErrorKind::PermissionDenied);
    assert_eq!(got, ErrorKind::PermissionDenied);
}

/// The stored version of an asset.
async fn version_of(app: &TestApp, id: &str) -> i64 {
    let rows = app
        .database()
        .query(
            "SELECT version FROM oxleaf_assets WHERE id = $1",
            &[json!(id)],
        )
        .await;
    let version = &rows.first().expect("the asset row")["version"];
    version
        .as_i64()
        .or_else(|| version.as_str().and_then(|text| text.parse().ok()))
        .expect("a version")
}

/// `UpdateAsset` on the asset `id` as `acting`, with the asset's current version as
/// `base_version` and the members of `input`.
#[allow(
    clippy::result_large_err,
    reason = "it returns the action's oxleaf::Error"
)]
async fn update_asset(
    app: &TestApp,
    acting: &oxleaf::testing::Acting<'_>,
    id: &str,
    input: Value,
) -> Result<Value, oxleaf::Error> {
    let mut body = json!({ "asset": id, "base_version": version_of(app, id).await });
    for (key, value) in input.as_object().expect("an object") {
        body[key.as_str()] = value.clone();
    }
    acting.dispatch_json("asset_update", body).await
}

/// The identifier of a fixture asset as a string.
fn asset_id(app: &TestApp, name: &str) -> String {
    app.id(name).to_string()
}

/// The problems of a `ValidationFailed` error: path, key and arguments of each.
fn problems_of(error: &oxleaf::Error) -> Vec<(String, String, Value)> {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    error.to_json()["error"]["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|problem| {
            (
                problem["path"].as_str().expect("a path").to_owned(),
                problem["key"].as_str().expect("a key").to_owned(),
                problem["args"].clone(),
            )
        })
        .collect()
}

/// The newest audit entry as `ada` reads it with `audit_get`, details included.
async fn newest_audit_entry(app: &TestApp) -> Value {
    let page = read(app, "ada", "audit_list", json!({})).await;
    let seq = page["items"][0]["seq"].clone();
    read(app, "ada", "audit_get", json!({ "seq": seq })).await
}

/// The number of audit entries `ada` reads.
async fn audit_total(app: &TestApp) -> u64 {
    read(app, "ada", "audit_list", json!({})).await["total"]
        .as_u64()
        .expect("a total")
}

/// The JSON forms of the emitted events with this name, oldest first.
fn events_named(app: &TestApp, name: &str) -> Vec<Value> {
    use oxleaf::action::ContentEvent as _;
    app.events()
        .iter()
        .filter(|event| event.name() == name)
        .map(|event| event.to_json())
        .collect()
}

/// The meta rows of an asset: site, alt and title, by site.
async fn meta_rows(app: &TestApp, id: &str) -> Vec<(String, String, String)> {
    let mut rows: Vec<(String, String, String)> = app
        .database()
        .query(
            "SELECT site, alt, title FROM oxleaf_asset_meta WHERE asset_id = $1",
            &[json!(id)],
        )
        .await
        .iter()
        .map(|row| {
            let text = |key: &str| row[key].as_str().expect("a text").to_owned();
            (text("site"), text("alt"), text("title"))
        })
        .collect();
    rows.sort();
    rows
}

/// An `AssetLab` app in which `uma` uploaded `quad.png` to the root, and that asset's identifier.
async fn lab_with_quad() -> (TestApp, String) {
    let app = asset_lab::builder().build().await;
    let uploaded = crate::assets_support::uploads(&app, &app.as_user("uma"), "quad.png", "")
        .await
        .expect("uma uploads quad.png");
    let id = uploaded.id().to_owned();
    (app, id)
}

#[laravel::test]
async fn ac_ast_29_ada_writes_the_dutch_alt_text_of_the_team_photo() {
    let app = ux().await;
    let ada_photo = asset_id(&app, "asset.teamAda");
    let before = version_of(&app, &ada_photo).await;

    update_asset(
        &app,
        &app.as_user("ada"),
        &ada_photo,
        json!({ "meta": { "demo-nl": { "alt": "Portret van Ada" } } }),
    )
    .await
    .expect("ada updates the alt text");

    let asset = read(&app, "ada", "asset_get", json!({ "asset": ada_photo })).await;
    assert_eq!(
        asset["meta"]["demo-nl"]["alt"], "Portret van Ada",
        "{asset:#}"
    );
    assert_eq!(asset["meta"]["demo-en"]["alt"], "Portrait of Ada");
    assert_eq!(asset["version"], before + 1);
    let rows = meta_rows(&app, &ada_photo).await;
    assert!(
        rows.iter()
            .any(|(site, alt, _)| site == "demo-nl" && alt == "Portret van Ada"),
        "{rows:?}"
    );
}

#[laravel::test]
async fn ac_ast_30_an_empty_alt_text_leaves_no_meta_row_for_the_site() {
    let app = ux().await;
    let banner = asset_id(&app, "asset.unusedBanner");

    update_asset(
        &app,
        &app.as_user("ada"),
        &banner,
        json!({ "meta": { "demo-nl": { "alt": "" } } }),
    )
    .await
    .expect("ada empties the Dutch alt text");

    let rows = meta_rows(&app, &banner).await;
    assert!(
        !rows.iter().any(|(site, _, _)| site == "demo-nl"),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|(site, alt, _)| site == "demo-en" && alt == "Banner"),
        "{rows:?}"
    );
}

#[laravel::test]
async fn emptying_both_values_deletes_an_existing_meta_row() {
    let app = ux().await;
    let banner = asset_id(&app, "asset.unusedBanner");

    update_asset(
        &app,
        &app.as_user("ada"),
        &banner,
        json!({ "meta": { "demo-nl": { "alt": "Spandoek" } } }),
    )
    .await
    .expect("ada writes the Dutch alt text");
    update_asset(
        &app,
        &app.as_user("ada"),
        &banner,
        json!({ "meta": { "demo-nl": { "alt": "" } } }),
    )
    .await
    .expect("ada empties it again");

    let rows = meta_rows(&app, &banner).await;
    assert!(
        !rows.iter().any(|(site, _, _)| site == "demo-nl"),
        "{rows:?}"
    );
}

#[laravel::test]
async fn ac_ast_31_a_translator_writes_the_alt_text_of_their_site() {
    let app = ux().await;
    let ada_photo = asset_id(&app, "asset.teamAda");

    update_asset(
        &app,
        &app.as_user("tess"),
        &ada_photo,
        json!({ "meta": { "demo-nl": { "alt": "Portret van Ada" } } }),
    )
    .await
    .expect("tess translates on demo-nl");

    let asset = read(&app, "ada", "asset_get", json!({ "asset": ada_photo })).await;
    assert_eq!(
        asset["meta"]["demo-nl"]["alt"], "Portret van Ada",
        "{asset:#}"
    );
}

#[laravel::test]
async fn ac_ast_32_a_viewer_site_in_meta_refuses_the_whole_change() {
    let app = ux().await;
    let ada_photo = asset_id(&app, "asset.teamAda");
    let before = version_of(&app, &ada_photo).await;

    let error = update_asset(
        &app,
        &app.as_user("tess"),
        &ada_photo,
        json!({ "meta": { "demo-en": { "alt": "Ada" }, "demo-nl": { "alt": "Ada" } } }),
    )
    .await
    .expect_err("tess only views demo-en");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    let asset = read(&app, "ada", "asset_get", json!({ "asset": ada_photo })).await;
    assert_eq!(
        asset["meta"]["demo-en"]["alt"], "Portrait of Ada",
        "{asset:#}"
    );
    assert_eq!(asset["meta"]["demo-nl"]["alt"], "");
    assert_eq!(version_of(&app, &ada_photo).await, before);
    assert_eq!(audit_total(&app).await, 10);
}

#[laravel::test]
async fn ac_ast_33_edit_on_the_site_without_assets_edit_is_refused() {
    let (app, quad) = lab_with_quad().await;

    let error = update_asset(
        &app,
        &app.as_user("wim"),
        &quad,
        json!({ "meta": { "lab-en": { "alt": "Quadrants" } } }),
    )
    .await
    .expect_err("wim holds no assets.edit");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
}

#[laravel::test]
async fn ac_ast_34_assets_edit_with_only_view_on_the_site_is_refused() {
    let (app, quad) = lab_with_quad().await;

    let error = update_asset(
        &app,
        &app.as_user("lib"),
        &quad,
        json!({ "meta": { "lab-en": { "alt": "Quadrants" } } }),
    )
    .await
    .expect_err("lib only views lab-en");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(error.to_json()["error"]["site"], "lab-en", "{error}");
}

#[laravel::test]
async fn ac_ast_35_a_librarian_writes_the_credit() {
    let (app, quad) = lab_with_quad().await;

    update_asset(&app, &app.as_user("lib"), &quad, json!({ "credit": "Lab" }))
        .await
        .expect("lib holds assets.edit");

    let asset = app
        .as_user("lib")
        .read_json("asset_get", json!({ "asset": quad }))
        .await
        .expect("lib reads the asset");
    assert_eq!(asset["credit"], "Lab", "{asset:#}");
}

#[laravel::test]
async fn ac_ast_36_the_content_agent_writes_an_alt_text_through_mcp() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");

    update_asset(
        &app,
        &app.as_token("token.contentAgent"),
        &office,
        json!({ "meta": { "demo-en": { "alt": "Office" } } }),
    )
    .await
    .expect("the token edits demo-en");

    let entry = newest_audit_entry(&app).await;
    assert_eq!(entry["code"], "asset_updated", "{entry:#}");
    assert_eq!(entry["actor"]["kind"], "token");
    assert_eq!(entry["source"], "mcp");
}

#[laravel::test]
async fn ac_ast_37_the_content_agent_may_not_write_a_site_outside_its_scopes() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");

    let error = update_asset(
        &app,
        &app.as_token("token.contentAgent"),
        &office,
        json!({ "meta": { "brand-b-en": { "alt": "Office" } } }),
    )
    .await
    .expect_err("the token has no scope on brand-b-en");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(error.to_json()["error"]["site"], "brand-b-en", "{error}");
    assert!(meta_rows(&app, &office).await.is_empty());
}

#[laravel::test]
async fn ac_ast_38_a_stale_base_version_names_the_last_change() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");
    let v = version_of(&app, &office).await;
    app.as_user("paula")
        .dispatch_json(
            "asset_update",
            json!({ "asset": office, "base_version": v, "meta": { "demo-en": { "alt": "Office" } } }),
        )
        .await
        .expect("paula updates the alt text");

    let error = app
        .as_user("ada")
        .dispatch_json(
            "asset_update",
            json!({ "asset": office, "base_version": v, "meta": { "demo-en": { "alt": "Our office" } } }),
        )
        .await
        .expect_err("ada's base version is stale");

    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
    let json = error.to_json();
    assert_eq!(json["error"]["current_version"], v + 1, "{json:#}");
    assert_eq!(json["error"]["actor"]["kind"], "user");
    assert_eq!(
        json["error"]["actor"]["user"],
        app.id("user.paula").to_string()
    );
    assert_eq!(json["error"]["actor"]["name"], "Paula Publisher");
    assert_eq!(json["error"]["at"], "2026-12-01T12:00:00Z");
    let asset = read(&app, "ada", "asset_get", json!({ "asset": office })).await;
    assert_eq!(asset["meta"]["demo-en"]["alt"], "Office", "{asset:#}");
}

#[laravel::test]
async fn ac_ast_39_a_new_focal_point_is_audited_and_emitted_as_changed() {
    let app = ux().await;
    let hero = asset_id(&app, "asset.heroMountains");

    update_asset(
        &app,
        &app.as_user("ada"),
        &hero,
        json!({ "focal_point": { "x": 53, "y": 50 } }),
    )
    .await
    .expect("ada moves the focal point");

    let asset = read(&app, "ada", "asset_get", json!({ "asset": hero })).await;
    assert_eq!(
        asset["focal_point"],
        json!({ "x": 53, "y": 50 }),
        "{asset:#}"
    );
    let entry = newest_audit_entry(&app).await;
    assert_eq!(entry["code"], "asset_updated", "{entry:#}");
    assert_eq!(entry["target"]["label"], "hero-mountains.jpg");
    assert_eq!(entry["details"], json!({ "changed": ["focal_point"] }));
    let events = events_named(&app, "AssetUpdated");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["asset"], hero);
    assert_eq!(events[0]["changed"], json!(["focal_point"]));
}

#[laravel::test]
async fn update_asset_lists_the_changed_paths_in_their_order() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");

    update_asset(
        &app,
        &app.as_user("ada"),
        &office,
        json!({
            "meta": {
                "brand-b-en": { "title": "Office" },
                "demo-en": { "alt": "Office", "title": "" },
            },
            "focal_point": { "x": 10, "y": 50 },
            "credit": "Photo: Ada",
            "filename": "our-office.png",
        }),
    )
    .await
    .expect("ada changes everything");

    let entry = newest_audit_entry(&app).await;
    assert_eq!(entry["target"]["label"], "our-office.png", "{entry:#}");
    assert_eq!(
        entry["details"]["changed"],
        json!([
            "filename",
            "credit",
            "focal_point",
            "meta.demo-en.alt",
            "meta.brand-b-en.title"
        ])
    );
}

#[laravel::test]
async fn ac_ast_40_focal_point_values_out_of_range_are_two_problems() {
    let app = ux().await;
    let hero = asset_id(&app, "asset.heroMountains");

    let error = update_asset(
        &app,
        &app.as_user("ada"),
        &hero,
        json!({ "focal_point": { "x": 101, "y": -1 } }),
    )
    .await
    .expect_err("out of range");

    let range = json!({ "min": 0, "max": 100 });
    assert_eq!(
        problems_of(&error),
        [
            (
                "focal_point.x".to_owned(),
                "validation.intRange".to_owned(),
                range.clone()
            ),
            (
                "focal_point.y".to_owned(),
                "validation.intRange".to_owned(),
                range
            ),
        ]
    );
    let asset = read(&app, "ada", "asset_get", json!({ "asset": hero })).await;
    assert_eq!(
        asset["focal_point"],
        json!({ "x": 50, "y": 40 }),
        "{asset:#}"
    );
}

#[laravel::test]
async fn ac_ast_41_a_document_has_no_focal_point() {
    let app = ux().await;
    let price_list = asset_id(&app, "asset.priceList");

    let error = update_asset(
        &app,
        &app.as_user("ada"),
        &price_list,
        json!({ "focal_point": { "x": 50, "y": 50 } }),
    )
    .await
    .expect_err("a PDF is no image");

    let problems = problems_of(&error);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "focal_point");
    assert_eq!(problems[0].1, "asset.focalPoint.notImage");
}

#[laravel::test]
async fn ac_ast_42_an_alt_text_has_at_most_500_characters() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");
    let ada = app.as_user("ada");

    let error = update_asset(
        &app,
        &ada,
        &office,
        json!({ "meta": { "demo-en": { "alt": "a".repeat(501) } } }),
    )
    .await
    .expect_err("501 characters");
    let fits = "b".repeat(500);
    update_asset(
        &app,
        &ada,
        &office,
        json!({ "meta": { "demo-en": { "alt": fits } } }),
    )
    .await
    .expect("500 characters fit");

    assert_eq!(
        problems_of(&error),
        [(
            "meta.demo-en.alt".to_owned(),
            "validation.maxLength".to_owned(),
            json!({ "max": 500 })
        )]
    );
    let asset = read(&app, "ada", "asset_get", json!({ "asset": office })).await;
    assert_eq!(asset["meta"]["demo-en"]["alt"], fits.as_str());
}

#[laravel::test]
async fn ac_ast_43_an_unknown_site_or_member_is_invalid_input() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");
    let ada = app.as_user("ada");

    let unknown_site = update_asset(
        &app,
        &ada,
        &office,
        json!({ "meta": { "no-such-site": { "alt": "x" } } }),
    )
    .await
    .expect_err("no such site");
    let unknown_member = update_asset(&app, &ada, &office, json!({ "visibility": "private" }))
        .await
        .expect_err("no such member");

    assert_eq!(unknown_site.kind, ErrorKind::InvalidInput, "{unknown_site}");
    assert_eq!(
        unknown_member.kind,
        ErrorKind::InvalidInput,
        "{unknown_member}"
    );
}

#[laravel::test]
async fn ac_ast_44_a_rename_keeps_the_url_and_the_object() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");
    let key = format!("assets/{office}/office.png");
    let before = read(&app, "ada", "asset_get", json!({ "asset": office })).await;
    let size_before = crate::assets_support::size_of(&app, &key).await;

    update_asset(
        &app,
        &app.as_user("ada"),
        &office,
        json!({ "filename": "Office Photo.PNG" }),
    )
    .await
    .expect("ada renames the file");

    let after = read(&app, "ada", "asset_get", json!({ "asset": office })).await;
    assert_eq!(after["filename"], "office-photo.png", "{after:#}");
    assert_eq!(after["url"], before["url"]);
    assert_eq!(
        crate::assets_support::size_of(&app, &key).await,
        size_before
    );
    assert_eq!(size_before, Some(983_040));
}

#[laravel::test]
async fn ac_ast_45_the_extension_cannot_change() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");

    let error = update_asset(
        &app,
        &app.as_user("ada"),
        &office,
        json!({ "filename": "office.jpg" }),
    )
    .await
    .expect_err("another extension");

    let problems = problems_of(&error);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "filename");
    assert_eq!(problems[0].1, "asset.filename.extension");
}

#[laravel::test]
async fn ac_ast_46_a_name_taken_in_the_folder_is_refused() {
    let app = ux().await;
    let uploaded = crate::assets_support::uploads(&app, &app.as_user("ada"), "quad.png", "images")
        .await
        .expect("ada uploads quad.png");

    let error = update_asset(
        &app,
        &app.as_user("ada"),
        uploaded.id(),
        json!({ "filename": "office.png" }),
    )
    .await
    .expect_err("office.png is taken in images");

    let problems = problems_of(&error);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "filename");
    assert_eq!(problems[0].1, "asset.filename.exists");
}

#[laravel::test]
async fn ac_ast_48_a_new_alt_text_is_found_by_the_search() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");

    update_asset(
        &app,
        &app.as_user("ada"),
        &office,
        json!({ "meta": { "demo-nl": { "alt": "Kantoor" } } }),
    )
    .await
    .expect("ada writes the Dutch alt text");

    let page = read(&app, "ada", "asset_list", json!({ "q": "kantoor" })).await;
    assert_eq!(page["total"], 1, "{page:#}");
    assert_eq!(filenames(&page), ["office.png"]);
}

#[laravel::test]
async fn ac_ast_49_a_credit_with_a_line_feed_is_refused() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");

    let error = update_asset(
        &app,
        &app.as_user("ada"),
        &office,
        json!({ "credit": "Photo:\nAda" }),
    )
    .await
    .expect_err("a control character");

    let problems = problems_of(&error);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "credit");
    assert_eq!(problems[0].1, "asset.meta.controlCharacter");
}

#[laravel::test]
async fn ac_ast_50_a_move_touches_no_object_and_keeps_the_url() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = asset_id(&app, "asset.office");
    let before = read(&app, "ada", "asset_get", json!({ "asset": office })).await;

    app.as_user("eddie")
        .dispatch_json(
            "asset_move",
            json!({ "asset": office, "folder": "archive" }),
        )
        .await
        .expect("eddie moves the office photo");

    let after = read(&app, "ada", "asset_get", json!({ "asset": office })).await;
    assert_eq!(after["folder"], "archive", "{after:#}");
    assert_eq!(after["url"], before["url"]);
    let operations = app.asset_faults().operations();
    assert!(!operations.is_empty(), "the reads asked for URLs");
    for (op, key) in &operations {
        assert_eq!(*op, oxleaf::asset::testing::DiskOp::Url, "{op:?} {key}");
    }
    let entry = newest_audit_entry(&app).await;
    assert_eq!(entry["code"], "asset_moved", "{entry:#}");
    assert_eq!(
        entry["details"],
        json!({ "from": "images", "to": "archive" })
    );
    let events = events_named(&app, "AssetMoved");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["from"], "images");
    assert_eq!(events[0]["to"], "archive");
}

#[laravel::test]
async fn ac_ast_51_a_move_into_an_unknown_folder_is_not_found() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");

    let error = app
        .as_user("ada")
        .dispatch_json(
            "asset_move",
            json!({ "asset": office, "folder": "no-such-folder" }),
        )
        .await
        .expect_err("no such folder");

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    let asset = read(&app, "ada", "asset_get", json!({ "asset": office })).await;
    assert_eq!(asset["folder"], "images", "{asset:#}");
}

#[laravel::test]
async fn ac_ast_52_a_move_onto_a_taken_name_adds_a_suffix() {
    let app = ux().await;
    let ada = app.as_user("ada");
    crate::assets_support::uploads(&app, &ada, "quad.png", "archive")
        .await
        .expect("the first quad.png");
    let second = crate::assets_support::uploads(&app, &ada, "quad.png", "images")
        .await
        .expect("the second quad.png");

    let moved = ada
        .dispatch_json(
            "asset_move",
            json!({ "asset": second.id(), "folder": "archive" }),
        )
        .await
        .expect("ada moves the second quad.png");

    assert_eq!(moved["asset"]["filename"], "quad-1.png", "{moved:#}");
    assert_eq!(moved["asset"]["folder"], "archive");
    assert_eq!(moved["renamed_from"], "quad.png");
}

#[laravel::test]
async fn ac_ast_53_a_move_needs_assets_edit() {
    let (app, quad) = lab_with_quad().await;

    let error = app
        .as_user("wim")
        .dispatch_json("asset_move", json!({ "asset": quad, "folder": "" }))
        .await
        .expect_err("wim holds no assets.edit");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
}

#[laravel::test]
async fn an_unknown_asset_is_not_found_for_update_and_move() {
    let app = ux().await;
    let unknown = "00000000-0000-4000-8000-000000000001";

    let updated = app
        .as_user("ada")
        .dispatch_json(
            "asset_update",
            json!({ "asset": unknown, "base_version": 1, "credit": "x" }),
        )
        .await
        .expect_err("unknown");
    let moved = app
        .as_user("ada")
        .dispatch_json("asset_move", json!({ "asset": unknown, "folder": "" }))
        .await
        .expect_err("unknown");

    assert_eq!(updated.kind, ErrorKind::NotFound, "{updated}");
    assert_eq!(moved.kind, ErrorKind::NotFound, "{moved}");
}

#[laravel::test]
async fn an_update_without_changes_still_bumps_the_version() {
    let app = ux().await;
    let office = asset_id(&app, "asset.office");
    let before = version_of(&app, &office).await;

    let output = update_asset(&app, &app.as_user("ada"), &office, json!({}))
        .await
        .expect("an empty update");

    assert_eq!(output["asset"]["version"], before + 1, "{output:#}");
    assert_eq!(
        newest_audit_entry(&app).await["details"],
        json!({ "changed": [] })
    );
}

#[laravel::test]
async fn the_library_actions_carry_the_flags_of_the_catalogue() {
    use oxleaf::action::{ActionRegistry, Permission};
    use oxleaf::auth::Capability;
    let app = ux().await;
    let actions = app.resolve::<ActionRegistry>();

    for (wire, name, code, event, needs, destructive, required) in [
        (
            "asset_update",
            "UpdateAsset",
            "asset_updated",
            "AssetUpdated",
            Capability::AssetsEdit,
            false,
            &["asset", "base_version"][..],
        ),
        (
            "asset_move",
            "MoveAsset",
            "asset_moved",
            "AssetMoved",
            Capability::AssetsEdit,
            false,
            &["asset", "folder"][..],
        ),
        (
            "folder_create",
            "CreateFolder",
            "folder_created",
            "FolderCreated",
            Capability::AssetsUpload,
            false,
            &["folder"][..],
        ),
        (
            "folder_delete",
            "DeleteFolder",
            "folder_deleted",
            "FolderDeleted",
            Capability::AssetsUpload,
            true,
            &["folder"][..],
        ),
    ] {
        let entry = actions.get(wire).expect("registered");
        let meta = &entry.meta;
        assert_eq!(
            (meta.name, meta.audit_code, meta.event),
            (name, code, event),
            "{wire}"
        );
        assert_eq!(meta.needs, [Permission::Capability(needs)], "{wire}");
        assert!(!meta.user_only, "{wire}");
        assert_eq!(
            [meta.cli, meta.mcp, meta.destructive],
            [true, true, destructive],
            "{wire}"
        );
        let mut listed: Vec<&str> = entry.input_schema["required"]
            .as_array()
            .map(|required| required.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        listed.sort_unstable();
        assert_eq!(listed, required, "{wire}");
    }
    let usages = app
        .resolve::<oxleaf::action::ReadRegistry>()
        .get("asset_usages")
        .expect("registered")
        .meta;
    assert_eq!([usages.cli, usages.mcp], [true, false]);
}

#[laravel::test]
async fn ac_ast_22_the_trashed_banner_is_not_in_the_library() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.oldBanner").to_string();

    let searched = app
        .as_user("ada")
        .read_json("asset_list", json!({ "q": "old-banner" }))
        .await
        .expect("ada searches the library");
    let all = app
        .as_user("ada")
        .read_json("asset_list", json!({}))
        .await
        .expect("ada lists the library");

    assert_eq!(searched["total"], 0, "{searched:#}");
    assert!(
        all["items"]
            .as_array()
            .expect("items")
            .iter()
            .all(|item| item["id"] != banner.as_str()),
        "{all:#}"
    );
}

#[laravel::test]
async fn ac_ast_25_a_trashed_and_an_unknown_asset_are_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for asset in ["asset.oldBanner", "00000000-0000-4000-8000-000000000001"] {
        let error = crate::bin::asset_get(&app, asset)
            .await
            .expect_err("not in the library");
        assert_eq!(error.kind, ErrorKind::NotFound, "{asset}: {error}");
    }
}

#[laravel::test]
async fn ac_ast_47_a_trashed_asset_cannot_be_changed_or_moved() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.oldBanner").to_string();
    let version = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row")["version"]
        .clone();

    let updated = app
        .as_user("ada")
        .dispatch_json(
            "asset_update",
            json!({ "asset": banner, "base_version": version, "credit": "x" }),
        )
        .await
        .expect_err("in the trash");
    let moved = app
        .as_user("ada")
        .dispatch_json(
            "asset_move",
            json!({ "asset": banner, "folder": "archive" }),
        )
        .await
        .expect_err("in the trash");

    assert_eq!(updated.kind, ErrorKind::Trashed, "{updated}");
    assert_eq!(moved.kind, ErrorKind::Trashed, "{moved}");
}

#[laravel::test]
async fn ac_ast_54_a_deleted_asset_keeps_its_row_but_leaves_the_library() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.unusedBanner").to_string();
    let before = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");

    crate::bin::asset_delete(&app.as_user("ada"), &banner)
        .await
        .expect("ada deletes the unused banner");

    let error = crate::bin::asset_get(&app, &banner)
        .await
        .expect_err("in the trash");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    let listed = app
        .as_user("ada")
        .read_json("asset_list", json!({}))
        .await
        .expect("the library");
    assert_eq!(listed["total"], 4, "{listed:#}");
    let folders = app
        .as_user("ada")
        .read_json("folder_list", json!({}))
        .await
        .expect("the folders");
    let images = folders["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["path"] == "images")
        .expect("images")
        .clone();
    assert_eq!(images["asset_count"], 2, "{images:#}");
    let trash = crate::bin::trash_list_as(&app, "ada", json!({}))
        .await
        .expect("the trash");
    assert!(
        trash["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["kind"] == "asset" && item["id"] == banner.as_str()),
        "{trash:#}"
    );
    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row stays");
    assert_eq!(row["trashed_at"], "2026-12-01T12:00:00.000Z");
    assert_eq!(row["folder"], "images");
    assert_eq!(
        row["version"].as_i64().expect("a version"),
        before["version"].as_i64().expect("a version") + 1
    );
}

#[laravel::test]
async fn ac_ast_55_a_deleted_assets_objects_move_under_the_trash_prefix() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.unusedBanner").to_string();
    let live = crate::bin::live_keys(&app, &banner).await;
    let mut sizes = Vec::new();
    for key in &live {
        sizes.push(
            crate::assets_support::size_of(&app, key)
                .await
                .expect("stored"),
        );
    }
    assert!(live.len() > 1, "the banner has derivatives: {live:?}");

    crate::bin::asset_delete(&app.as_user("ada"), &banner)
        .await
        .expect("ada deletes the unused banner");

    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");
    let token = row["trash_token"].as_str().expect("a token").to_owned();
    assert_eq!(live[0], format!("assets/{banner}/unused-banner.webp"));
    for (key, size) in live.iter().zip(sizes) {
        assert_eq!(
            crate::assets_support::size_of(&app, key).await,
            None,
            "{key}"
        );
        assert_eq!(
            crate::assets_support::size_of(&app, &crate::bin::hidden(&token, key)).await,
            Some(size),
            "{key}"
        );
    }
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
}

#[laravel::test]
async fn ac_ast_56_a_delete_is_audited_emitted_and_logged() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.unusedBanner").to_string();

    crate::bin::asset_delete(&app.as_user("ada"), &banner)
        .await
        .expect("ada deletes the unused banner");

    let entry = crate::publish::newest_entry(&app).await;
    assert_eq!(entry["code"], "trashed", "{entry:#}");
    assert_eq!(entry["actor"]["user"], app.id("user.ada").to_string());
    assert_eq!(entry["target"]["label"], "unused-banner.webp");
    assert_eq!(crate::publish::events_named(&app, "AssetTrashed").len(), 1);
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "DeleteAsset");
    assert_eq!(log[0].asset.map(|asset| asset.to_string()), Some(banner));
}

#[laravel::test]
async fn ac_ast_57_an_editor_may_neither_delete_nor_restore_an_asset() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = app.as_user("eddie");

    let deleted = crate::bin::asset_delete(&eddie, "asset.office")
        .await
        .expect_err("no assets.delete");
    let restored = crate::bin::asset_restore(&eddie, "asset.oldBanner")
        .await
        .expect_err("no assets.delete");

    assert_eq!(deleted.kind, ErrorKind::PermissionDenied, "{deleted}");
    assert_eq!(restored.kind, ErrorKind::PermissionDenied, "{restored}");
    assert!(crate::bin::asset_get(&app, "asset.office").await.is_ok());
    assert!(
        crate::bin::trash_ids(&app, "ada")
            .await
            .contains(&app.id("asset.oldBanner").to_string())
    );
}

#[laravel::test]
async fn ac_ast_58_a_trashed_asset_cannot_be_deleted_again() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = crate::bin::asset_delete(&app.as_user("ada"), "asset.oldBanner")
        .await
        .expect_err("already in the trash");

    assert_eq!(error.kind, ErrorKind::Trashed, "{error}");
}

#[laravel::test]
async fn ac_ast_59_a_token_with_the_delete_scope_trashes_an_asset() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = app
        .as_user("ada")
        .dispatch_json(
            "token_create",
            json!({ "name": "Asset bot", "scopes": { "demo-en": ["view", "edit", "delete"] } }),
        )
        .await
        .expect("ada creates the token");
    let token: oxleaf::id::TokenId = created["token"]
        .as_str()
        .expect("a token")
        .parse()
        .expect("a token id");
    let ada: oxleaf::id::UserId = app.id("user.ada").to_string().parse().expect("a user");
    let bot = app.as_principal(oxleaf::action::Principal::mcp(token, ada));

    crate::bin::asset_delete(&bot, "asset.office")
        .await
        .expect("the token holds assets.delete");

    let office = app.id("asset.office").to_string();
    let trash = crate::bin::trash_list_as(&app, "ada", json!({}))
        .await
        .expect("the trash");
    assert!(
        trash["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["kind"] == "asset" && item["id"] == office.as_str()),
        "{trash:#}"
    );
    let entry = crate::publish::newest_entry(&app).await;
    assert_eq!(entry["code"], "trashed", "{entry:#}");
    assert_eq!(entry["actor"]["kind"], "token", "{entry:#}");
    assert_eq!(entry["source"], "mcp", "{entry:#}");
}

#[laravel::test]
async fn ac_ast_60_a_restored_asset_is_back_with_its_metadata_and_file() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.oldBanner").to_string();

    crate::bin::asset_restore(&app.as_user("paula"), &banner)
        .await
        .expect("paula restores the banner");

    let asset = crate::bin::asset_get(&app, &banner).await.expect("back");
    assert_eq!(asset["filename"], "old-banner.jpg");
    assert_eq!(asset["folder"], "images");
    assert_eq!(asset["meta"]["demo-en"]["alt"], "Old banner");
    assert_eq!(asset["focal_point"], json!({ "x": 50, "y": 50 }));
    assert_eq!(
        crate::assets_support::size_of(&app, &format!("assets/{banner}/old-banner.jpg")).await,
        asset["size"].as_u64()
    );
    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");
    assert_eq!(row["trashed_at"], Value::Null);
    assert_eq!(row["trash_token"], Value::Null);
    assert!(!crate::assets_support::truthy(&row["objects_in_trash"]));
    let paula = crate::bin::trash_list_as(&app, "paula", json!({}))
        .await
        .expect("paula's trash");
    assert!(
        paula["items"]
            .as_array()
            .expect("items")
            .iter()
            .all(|item| item["kind"] != "asset"),
        "{paula:#}"
    );
}

#[laravel::test]
async fn ac_ast_61_a_restore_is_audited_emitted_and_searchable_again() {
    let app = TestApp::fixture(Fixture::Ux).await;

    crate::bin::asset_restore(&app.as_user("paula"), "asset.oldBanner")
        .await
        .expect("paula restores the banner");

    let entry = crate::publish::newest_entry(&app).await;
    assert_eq!(entry["code"], "restored_from_trash", "{entry:#}");
    assert_eq!(entry["target"]["label"], "old-banner.jpg", "{entry:#}");
    assert_eq!(crate::publish::events_named(&app, "AssetRestored").len(), 1);
    let found = app
        .as_user("ada")
        .read_json("asset_list", json!({ "q": "old-banner" }))
        .await
        .expect("the library");
    assert_eq!(found["total"], 1, "{found:#}");
}

#[laravel::test]
async fn ac_ast_62_a_restore_recreates_a_deleted_folder() {
    let app = TestApp::fixture(Fixture::Ux).await;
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
    ada.dispatch_json("folder_delete", json!({ "folder": "archive" }))
        .await
        .expect("the folder is empty");

    crate::bin::asset_restore(&ada, &banner)
        .await
        .expect("restored");

    let asset = crate::bin::asset_get(&app, &banner).await.expect("back");
    assert_eq!(asset["folder"], "archive");
    let folders = ada
        .read_json("folder_list", json!({}))
        .await
        .expect("the folders");
    let archive = folders["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["path"] == "archive")
        .unwrap_or_else(|| panic!("no archive: {folders:#}"))
        .clone();
    assert_eq!(archive["asset_count"], 1, "{archive:#}");
}

#[laravel::test]
async fn ac_ast_63_a_taken_filename_gets_a_suffix_on_restore() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");
    let banner = app.id("asset.unusedBanner").to_string();
    crate::bin::asset_delete(&ada, &banner)
        .await
        .expect("deleted");
    crate::assets_support::uploads_as(&app, &ada, "quad.webp", "unused-banner.webp", "images")
        .await
        .expect("a new upload takes the name");

    let restored = crate::bin::asset_restore(&ada, &banner)
        .await
        .expect("restored");

    assert_eq!(restored["renamed_from"], "unused-banner.webp");
    assert_eq!(restored["asset"]["filename"], "unused-banner-1.webp");
}

#[laravel::test]
async fn ac_ast_64_restore_needs_an_asset_in_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");

    let office = crate::bin::asset_restore(&ada, "asset.office")
        .await
        .expect_err("in the library");
    let unknown = crate::bin::asset_restore(&ada, "00000000-0000-4000-8000-000000000001")
        .await
        .expect_err("unknown");

    assert_eq!(office.kind, ErrorKind::Conflict, "{office}");
    assert!(
        matches!(&office.data, oxleaf::action::ErrorData::Conflict { reason, .. } if reason == "not_in_trash"),
        "{office:?}"
    );
    assert_eq!(unknown.kind, ErrorKind::NotFound, "{unknown}");
}

#[laravel::test]
async fn ac_ast_65_every_delete_draws_a_new_trash_token() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");
    let token = async || {
        crate::bin::trash_columns(&app, "asset.office")
            .await
            .expect("the row")["trash_token"]
            .as_str()
            .expect("a token")
            .to_owned()
    };

    crate::bin::asset_delete(&ada, "asset.office")
        .await
        .expect("deleted");
    let first = token().await;
    crate::bin::asset_restore(&ada, "asset.office")
        .await
        .expect("restored");
    crate::bin::asset_delete(&ada, "asset.office")
        .await
        .expect("deleted again");
    let second = token().await;

    for token in [&first, &second] {
        assert_eq!(token.len(), 32, "{token}");
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{token}"
        );
    }
    assert_ne!(first, second);
}

#[laravel::test]
async fn ac_ast_66_the_scheduler_purges_the_banner_with_its_objects() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.oldBanner").to_string();
    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");
    let token = row["trash_token"].as_str().expect("a token").to_owned();
    let hidden: Vec<String> = crate::bin::live_keys(&app, &banner)
        .await
        .iter()
        .map(|key| crate::bin::hidden(&token, key))
        .collect();
    assert!(
        crate::assets_support::size_of(&app, &hidden[0])
            .await
            .is_some(),
        "the original is under the trash prefix"
    );
    app.clock()
        .set("2026-12-20T10:00:01Z".parse().expect("a time"));

    app.run_scheduler().await;

    for table in [
        "oxleaf_assets",
        "oxleaf_asset_meta",
        "oxleaf_asset_derivatives",
    ] {
        let column = if table == "oxleaf_assets" {
            "id"
        } else {
            "asset_id"
        };
        let rows = app
            .database()
            .query(
                &format!("SELECT * FROM {table} WHERE {column} = $1"),
                &[json!(banner)],
            )
            .await;
        assert!(rows.is_empty(), "{table}: {rows:?}");
    }
    for key in &hidden {
        assert_eq!(
            crate::assets_support::size_of(&app, key).await,
            None,
            "{key}"
        );
    }
    assert_eq!(app.database().count("oxleaf_asset_garbage").await, 0);
}

#[laravel::test]
async fn ac_ast_67_emptying_the_trash_purges_the_banner() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let banner = app.id("asset.oldBanner").to_string();
    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");
    let original = format!(
        "_trash/{}/{banner}/old-banner.jpg",
        row["trash_token"].as_str().expect("a token")
    );
    assert!(
        crate::assets_support::size_of(&app, &original)
            .await
            .is_some()
    );

    app.as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("ada empties the trash");

    assert!(crate::bin::trash_columns(&app, &banner).await.is_none());
    assert_eq!(crate::assets_support::size_of(&app, &original).await, None);
    let error = crate::bin::asset_restore(&app.as_user("ada"), &banner)
        .await
        .expect_err("purged");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
}

#[laravel::test]
async fn ac_ast_68_a_failed_object_delete_is_left_to_the_sweep() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let banner = app.id("asset.oldBanner").to_string();
    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");
    let token = row["trash_token"].as_str().expect("a token").to_owned();
    let hidden: Vec<String> = crate::bin::live_keys(&app, &banner)
        .await
        .iter()
        .map(|key| crate::bin::hidden(&token, key))
        .collect();
    app.asset_faults()
        .fail_next(oxleaf::asset::testing::DiskOp::Delete);

    app.as_user("ada")
        .dispatch_json("trash_empty", json!({}))
        .await
        .expect("the purge succeeds");

    assert!(crate::bin::trash_columns(&app, &banner).await.is_none());
    assert_eq!(app.database().count("oxleaf_asset_garbage").await, 1);
    app.run_scheduler().await;
    assert_eq!(app.database().count("oxleaf_asset_garbage").await, 0);
    for key in &hidden {
        assert_eq!(
            crate::assets_support::size_of(&app, key).await,
            None,
            "{key}"
        );
    }
}

#[laravel::test]
async fn ac_ast_69_an_interrupted_move_is_finished_by_the_sweep() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let live = crate::bin::live_keys(&app, &office).await;
    app.asset_faults()
        .fail_next(oxleaf::asset::testing::DiskOp::Rename);

    crate::bin::asset_delete(&app.as_user("ada"), &office)
        .await
        .expect("the delete succeeds");

    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert!(!crate::assets_support::truthy(&row["objects_in_trash"]));
    app.run_scheduler().await;
    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    for key in &live {
        assert_eq!(
            crate::assets_support::size_of(&app, key).await,
            None,
            "{key}"
        );
    }
}

#[laravel::test]
async fn a_restore_after_a_half_finished_move_to_the_trash_brings_every_object_back() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let live = crate::bin::live_keys(&app, &office).await;
    assert!(live.len() >= 2, "the original and a derivative: {live:?}");
    // The move to the trash stops at the second object: the original is under the trash prefix,
    // the others are still at their live keys.
    app.asset_faults()
        .fail_next_on(oxleaf::asset::testing::DiskOp::Rename, &live[1]);
    crate::bin::asset_delete(&app.as_user("ada"), &office)
        .await
        .expect("the delete succeeds");
    let token = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row")["trash_token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let original = crate::bin::hidden(&token, &live[0]);
    assert!(
        crate::assets_support::size_of(&app, &original)
            .await
            .is_some(),
        "{original}"
    );

    crate::bin::asset_restore(&app.as_user("ada"), &office)
        .await
        .expect("the restore succeeds");
    app.run_scheduler().await;

    for key in &live {
        assert!(
            crate::assets_support::size_of(&app, key).await.is_some(),
            "{key} is back"
        );
        let hidden = crate::bin::hidden(&token, key);
        assert_eq!(
            crate::assets_support::size_of(&app, &hidden).await,
            None,
            "{hidden}"
        );
    }
    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert!(!crate::assets_support::truthy(&row["objects_in_trash"]));
    assert_eq!(row["trash_token"], Value::Null);
}

#[laravel::test]
async fn a_delete_after_a_half_finished_move_back_leaves_no_object_at_a_live_key() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let live = crate::bin::live_keys(&app, &office).await;
    assert!(live.len() >= 2, "the original and a derivative: {live:?}");
    crate::bin::asset_delete(&app.as_user("ada"), &office)
        .await
        .expect("the delete succeeds");
    let token = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row")["trash_token"]
        .as_str()
        .expect("a token")
        .to_owned();
    // The move back stops at the second object: the original is at its live key again, the others
    // are still under the trash prefix.
    app.asset_faults().fail_next_on(
        oxleaf::asset::testing::DiskOp::Rename,
        &crate::bin::hidden(&token, &live[1]),
    );
    crate::bin::asset_restore(&app.as_user("ada"), &office)
        .await
        .expect("the restore succeeds");
    assert!(
        crate::assets_support::size_of(&app, &live[0])
            .await
            .is_some(),
        "{}",
        live[0]
    );

    crate::bin::asset_delete(&app.as_user("ada"), &office)
        .await
        .expect("the second delete succeeds");
    app.run_scheduler().await;

    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    let token = row["trash_token"].as_str().expect("a token");
    for key in &live {
        assert_eq!(
            crate::assets_support::size_of(&app, key).await,
            None,
            "{key}"
        );
        let hidden = crate::bin::hidden(token, key);
        assert!(
            crate::assets_support::size_of(&app, &hidden)
                .await
                .is_some(),
            "{hidden}"
        );
    }
}

#[laravel::test]
async fn a_restore_while_the_move_to_the_trash_runs_brings_every_object_back() {
    use oxleaf::asset::testing::DiskOp;
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let live = crate::bin::live_keys(&app, &office).await;
    assert!(live.len() >= 2, "the original and a derivative: {live:?}");
    // The delete's move to the trash waits at its second object.
    let hold = app.asset_faults().hold_next_on(DiskOp::Rename, &live[1]);
    let held = || {
        app.asset_faults()
            .operations()
            .contains(&(DiskOp::Rename, live[1].clone()))
    };
    let ada = app.as_user("ada");

    let (deleted, (restored, token)) =
        tokio::join!(crate::bin::asset_delete(&ada, &office), async {
            for _ in 0..500 {
                if held() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            assert!(
                held(),
                "the move to the trash never reached its second object"
            );
            let token = crate::bin::trash_columns(&app, &office)
                .await
                .expect("the row")["trash_token"]
                .as_str()
                .expect("a token")
                .to_owned();
            let restore = crate::bin::asset_restore(&ada, &office);
            tokio::pin!(restore);
            // The restore either commits at once or waits for the move.
            let restored = tokio::select! {
                restored = &mut restore => Some(restored),
                () = tokio::time::sleep(std::time::Duration::from_secs(1)) => None,
            };
            hold.release();
            let restored = match restored {
                Some(restored) => restored,
                None => restore.await,
            };
            (restored, token)
        });
    deleted.expect("the delete succeeds");
    restored.expect("the restore succeeds");
    app.run_scheduler().await;

    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert_eq!(row["trashed_at"], Value::Null);
    assert_eq!(row["trash_token"], Value::Null);
    for key in &live {
        assert!(
            crate::assets_support::size_of(&app, key).await.is_some(),
            "{key} is at its live key"
        );
        let hidden = crate::bin::hidden(&token, key);
        assert_eq!(
            crate::assets_support::size_of(&app, &hidden).await,
            None,
            "{hidden}"
        );
    }
}

/// How long a test lets a write wait for a move whose disk call stalls: well above the move's time
/// budget of 2 seconds (assets.md 9.2 rule 5), and finite, so a move that holds its lock for as
/// long as the disk call hangs fails the test instead of hanging it.
const STALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Exercise the bucket move path with Laravel's storage fake. No network or credentials.
async fn fake_bucket() -> TestApp {
    TestApp::builder()
        .fixture(Fixture::Ux)
        .asset_disk(laravel::config::filesystems::S3Disk::new(
            "assets",
            "us-east-1",
        ))
        .fake_asset_disk()
        .build()
        .await
}

async fn wait_for_copy(app: &TestApp, key: &str) {
    use oxleaf::asset::testing::DiskOp;
    tokio::time::timeout(STALL_LIMIT, async {
        while !app
            .asset_faults()
            .operations()
            .contains(&(DiskOp::Rename, key.to_owned()))
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the move reaches the copy");
}

#[laravel::test]
async fn a_bucket_move_finishes_a_slow_original_without_restarting_it() {
    use oxleaf::asset::testing::DiskOp;
    let app = fake_bucket().await;
    let office = app.id("asset.office").to_string();
    let original = &crate::bin::live_keys(&app, &office).await[0];
    let bytes = bytes_of(&app, original).await.expect("seed bytes");
    let hold = app.asset_faults().hold_next_on(DiskOp::Rename, original);
    let ada = app.as_user("ada");

    let (deleted, ()) = tokio::join!(crate::bin::asset_delete(&ada, &office), async {
        wait_for_copy(&app, original).await;
        tokio::time::sleep(std::time::Duration::from_millis(2200)).await;
        hold.release();
    });
    deleted.expect("the delete succeeds");
    assert_eq!(
        app.asset_faults()
            .operations()
            .iter()
            .filter(|(op, key)| *op == DiskOp::Rename && key == original)
            .count(),
        1
    );
    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    let hidden = crate::bin::hidden(row["trash_token"].as_str().expect("a token"), original);
    assert_eq!(bytes_of(&app, original).await, None);
    assert_eq!(bytes_of(&app, &hidden).await, Some(bytes));
}

#[laravel::test]
async fn a_bucket_copy_finishing_after_a_restore_discards_only_its_obsolete_trash_key() {
    use oxleaf::asset::testing::DiskOp;
    let app = fake_bucket().await;
    let office = app.id("asset.office").to_string();
    let original = &crate::bin::live_keys(&app, &office).await[0];
    let bytes = bytes_of(&app, original).await.expect("seed bytes");
    let hold = app.asset_faults().hold_next_on(DiskOp::Rename, original);
    let ada = app.as_user("ada");
    let (deleted, hidden) = tokio::join!(crate::bin::asset_delete(&ada, &office), async {
        wait_for_copy(&app, original).await;
        let row = crate::bin::trash_columns(&app, &office)
            .await
            .expect("the row");
        let hidden = crate::bin::hidden(row["trash_token"].as_str().expect("a token"), original);
        tokio::time::timeout(STALL_LIMIT, crate::bin::asset_restore(&ada, &office))
            .await
            .expect("the slow copy holds no writer lock")
            .expect("the restore succeeds");
        hold.release();
        hidden
    });
    deleted.expect("the delete succeeds");

    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert_eq!(row["trash_token"], Value::Null);
    assert_eq!(bytes_of(&app, original).await, Some(bytes));
    assert_eq!(bytes_of(&app, &hidden).await, None);
}

#[laravel::test]
async fn a_bucket_copy_finishing_after_a_second_delete_does_not_expose_the_asset() {
    use oxleaf::asset::testing::DiskOp;
    let app = fake_bucket().await;
    let office = app.id("asset.office").to_string();
    let original = &crate::bin::live_keys(&app, &office).await[0];
    let bytes = bytes_of(&app, original).await.expect("seed bytes");
    let ada = app.as_user("ada");
    crate::bin::asset_delete(&ada, &office)
        .await
        .expect("trashed");
    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    let hidden = crate::bin::hidden(row["trash_token"].as_str().expect("a token"), original);
    let hold = app.asset_faults().hold_next_on(DiskOp::Rename, &hidden);
    let (restored, ()) = tokio::join!(crate::bin::asset_restore(&ada, &office), async {
        wait_for_copy(&app, &hidden).await;
        tokio::time::timeout(STALL_LIMIT, crate::bin::asset_delete(&ada, &office))
            .await
            .expect("the slow copy holds no writer lock")
            .expect("the second delete succeeds");
        hold.release();
    });
    restored.expect("the restore succeeds");

    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    assert_eq!(bytes_of(&app, original).await, None);
    assert_eq!(bytes_of(&app, &hidden).await, Some(bytes));
}

#[laravel::test]
async fn the_sweep_stops_after_one_stalled_bucket_delete_and_retries_next_time() {
    use oxleaf::asset::testing::DiskOp;
    let app = fake_bucket().await;
    let faults = app.asset_faults();
    let assets = [
        app.id("asset.office").to_string(),
        app.id("asset.unusedBanner").to_string(),
    ];
    let mut holds = Vec::new();
    for asset in &assets {
        let original = &crate::bin::live_keys(&app, asset).await[0];
        faults.fail_next_on(DiskOp::Rename, original);
        crate::bin::asset_delete(&app.as_user("ada"), asset)
            .await
            .expect("trashed");
        holds.push(faults.hold_next_on(DiskOp::Delete, original));
    }

    faults.clear();
    tokio::time::timeout(STALL_LIMIT, app.run_scheduler())
        .await
        .expect("the writer lock is bounded");
    drop(holds);
    assert_eq!(
        faults
            .operations()
            .iter()
            .filter(|(op, _)| *op == DiskOp::Rename)
            .count(),
        1,
        "the sweep must not acquire the writer lock for a second stalled delete"
    );
    for asset in &assets {
        let row = crate::bin::trash_columns(&app, asset)
            .await
            .expect("the row");
        assert!(!crate::assets_support::truthy(&row["objects_in_trash"]));
    }

    app.run_scheduler().await;
    for asset in &assets {
        let row = crate::bin::trash_columns(&app, asset)
            .await
            .expect("the row");
        assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    }
}

#[laravel::test]
async fn a_disk_call_that_stalls_holds_the_asset_of_a_move_for_its_time_budget_only() {
    use oxleaf::asset::testing::DiskOp;
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let live = crate::bin::live_keys(&app, &office).await;
    // The delete's move to the trash stalls at its first object, and the call never returns.
    let hold = app.asset_faults().hold_next_on(DiskOp::Rename, &live[0]);
    let held = || {
        app.asset_faults()
            .operations()
            .contains(&(DiskOp::Rename, live[0].clone()))
    };
    let ada = app.as_user("ada");

    let (deleted, restored) = tokio::join!(crate::bin::asset_delete(&ada, &office), async {
        for _ in 0..500 {
            if held() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(
            held(),
            "the move to the trash never reached its first object"
        );
        // A write of the same asset while the disk call still hangs.
        let restored =
            tokio::time::timeout(STALL_LIMIT, crate::bin::asset_restore(&ada, &office)).await;
        hold.release();
        restored
    });
    deleted.expect("the delete succeeds");
    restored
        .expect("the restore waited for as long as the disk call stalled")
        .expect("the restore succeeds");
    app.run_scheduler().await;

    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert_eq!(row["trashed_at"], Value::Null);
    assert_eq!(row["trash_token"], Value::Null);
    for key in &live {
        assert!(
            crate::assets_support::size_of(&app, key).await.is_some(),
            "{key} is at its live key"
        );
    }
}

#[laravel::test]
async fn a_move_that_runs_out_of_time_goes_on_in_a_new_transaction() {
    use oxleaf::asset::testing::DiskOp;
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let live = crate::bin::live_keys(&app, &office).await;
    assert!(live.len() >= 2, "the original and a derivative: {live:?}");
    // The move to the trash stalls at a derivative, after the original moved; the call never
    // returns, and the same rename tried again goes through.
    let hold = app.asset_faults().hold_next_on(DiskOp::Rename, &live[1]);

    let deleted = tokio::time::timeout(
        STALL_LIMIT,
        crate::bin::asset_delete(&app.as_user("ada"), &office),
    )
    .await;
    drop(hold);

    deleted
        .expect("the delete waited for as long as the disk call stalled")
        .expect("the delete succeeds");
    // No sweep ran: the move finished in the delete's own after-commit work.
    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    let token = row["trash_token"].as_str().expect("a token");
    for key in &live {
        assert_eq!(
            crate::assets_support::size_of(&app, key).await,
            None,
            "{key}"
        );
        let hidden = crate::bin::hidden(token, key);
        assert!(
            crate::assets_support::size_of(&app, &hidden)
                .await
                .is_some(),
            "{hidden}"
        );
    }
}

#[laravel::test]
async fn a_derivative_finished_while_its_asset_goes_to_the_trash_leaves_no_object_at_a_live_key() {
    use laravel::testing::RunsJobs as _;
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != oxleaf::testing::Db::Postgres {
        // On SQLite a write transaction holds the database's write lock from its start, so no
        // delete commits between the job's look at the trash and its rows.
        return;
    }
    let banner = app.id("asset.unusedBanner").to_string();
    let version = crate::bin::asset_get(&app, &banner)
        .await
        .expect("the banner")["version"]
        .clone();
    app.as_user("ada")
        .dispatch_json(
            "asset_update",
            json!({ "asset": banner, "base_version": version, "focal_point": { "x": 10, "y": 50 } }),
        )
        .await
        .expect("ada moves the focal point");
    let rows = crate::assets_support::derivative_rows(&app, &banner).await;
    assert!(
        rows.iter().any(|row| row["state"] == "pending"),
        "{rows:#?}"
    );
    // The job's last step writes the derivative rows: hold them, so the job waits there.
    let connection = app.database().connection().await;
    let hold = crate::bin::open_write(
        &connection,
        &[format!(
            "UPDATE oxleaf_asset_derivatives SET state = state WHERE asset_id = '{banner}'"
        )],
    )
    .await;
    let asset = banner.parse().expect("an asset id");
    let ada = app.as_user("ada");
    let waiting = &app;

    let (job, deleted) = tokio::join!(
        app.app()
            .job(oxleaf::asset::GenerateTransforms { asset })
            .attempt(1),
        async move {
            assert!(
                crate::bin::waited_for_locks(waiting, 1).await,
                "the job never reached its rows"
            );
            let delete = crate::bin::asset_delete(&ada, &banner);
            tokio::pin!(delete);
            // The delete either commits at once or waits for the job.
            let deleted = tokio::select! {
                deleted = &mut delete => Some(deleted),
                _ = crate::bin::waited_for_locks(waiting, 2) => None,
            };
            hold.commit().await.expect("the rows are let go");
            match deleted {
                Some(deleted) => deleted,
                None => delete.await,
            }
        }
    );
    connection.close().await;
    job.assert_succeeded();
    deleted.expect("the delete succeeds");
    app.run_scheduler().await;

    let banner = app.id("asset.unusedBanner").to_string();
    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    let rows = crate::assets_support::derivative_rows(&app, &banner).await;
    assert!(
        rows.iter().all(|row| row["state"] != "pending"),
        "{rows:#?}"
    );
    for key in crate::bin::live_keys(&app, &banner).await {
        assert_eq!(
            crate::assets_support::size_of(&app, &key).await,
            None,
            "{key}"
        );
    }
}

#[laravel::test]
async fn an_adhoc_size_whose_asset_went_to_the_trash_during_the_render_answers_404_and_stays_hidden()
 {
    use oxleaf::asset::testing::DiskOp;
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let asset = crate::assets_support::resolved(&app, &office, "demo-en").await;
    let url = crate::assets_support::adhoc(&app, &asset, oxleaf::asset::AdHoc::width(320))
        .await
        .expect("a URL");
    // The endpoint has rendered the size and waits at its put.
    let hold = app.asset_faults().hold_puts();
    let request = {
        let (app, url) = (app.clone(), url.clone());
        tokio::spawn(async move { crate::assets_support::get_on(&app, "demo-en", &url).await })
    };
    let prefix = format!("assets/{office}/");
    let waiting = || {
        app.asset_faults()
            .operations()
            .iter()
            .any(|(op, key)| *op == DiskOp::Put && key.starts_with(&prefix))
    };
    for _ in 0..600 {
        if waiting() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(waiting(), "the endpoint never reached its put");

    crate::bin::asset_delete(&app.as_user("ada"), &office)
        .await
        .expect("the delete succeeds");
    hold.release();
    let response = request.await.expect("the request finishes");

    assert_eq!(response.status, 404, "{}", response.text());
    let token = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row")["trash_token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let rows = crate::assets_support::adhoc_rows(&app, &office).await;
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert_eq!(rows[0]["state"], "ready", "{rows:#?}");
    let key = format!(
        "assets/{office}/{}",
        rows[0]["storage_key"].as_str().expect("a key")
    );
    let hidden = crate::bin::hidden(&token, &key);
    assert!(
        crate::assets_support::size_of(&app, &hidden)
            .await
            .is_some(),
        "{hidden}"
    );
    for key in crate::bin::live_keys(&app, &office).await {
        assert_eq!(
            crate::assets_support::size_of(&app, &key).await,
            None,
            "{key}"
        );
    }
}

#[laravel::test]
async fn a_size_made_for_an_asset_trashed_meanwhile_is_hidden_although_a_disk_call_stalls() {
    use oxleaf::asset::testing::DiskOp;
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let office = app.id("asset.office").to_string();
    let asset = crate::assets_support::resolved(&app, &office, "demo-en").await;
    let url = crate::assets_support::adhoc(&app, &asset, oxleaf::asset::AdHoc::width(320))
        .await
        .expect("a URL");
    // The endpoint has rendered the size and waits at its put.
    let hold = app.asset_faults().hold_puts();
    let request = {
        let (app, url) = (app.clone(), url.clone());
        tokio::spawn(async move { crate::assets_support::get_on(&app, "demo-en", &url).await })
    };
    let prefix = format!("assets/{office}/");
    let put = || {
        app.asset_faults()
            .operations()
            .into_iter()
            .find(|(op, key)| *op == DiskOp::Put && key.starts_with(&prefix))
            .map(|(_, key)| key)
    };
    for _ in 0..600 {
        if put().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let key = put().expect("the endpoint never reached its put");
    crate::bin::asset_delete(&app.as_user("ada"), &office)
        .await
        .expect("the delete succeeds");
    // The move of the new object under the trash prefix stalls, and the call never returns.
    let stall = app.asset_faults().hold_next_on(DiskOp::Rename, &key);
    hold.release();

    let response = tokio::time::timeout(STALL_LIMIT, request).await;
    drop(stall);

    let response = response
        .expect("the endpoint waited for as long as the disk call stalled")
        .expect("the request finishes");
    assert_eq!(response.status, 404, "{}", response.text());
    let row = crate::bin::trash_columns(&app, &office)
        .await
        .expect("the row");
    let token = row["trash_token"].as_str().expect("a token");
    assert_eq!(crate::assets_support::size_of(&app, &key).await, None);
    let hidden = crate::bin::hidden(token, &key);
    assert!(
        crate::assets_support::size_of(&app, &hidden)
            .await
            .is_some(),
        "{hidden}"
    );
}

#[laravel::test]
async fn a_derivative_made_on_demand_while_its_asset_goes_to_the_trash_stays_off_its_live_key() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != oxleaf::testing::Db::Postgres {
        // On SQLite a write transaction holds the database's write lock from its start, so no
        // delete commits between the endpoint's look at the trash and its row.
        return;
    }
    let banner = app.id("asset.unusedBanner").to_string();
    let version = crate::bin::asset_get(&app, &banner)
        .await
        .expect("the banner")["version"]
        .clone();
    app.as_user("ada")
        .dispatch_json(
            "asset_update",
            json!({ "asset": banner, "base_version": version, "focal_point": { "x": 10, "y": 50 } }),
        )
        .await
        .expect("ada moves the focal point");
    let resolved = crate::assets_support::resolved(&app, &banner, "demo-en").await;
    let url = resolved
        .transforms
        .values()
        .map(|transform| transform.src.clone())
        .find(|src| src.starts_with("/__oxleaf/assets/i/"))
        .unwrap_or_else(|| panic!("a derivative on demand: {resolved:#?}"));
    // The endpoint's last step writes the derivative's row: hold the rows, so it waits there.
    let connection = app.database().connection().await;
    let hold = crate::bin::open_write(
        &connection,
        &[format!(
            "UPDATE oxleaf_asset_derivatives SET state = state WHERE asset_id = '{banner}'"
        )],
    )
    .await;
    let ada = app.as_user("ada");
    let waiting = &app;

    let (response, deleted) = tokio::join!(
        crate::assets_support::get_on(&app, "demo-en", &url),
        async move {
            assert!(
                crate::bin::waited_for_locks(waiting, 1).await,
                "the endpoint never reached its row"
            );
            let delete = crate::bin::asset_delete(&ada, &banner);
            tokio::pin!(delete);
            // The delete either commits at once or waits for the endpoint.
            let deleted = tokio::select! {
                deleted = &mut delete => Some(deleted),
                _ = crate::bin::waited_for_locks(waiting, 2) => None,
            };
            hold.commit().await.expect("the rows are let go");
            match deleted {
                Some(deleted) => deleted,
                None => delete.await,
            }
        }
    );
    connection.close().await;
    assert!([302, 404].contains(&response.status), "{}", response.text());
    deleted.expect("the delete succeeds");
    app.run_scheduler().await;

    let banner = app.id("asset.unusedBanner").to_string();
    let row = crate::bin::trash_columns(&app, &banner)
        .await
        .expect("the row");
    assert!(crate::assets_support::truthy(&row["objects_in_trash"]));
    for key in crate::bin::live_keys(&app, &banner).await {
        assert_eq!(
            crate::assets_support::size_of(&app, &key).await,
            None,
            "{key}"
        );
    }
}

#[laravel::test]
async fn ac_ast_70_four_actions_take_an_asset_and_none_destroys_one() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let registry = app.resolve::<oxleaf::action::ActionRegistry>();

    let mut with_asset: Vec<&str> = registry
        .all()
        .iter()
        .filter(|entry| entry.input_schema["properties"].get("asset").is_some())
        .map(|entry| entry.meta.name)
        .collect();
    with_asset.sort_unstable();

    assert_eq!(
        with_asset,
        ["DeleteAsset", "MoveAsset", "RestoreAsset", "UpdateAsset"]
    );
    for name in ["PurgeAsset", "DestroyAsset"] {
        assert!(registry.by_name(name).is_none(), "{name}");
    }
}

#[laravel::test]
async fn ac_ast_75_the_content_agent_may_neither_delete_nor_restore_an_asset() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = crate::bin::asset_get(&app, "asset.office")
        .await
        .expect("office")["version"]
        .clone();
    let agent = app.as_token("token.contentAgent");

    let deleted = crate::bin::asset_delete(&agent, "asset.office")
        .await
        .expect_err("no delete scope");
    let restored = crate::bin::asset_restore(&agent, "asset.oldBanner")
        .await
        .expect_err("no delete scope");

    assert_eq!(deleted.kind, ErrorKind::PermissionDenied, "{deleted}");
    assert_eq!(restored.kind, ErrorKind::PermissionDenied, "{restored}");
    assert_eq!(
        crate::bin::asset_get(&app, "asset.office")
            .await
            .expect("office")["version"],
        before
    );
    assert!(
        crate::bin::trash_ids(&app, "ada")
            .await
            .contains(&app.id("asset.oldBanner").to_string())
    );
    assert_eq!(crate::publish::audit_count(&app).await, 10);
}
