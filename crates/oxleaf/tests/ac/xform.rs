//! XFORM: named image transforms, the derivative plan, the pipeline, the derivatives an upload
//! generates, the job and the command, the transform endpoint with its ad-hoc sizes, and the
//! resolved asset data of leaf props.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use image::{GenericImageView, ImageFormat};
use oxleaf::action::ErrorKind;
use oxleaf::asset::testing::DiskOp;
use oxleaf::asset::{
    AdHoc, AssetKind, AssetStore, Fit, FocalPoint, GenerateTransforms, ImportDerivatives,
    OutputFormat, Transform,
};
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::assets_support::{
    Uploaded, adhoc, adhoc_rows, bytes_of, contains, crop, decode, derivative_rows, entry, file,
    get_on, imports, jpeg_icc, key_matches, near, object_of, resolved, resolves, rows_of,
    signed_path_matches, site_of, size_of, sizes_in, truthy, uploads, url_of,
};
use crate::schemas::asset_lab;

/// "Given the schema `AssetLab`".
async fn lab() -> TestApp {
    asset_lab::builder().build().await
}

/// "`uma` uploads `name`" to the root folder.
async fn uma_uploads(app: &TestApp, name: &str) -> Uploaded {
    uploads(app, &app.as_user("uma"), name, "")
        .await
        .unwrap_or_else(|error| panic!("uma uploads {name}: {error}"))
}

/// `asset_get` as a user.
async fn asset_get(app: &TestApp, user: &str, asset: &str) -> Value {
    app.as_user(user)
        .read_json("asset_get", json!({ "asset": asset }))
        .await
        .unwrap_or_else(|error| panic!("asset_get as {user}: {error}"))
}

/// The message of an `AssetLab` app plus one registration that must fail to boot.
async fn boot_failure(configure: fn(&mut oxleaf::Oxleaf)) -> String {
    match asset_lab::with(configure).try_build().await {
        Ok(_) => panic!("the app booted"),
        Err(failure) => failure.message,
    }
}

/// Every derivative of an entry is `ready`.
fn all_ready(entry: &Value) -> bool {
    entry["derivatives"]
        .as_array()
        .expect("derivatives")
        .iter()
        .all(|derivative| derivative["state"] == "ready")
}

#[laravel::test]
async fn ac_xform_01_asset_get_lists_what_each_transform_declares() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;

    let asset = asset_get(&app, "uma", uploaded.id()).await;

    assert_eq!(
        entry(&asset, "cover")["declared"],
        json!({ "width": 300, "height": 200, "fit": "cover", "densities": [1, 2], "format": "auto" })
    );
    let w300 = &entry(&asset, "w300")["declared"];
    assert_eq!(w300["height"], Value::Null, "{w300}");
    assert_eq!(w300["fit"], Value::Null, "{w300}");
    assert_eq!(w300["width"], 300);
}

#[laravel::test]
async fn ac_xform_02_a_handle_that_is_not_a_type_handle_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("Card").width(600));
    })
    .await;

    assert!(
        message.contains("transform \"Card\": is not a valid handle"),
        "{message}"
    );
    assert!(message.contains("oxleaf: transform \"Card\":"), "{message}");
}

#[laravel::test]
async fn ac_xform_03_a_handle_registered_twice_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("cover").width(10));
    })
    .await;

    assert!(
        message.contains("transform \"cover\": is registered twice"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_xform_04_handles_starting_with_oxleaf_are_reserved() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("oxleaf-big").width(600));
    })
    .await;

    assert!(
        message.contains("handles starting with \"oxleaf-\" are reserved"),
        "{message}"
    );
    assert!(
        message.contains("oxleaf: transform \"oxleaf-big\":"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_xform_05_a_transform_without_a_size_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("empty"));
    })
    .await;

    assert!(
        message.contains("transform \"empty\": needs a width or a height"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_xform_06_a_width_of_4097_stops_the_boot_and_4096_boots() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("wide-load").width(4097));
    })
    .await;
    let booted = asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("wide-load").width(4096));
    })
    .try_build()
    .await;

    assert!(
        message.contains("width and height must be from 1 to 4096"),
        "{message}"
    );
    assert!(booted.is_ok(), "{:?}", booted.err().map(|f| f.message));
}

#[laravel::test]
async fn ac_xform_07_a_density_of_4_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("dense").width(100).densities([4]));
    })
    .await;

    assert!(
        message.contains("densities must be from 1 to 3"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_xform_08_a_fit_with_one_size_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("fitless").width(100).fit(Fit::Contain));
    })
    .await;

    assert!(
        message.contains("fit needs both a width and a height"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_xform_09_a_quality_of_0_stops_the_boot() {
    let message = boot_failure(|ox| {
        asset_lab::configure(ox);
        ox.transform(Transform::new("blurry").width(100).quality(0));
    })
    .await;

    assert!(
        message.contains("quality must be from 1 to 100"),
        "{message}"
    );
}

#[laravel::test]
async fn ac_xform_10_the_cover_jpegs_are_ready_when_create_asset_returns() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;

    let cover = rows_of(&rows, "cover", "jpeg");
    let found: Vec<(u64, u64)> = cover
        .iter()
        .map(|row| {
            (
                row["width"].as_u64().unwrap(),
                row["height"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(found, [(300, 200), (600, 400)], "{rows:#?}");
    for row in cover {
        assert_eq!(row["state"], "ready", "{row:?}");
        let image = decode(&object_of(&app, id, row).await, ImageFormat::Jpeg);
        assert_eq!(
            (u64::from(image.width()), u64::from(image.height())),
            (
                row["width"].as_u64().unwrap(),
                row["height"].as_u64().unwrap()
            )
        );
    }
}

#[laravel::test]
async fn ac_xform_11_width_only_and_height_only_follow_the_aspect_ratio() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;

    let asset = asset_get(&app, "uma", uploaded.id()).await;

    assert_eq!(
        sizes_in(entry(&asset, "w300"), "jpeg"),
        [(300, 225), (600, 450)]
    );
    assert_eq!(
        sizes_in(entry(&asset, "h200"), "jpeg"),
        [(267, 200), (533, 400)]
    );
}

#[laravel::test]
async fn ac_xform_12_contain_fits_inside_the_box() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;

    let asset = asset_get(&app, "uma", uploaded.id()).await;

    assert_eq!(
        sizes_in(entry(&asset, "box"), "jpeg"),
        [(300, 225), (600, 450)]
    );
}

#[laravel::test]
async fn ac_xform_13_an_image_is_never_upscaled() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;

    let asset = asset_get(&app, "uma", uploaded.id()).await;

    assert_eq!(sizes_in(entry(&asset, "big"), "jpeg"), [(800, 600)]);
    let banner = entry(&asset, "banner");
    assert_eq!(sizes_in(banner, "jpeg"), [(800, 400)]);
    assert_eq!(
        banner["crop"],
        json!({ "x": 0, "y": 100, "width": 800, "height": 400 })
    );
}

#[laravel::test]
async fn ac_xform_14_the_strip_crops_around_the_focal_point() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.png").await;
    let id = uploaded.id();

    let asset = asset_get(&app, "uma", id).await;
    let rows = derivative_rows(&app, id).await;

    assert_eq!(crop(entry(&asset, "strip")), (300, 0, 200, 600));
    let strip = rows_of(&rows, "strip", "png");
    assert_eq!(strip.len(), 1, "{rows:#?}");
    let image = decode(&object_of(&app, id, strip[0]).await, ImageFormat::Png).to_rgb8();
    assert_eq!(image.dimensions(), (100, 300));
    for (x, y, expected) in [
        (10, 20, [255, 0, 0]),
        (90, 20, [0, 255, 0]),
        (10, 280, [0, 0, 255]),
        (90, 280, [255, 255, 255]),
    ] {
        let found = image.get_pixel(x, y).0;
        assert!(near(&found, &expected, 2), "({x}, {y}): {found:?}");
    }
}

#[laravel::test]
async fn ac_xform_16_the_hero_image_has_its_crops_and_sizes_all_ready() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();

    let asset = asset_get(&app, "ada", &hero).await;

    let cases = [
        ("card", (0, 0, 2400, 1600), vec![(600, 400), (1200, 800)]),
        ("square", (400, 0, 1600, 1600), vec![(400, 400), (800, 800)]),
        (
            "wide",
            (0, 240, 2400, 1000),
            vec![(1200, 500), (2400, 1000)],
        ),
    ];
    for (transform, expected_crop, expected_sizes) in cases {
        let found = entry(&asset, transform);
        assert_eq!(crop(found), expected_crop, "{transform}");
        assert_eq!(sizes_in(found, "jpeg"), expected_sizes, "{transform}");
        assert!(all_ready(found), "{found:#}");
    }
}

#[laravel::test]
async fn ac_xform_17_the_team_photo_crops_follow_its_focal_point() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.id("asset.teamAda").to_string();

    let asset = asset_get(&app, "ada", &ada).await;

    let card = entry(&asset, "card");
    assert_eq!(crop(card), (0, 80, 800, 533));
    assert_eq!(sizes_in(card, "jpeg"), [(600, 400), (800, 533)]);
    let wide = entry(&asset, "wide");
    assert_eq!(crop(wide), (0, 140, 800, 333));
    assert_eq!(sizes_in(wide, "jpeg"), [(800, 333)]);
}

#[laravel::test]
async fn ac_xform_18_the_key_carries_the_spec_hash_and_the_row_the_size() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;

    let row = rows_of(&rows, "cover", "jpeg")
        .into_iter()
        .find(|row| row["width"] == 300 && row["height"] == 200)
        .expect("the 300 × 200 JPEG of cover");
    let key = row["storage_key"].as_str().expect("a key");
    let hash = key
        .strip_prefix("t/cover/300x200-")
        .and_then(|rest| rest.strip_suffix(".jpg"))
        .unwrap_or_else(|| panic!("{key}"));
    assert_eq!(hash.len(), 16, "{key}");
    assert!(
        hash.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{key}"
    );
    assert_eq!(row["spec_hash"], hash);
    let size = size_of(&app, &format!("assets/{id}/{key}")).await;
    assert_eq!(size, row["size"].as_u64(), "{row:?}");
    assert!(size.is_some_and(|size| size > 0));
}

#[laravel::test]
async fn ac_xform_19_the_thumbnail_is_a_ready_row_and_the_thumbnail_url() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();

    let rows = derivative_rows(&app, &id).await;

    let thumbs: Vec<_> = rows
        .iter()
        .filter(|row| row["transform"] == "oxleaf-thumb")
        .collect();
    assert_eq!(thumbs.len(), 1, "{rows:#?}");
    let thumb = thumbs[0];
    assert_eq!(thumb["state"], "ready");
    assert_eq!(
        (thumb["width"].as_u64(), thumb["height"].as_u64()),
        (Some(480), Some(360))
    );
    let key = format!(
        "assets/{id}/{}",
        thumb["storage_key"].as_str().expect("a key")
    );
    let expected = app
        .scope(async move || AssetStore::current().await.url(&key).await)
        .await
        .expect("a URL");
    assert_eq!(uploaded.asset()["thumbnail_url"], expected);
    let asset = asset_get(&app, "uma", &id).await;
    assert_eq!(asset["thumbnail_url"], expected);
}

#[laravel::test]
async fn ac_xform_25_derivatives_carry_no_exif_and_follow_the_orientation() {
    let app = lab().await;
    let gps = uma_uploads(&app, "gps.jpg").await;
    let rotated = uma_uploads(&app, "rotated.jpg").await;

    let rows = derivative_rows(&app, gps.id()).await;
    assert!(!rows.is_empty());
    for row in &rows {
        let bytes = object_of(&app, gps.id(), row).await;
        assert!(!contains(&bytes, b"Exif"), "{row:?}");
    }
    let asset = asset_get(&app, "uma", rotated.id()).await;
    assert_eq!(
        sizes_in(entry(&asset, "w300"), "jpeg"),
        [(300, 450), (400, 600)]
    );
    let rows = derivative_rows(&app, rotated.id()).await;
    let w300 = rows_of(&rows, "w300", "jpeg");
    let image = decode(
        &object_of(&app, rotated.id(), w300[0]).await,
        ImageFormat::Jpeg,
    );
    assert_eq!(image.dimensions(), (300, 450));
}

#[laravel::test]
async fn ac_xform_26_a_derivative_keeps_the_icc_profile_of_the_source() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "icc.jpg").await;
    let id = uploaded.id();
    let embedded = jpeg_icc(&file("icc.jpg")).expect("icc.jpg embeds a profile");

    let rows = derivative_rows(&app, id).await;

    let row = rows_of(&rows, "w300", "jpeg")
        .into_iter()
        .find(|row| row["width"] == 300 && row["height"] == 225)
        .expect("the 300 × 225 JPEG of w300");
    let profile = jpeg_icc(&object_of(&app, id, row).await);
    assert_eq!(profile.as_deref(), Some(embedded.as_slice()));
}

#[laravel::test]
async fn ac_xform_27_a_png_derivative_keeps_the_alpha_channel() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "alpha.png").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;

    let row = rows_of(&rows, "cover", "png")
        .into_iter()
        .find(|row| row["width"] == 300 && row["height"] == 200)
        .expect("the 300 × 200 PNG of cover");
    let image = decode(&object_of(&app, id, row).await, ImageFormat::Png);
    assert!(image.color().has_alpha(), "{:?}", image.color());
    let image = image.to_rgba8();
    assert_eq!(image.get_pixel(10, 10).0[3], 0);
    assert_eq!(image.get_pixel(290, 10).0[3], 255);
}

#[laravel::test]
async fn ac_xform_28_a_jpeg_of_an_alpha_source_is_flattened_onto_white() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "alpha.png").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;

    let flat: Vec<_> = rows
        .iter()
        .filter(|row| row["transform"] == "jpeg-flat")
        .collect();
    assert_eq!(flat.len(), 1, "{rows:#?}");
    assert_eq!(flat[0]["format"], "jpeg");
    let bytes = object_of(&app, id, flat[0]).await;
    let image = decode(&bytes, ImageFormat::Jpeg).to_rgb8();
    assert_eq!(image.dimensions(), (200, 200));
    let pixel = image.get_pixel(10, 10).0;
    assert!(pixel.iter().all(|channel| *channel >= 250), "{pixel:?}");
}

#[laravel::test]
async fn a_transform_quality_replaces_the_jpeg_quality_and_the_hash() {
    let app = asset_lab::with(|ox| {
        asset_lab::configure(ox);
        ox.transform(
            Transform::new("soft")
                .width(200)
                .format(OutputFormat::Jpeg)
                .quality(30),
        );
    })
    .build()
    .await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;

    let soft = rows_of(&rows, "soft", "jpeg");
    let flat = rows_of(&rows, "jpeg-flat", "jpeg");
    assert_eq!((soft.len(), flat.len()), (2, 1), "{rows:#?}");
    let small = soft[0];
    assert_eq!(
        (small["width"].as_u64(), flat[0]["width"].as_u64()),
        (Some(200), Some(200))
    );
    assert!(!truthy(&small["lossless"]));
    let soft_bytes = object_of(&app, id, small).await;
    let flat_bytes = object_of(&app, id, flat[0]).await;
    assert!(
        soft_bytes.len() < flat_bytes.len(),
        "quality 30 is smaller than 80"
    );
    assert_ne!(small["spec_hash"], flat[0]["spec_hash"]);
}

#[laravel::test]
async fn transforms_lists_the_registered_ones_in_order_without_the_thumbnail() {
    let app = lab().await;

    let handles: Vec<&str> = app
        .scope(async || oxleaf::asset::transforms())
        .await
        .iter()
        .map(Transform::handle)
        .collect();

    assert_eq!(
        handles,
        [
            "cover",
            "w300",
            "h200",
            "box",
            "big",
            "banner",
            "strip",
            "png-only",
            "jpeg-flat",
            "webp-only"
        ]
    );
}

#[laravel::test]
async fn an_import_records_its_derivatives_ready_with_all_and_pending_with_skip() {
    let app = asset_lab::builder().fake_asset_disk().build().await;

    let all = imports(&app, "quad.jpg", ImportDerivatives::All).await;
    let ready = derivative_rows(&app, &all).await;
    app.asset_faults().clear();
    let skipped = imports(&app, "quad.png", ImportDerivatives::Skip).await;
    let pending = derivative_rows(&app, &skipped).await;

    assert!(!ready.is_empty());
    assert!(
        ready.iter().all(|row| row["state"] == "ready"),
        "{ready:#?}"
    );
    for row in &ready {
        assert!(!object_of(&app, &all, row).await.is_empty());
    }
    assert!(!pending.is_empty());
    for row in &pending {
        assert_eq!(row["state"], "pending", "{row:?}");
        assert_eq!(row["size"], Value::Null, "{row:?}");
    }
    let puts: Vec<_> = app
        .asset_faults()
        .operations()
        .into_iter()
        .filter(|(op, _)| *op == oxleaf::asset::testing::DiskOp::Put)
        .collect();
    assert_eq!(puts.len(), 1, "only the original: {puts:?}");
}

/// The `spec_hash` of every derivative row of a transform.
fn hashes_of(rows: &[serde_json::Map<String, Value>], transform: &str) -> Vec<String> {
    let mut hashes: Vec<String> = rows
        .iter()
        .filter(|row| row["transform"] == transform)
        .map(|row| row["spec_hash"].as_str().expect("a spec hash").to_owned())
        .collect();
    hashes.sort();
    hashes
}

/// The full keys (`assets/{id}/{storage_key}`) of every derivative row of the given transforms.
fn keys_of(
    rows: &[serde_json::Map<String, Value>],
    asset: &str,
    transforms: &[&str],
) -> Vec<String> {
    let mut keys: Vec<String> = rows
        .iter()
        .filter(|row| {
            transforms
                .iter()
                .any(|transform| row["transform"] == *transform)
        })
        .map(|row| {
            format!(
                "assets/{asset}/{}",
                row["storage_key"].as_str().expect("a storage key")
            )
        })
        .collect();
    keys.sort();
    keys
}

/// The keys in `oxleaf_asset_garbage`, sorted.
async fn garbage(app: &TestApp) -> Vec<String> {
    let mut keys: Vec<String> = app
        .database()
        .query("SELECT storage_key FROM oxleaf_asset_garbage", &[])
        .await
        .into_iter()
        .map(|row| row["storage_key"].as_str().expect("a key").to_owned())
        .collect();
    keys.sort();
    keys
}

/// "`user` dispatches `UpdateAsset` on `asset` with `focal_point` `{x, y}`" at its current version.
async fn moves_focal_point(app: &TestApp, user: &str, asset: &str, x: u8, y: u8) {
    let version = asset_get(app, user, asset).await["version"].clone();
    app.as_user(user)
        .dispatch_json(
            "asset_update",
            json!({ "asset": asset, "base_version": version, "focal_point": { "x": x, "y": y } }),
        )
        .await
        .unwrap_or_else(|error| panic!("{user} moves the focal point: {error}"));
}

/// One attempt of `GenerateTransforms` for an asset with the framework's `app.job`.
async fn generate(app: &TestApp, asset: &str, attempt: u32) -> laravel::testing::TestJobResult {
    use laravel::testing::RunsJobs as _;
    let asset = asset.parse().expect("an asset id");
    app.app()
        .job(GenerateTransforms { asset })
        .attempt(attempt)
        .await
}

/// The puts the asset disk recorded.
fn puts(app: &TestApp) -> Vec<String> {
    app.asset_faults()
        .operations()
        .into_iter()
        .filter(|(op, _)| *op == DiskOp::Put)
        .map(|(_, key)| key)
        .collect()
}

/// `AssetLab` without the transform `cover`.
fn lab_without_cover(ox: &mut oxleaf::Oxleaf) {
    asset_lab::sites_types_and_roles(ox);
    ox.assets(|assets| {
        assets.allow(asset_lab::allowed());
    });
    for transform in asset_lab::transform_list()
        .into_iter()
        .filter(|transform| transform.handle() != "cover")
    {
        ox.transform(transform);
    }
}

/// `AssetLab` plus `Transform::new("extra").width(150)`.
fn lab_with_extra(ox: &mut oxleaf::Oxleaf) {
    asset_lab::configure(ox);
    ox.transform(Transform::new("extra").width(150));
}

#[laravel::test]
async fn ac_xform_15_a_new_focal_point_regenerates_the_strip_around_it() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.png").await;
    let id = uploaded.id().to_owned();

    moves_focal_point(&app, "uma", &id, 100, 50).await;
    let ran = app.run_queue().await;

    assert!(ran >= 1, "a queued job ran");
    let asset = asset_get(&app, "uma", &id).await;
    assert_eq!(crop(entry(&asset, "strip")).0, 600);
    let rows = derivative_rows(&app, &id).await;
    let strip = rows_of(&rows, "strip", "png");
    assert_eq!(strip.len(), 1, "{rows:#?}");
    assert_eq!(strip[0]["state"], "ready", "{:?}", strip[0]);
    let image = decode(&object_of(&app, &id, strip[0]).await, ImageFormat::Png).to_rgb8();
    assert_eq!(image.dimensions(), (100, 300));
    for (x, y, expected) in [(10, 20, [0, 255, 0]), (10, 280, [255, 255, 255])] {
        let found = image.get_pixel(x, y).0;
        assert!(near(&found, &expected, 2), "({x}, {y}): {found:?}");
    }
}

#[laravel::test]
async fn ac_xform_20_a_new_focal_point_replans_the_crops_that_move() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();
    let before = derivative_rows(&app, &hero).await;
    assert!(garbage(&app).await.is_empty());

    moves_focal_point(&app, "ada", &hero, 53, 50).await;

    let after = derivative_rows(&app, &hero).await;
    assert_eq!(hashes_of(&after, "card"), hashes_of(&before, "card"));
    assert_eq!(hashes_of(&after, "card").len(), 2);
    for transform in ["square", "wide"] {
        let (old, new) = (hashes_of(&before, transform), hashes_of(&after, transform));
        assert_eq!(new.len(), 2, "{transform}: {after:#?}");
        assert!(
            new.iter().all(|hash| !old.contains(hash)),
            "{transform}: {old:?} -> {new:?}"
        );
    }
    let asset = asset_get(&app, "ada", &hero).await;
    assert_eq!(crop(entry(&asset, "square")), (424, 0, 1600, 1600));
    assert_eq!(crop(entry(&asset, "wide")), (0, 300, 2400, 1000));
    assert_eq!(
        garbage(&app).await,
        keys_of(&before, &hero, &["square", "wide"])
    );
}

#[laravel::test]
async fn ac_xform_21_the_jobs_write_the_new_crops_and_the_sweep_deletes_the_old_ones() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();
    let before = derivative_rows(&app, &hero).await;
    let replaced = keys_of(&before, &hero, &["square", "wide"]);
    moves_focal_point(&app, "ada", &hero, 53, 50).await;
    for key in &replaced {
        assert!(size_of(&app, key).await.is_some(), "{key} exists before");
    }

    app.run_queue().await;
    app.run_scheduler().await;

    let asset = asset_get(&app, "ada", &hero).await;
    for transform in ["square", "wide"] {
        assert!(all_ready(entry(&asset, transform)), "{asset:#}");
    }
    let after = derivative_rows(&app, &hero).await;
    for row in after
        .iter()
        .filter(|row| row["transform"] == "square" || row["transform"] == "wide")
    {
        assert_eq!(row["state"], "ready", "{row:?}");
        assert!(!object_of(&app, &hero, row).await.is_empty());
    }
    assert!(garbage(&app).await.is_empty());
    for key in &replaced {
        assert_eq!(size_of(&app, key).await, None, "{key}");
    }
}

#[laravel::test]
async fn a_job_that_finishes_after_a_new_focal_point_leaves_no_object_behind() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();
    // The first new focal point leaves the crops `pending` for the job.
    moves_focal_point(&app, "ada", &hero, 53, 50).await;
    let rendered = keys_of(
        &derivative_rows(&app, &hero).await,
        &hero,
        &["square", "wide"],
    );
    assert!(!rendered.is_empty());
    let hold = app.asset_faults().hold_puts();
    let reached = || puts(&app).iter().any(|key| rendered.contains(key));

    let (job, ()) = tokio::join!(generate(&app, &hero, 1), async {
        for _ in 0..600 {
            if reached() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(reached(), "the job never reached its first put");
        // A second new focal point while the job renders: the rows it renders for go, and their
        // keys go to the garbage table.
        moves_focal_point(&app, "ada", &hero, 10, 10).await;
        let waiting = garbage(&app).await;
        for key in &rendered {
            assert!(waiting.contains(key), "{key} waits for the sweep");
        }
        hold.release();
    });
    job.assert_succeeded();
    app.run_scheduler().await;

    for key in &rendered {
        assert_eq!(size_of(&app, key).await, None, "{key} is left behind");
    }
    assert!(garbage(&app).await.is_empty(), "{:?}", garbage(&app).await);
}

#[laravel::test]
async fn ac_xform_22_running_the_job_again_writes_nothing() {
    let app = asset_lab::builder().fake_asset_disk().build().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();
    app.run_queue().await;
    let rows = derivative_rows(&app, &id).await;
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| row["state"] == "ready"), "{rows:#?}");
    app.asset_faults().clear();

    generate(&app, &id, 1).await.assert_succeeded();

    assert!(puts(&app).is_empty(), "{:?}", puts(&app));
    assert_eq!(derivative_rows(&app, &id).await, rows);
}

#[laravel::test]
async fn ac_xform_24_a_disk_error_fails_the_attempt_and_the_retry_finishes() {
    let app = asset_lab::builder().fake_asset_disk().build().await;
    let id = imports(&app, "quad.jpg", ImportDerivatives::Skip).await;
    app.asset_faults().fail_next(DiskOp::Put);

    let first = generate(&app, &id, 1).await;

    first.assert_failed();
    let rows = derivative_rows(&app, &id).await;
    assert!(rows.iter().all(|row| row["state"] != "failed"), "{rows:#?}");
    assert!(
        rows.iter().any(|row| row["state"] == "pending"),
        "{rows:#?}"
    );

    generate(&app, &id, 2).await.assert_succeeded();

    let rows = derivative_rows(&app, &id).await;
    assert!(!rows.is_empty());
    for row in &rows {
        assert_eq!(row["state"], "ready", "{row:?}");
        assert!(!object_of(&app, &id, row).await.is_empty());
    }
}

#[laravel::test]
async fn ac_xform_29_the_command_generates_the_pending_derivatives_in_its_process() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let id = imports(&app, "quad.jpg", ImportDerivatives::Skip).await;
    let rows = derivative_rows(&app, &id).await;
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| row["state"] == "pending"));

    let output = app
        .bin("starter")
        .args(&["oxleaf:assets:transforms", "--sync"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let lines: Vec<&str> = output.stdout.lines().collect();
    let generated = format!("generated: {}", rows.len());
    assert!(lines.contains(&generated.as_str()), "{output:?}");
    assert!(lines.contains(&"failed: 0"), "{output:?}");
    let rows = derivative_rows(&app, &id).await;
    for row in &rows {
        assert_eq!(row["state"], "ready", "{row:?}");
        assert!(!object_of(&app, &id, row).await.is_empty());
    }
}

#[laravel::test]
async fn ac_xform_30_prune_deletes_the_rows_and_objects_of_a_removed_transform() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();
    let rows = derivative_rows(&app, &id).await;
    let cover = keys_of(&rows, &id, &["cover"]);
    assert_eq!(cover.len(), 2, "{rows:#?}");
    for key in &cover {
        assert!(size_of(&app, key).await.is_some(), "{key}");
    }
    let rebuilt = TestApp::builder()
        .configure(lab_without_cover)
        .reuse(&app.store())
        .build()
        .await;

    let output = rebuilt
        .command(&["oxleaf:assets:transforms", "--prune"])
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let pruned = format!("pruned: {}", cover.len());
    assert!(
        output.stdout.lines().any(|line| line == pruned),
        "{output:?}"
    );
    let rows = derivative_rows(&rebuilt, &id).await;
    assert!(
        rows.iter().all(|row| row["transform"] != "cover"),
        "{rows:#?}"
    );
    assert!(!rows.is_empty());
    for key in &cover {
        assert_eq!(size_of(&rebuilt, key).await, None, "{key}");
    }
}

#[laravel::test]
async fn ac_xform_31_the_command_plans_a_new_transform_and_the_jobs_generate_it() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();
    let rebuilt = TestApp::builder()
        .configure(lab_with_extra)
        .reuse(&app.store())
        .build()
        .await;

    let output = rebuilt.command(&["oxleaf:assets:transforms"]).await;
    let ran = rebuilt.run_queue().await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let rows = derivative_rows(&rebuilt, &id).await;
    let extra: Vec<_> = rows
        .iter()
        .filter(|row| row["transform"] == "extra")
        .collect();
    let planned = format!("planned: {}", extra.len());
    assert!(
        output.stdout.lines().any(|line| line == planned),
        "{output:?}"
    );
    assert_eq!(ran, 1);
    let jpeg = rows_of(&rows, "extra", "jpeg");
    let found: Vec<(u64, u64)> = jpeg
        .iter()
        .map(|row| {
            (
                row["width"].as_u64().unwrap(),
                row["height"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(found, [(150, 113), (300, 225)], "{rows:#?}");
    for row in jpeg {
        assert_eq!(row["state"], "ready", "{row:?}");
    }
}

#[laravel::test]
async fn an_upload_records_no_job_when_every_derivative_is_ready() {
    let app = lab().await;
    uma_uploads(&app, "quad.jpg").await;

    assert_eq!(app.run_queue().await, 0);
}

#[laravel::test]
async fn an_upload_whose_derivatives_stay_pending_records_one_job_that_writes_them() {
    let app = asset_lab::builder().fake_asset_disk().build().await;
    let bytes = file("quad.jpg");
    let ticket = crate::assets_support::ticket(&app.as_user("uma"), "quad.jpg", bytes.len(), "")
        .await
        .expect("a ticket");
    let response = crate::assets_support::put(&app, &ticket, bytes).await;
    assert_eq!(response.status, 204, "{}", response.text());
    // The first derivative's put fails, so it and every later one stay pending.
    app.asset_faults().fail_next(DiskOp::Put);
    let output = app
        .as_user("uma")
        .dispatch_json("asset_create", json!({ "upload": ticket["upload"] }))
        .await
        .expect("the asset is created");
    let id = output["asset"]["id"].as_str().expect("an id").to_owned();
    let rows = derivative_rows(&app, &id).await;
    assert!(
        rows.iter().all(|row| row["state"] == "pending"),
        "{rows:#?}"
    );

    assert_eq!(app.run_queue().await, 1);

    let rows = derivative_rows(&app, &id).await;
    assert!(rows.iter().all(|row| row["state"] == "ready"), "{rows:#?}");
    assert_eq!(app.run_queue().await, 0);
}

#[laravel::test]
async fn a_reset_forgets_the_recorded_jobs() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();
    moves_focal_point(&app, "ada", &hero, 53, 50).await;

    let response = app.request("POST", "/__oxleaf/test/reset").send().await;

    assert_eq!(response.status, 204, "{}", response.text());
    assert_eq!(app.run_queue().await, 0);
}

#[laravel::test]
async fn a_served_binary_runs_the_job_in_the_request_after_the_commit() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();
    let version = asset_get(&app, "ada", &hero).await["version"].to_string();

    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:asset:update",
            "--as",
            "ada@oxleaf.test",
            "--asset",
            &hero,
            "--base-version",
            &version,
            "--focal-point",
            r#"{"x":53,"y":50}"#,
        ])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let asset = asset_get(&app, "ada", &hero).await;
    assert_eq!(crop(entry(&asset, "square")), (424, 0, 1600, 1600));
    for transform in ["card", "square", "wide"] {
        assert!(all_ready(entry(&asset, transform)), "{asset:#}");
    }
    assert_eq!(app.run_queue().await, 0, "the binary queued nothing here");
}

/// `APP_KEY` `k1` and `k2` of AC-XFORM-53.
const K1: &str = "base64:b3hsZWFmLXRyYW5zZm9ybS1rZXktb25lLTAxMjM0NTY=";
const K2: &str = "base64:b3hsZWFmLXRyYW5zZm9ybS1rZXktdHdvLTAxMjM0NTY=";

/// The ad-hoc URL of `spec` for an asset resolved for `site`.
async fn adhoc_for(app: &TestApp, id: &str, site: &str, spec: AdHoc) -> String {
    let asset = resolved(app, id, site).await;
    adhoc(app, &asset, spec)
        .await
        .unwrap_or_else(|error| panic!("adhoc_url: {error}"))
}

/// The object a redirect leads to: the derivative of `asset` whose disk URL is the `Location`.
async fn object_at(app: &TestApp, asset: &str, location: &str) -> Vec<u8> {
    for row in derivative_rows(app, asset).await {
        let key = format!("assets/{asset}/{}", row["storage_key"].as_str().unwrap());
        if url_of(app, &key).await == location {
            return bytes_of(app, &key).await.expect("the object exists");
        }
    }
    panic!("no derivative of {asset} is at {location}");
}

/// A redirect: its status must be 302; returns its `Location`.
fn location(response: &oxleaf::testing::TestResponse) -> String {
    assert_eq!(response.status, 302, "{}", response.text());
    response.header("location").expect("a Location").to_owned()
}

/// The disk's base URL: the URL of a key without the key.
async fn disk_base(app: &TestApp) -> String {
    url_of(app, "assets")
        .await
        .strip_suffix("assets")
        .expect("the URL ends with its key")
        .to_owned()
}

/// The candidates of a `srcset`.
fn candidates(srcset: &str) -> Vec<&str> {
    srcset.split(", ").collect()
}

#[laravel::test]
async fn ac_xform_32_adhoc_url_signs_a_root_relative_url() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let url = adhoc_for(&app, id, "lab-en", AdHoc::width(500)).await;

    assert!(signed_path_matches(&url, id, "w500.jpg"), "{url}");
}

#[laravel::test]
async fn ac_xform_33_the_first_request_generates_the_size_and_redirects_to_it() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();
    let url = adhoc_for(&app, id, "lab-en", AdHoc::width(500)).await;

    let response = get_on(&app, "lab-en", &url).await;

    let location = location(&response);
    assert_eq!(
        response.header("cache-control"),
        Some("public, max-age=300")
    );
    let rows = adhoc_rows(&app, id).await;
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert_eq!(rows[0]["state"], "ready", "{:?}", rows[0]);
    let key = format!("assets/{id}/{}", rows[0]["storage_key"].as_str().unwrap());
    assert!(
        key_matches(&key, &format!("assets/{id}/x/"), (500, 375), "jpg"),
        "{key}"
    );
    assert_eq!(location, url_of(&app, &key).await);
    let image = decode(
        &bytes_of(&app, &key).await.expect("the object"),
        ImageFormat::Jpeg,
    );
    assert_eq!(image.dimensions(), (500, 375));
}

#[laravel::test]
async fn ac_xform_34_a_second_request_only_redirects() {
    let app = asset_lab::builder().fake_asset_disk().build().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();
    let url = adhoc_for(&app, id, "lab-en", AdHoc::width(500)).await;
    let first = location(&get_on(&app, "lab-en", &url).await);

    let again = get_on(&app, "lab-en", &url).await;

    assert_eq!(location(&again), first);
    let rows = adhoc_rows(&app, id).await;
    assert_eq!(rows.len(), 1, "{rows:#?}");
    let key = format!("assets/{id}/{}", rows[0]["storage_key"].as_str().unwrap());
    let puts: Vec<String> = puts(&app).into_iter().filter(|put| *put == key).collect();
    assert_eq!(puts.len(), 1, "{:?}", app.asset_faults().operations());
}

#[laravel::test]
async fn an_adhoc_size_generated_again_after_a_new_focal_point_survives_the_sweep() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();
    let url = adhoc_for(&app, &id, "lab-en", AdHoc::width(500)).await;
    let first = location(&get_on(&app, "lab-en", &url).await);
    // The new focal point removes every ad-hoc row and hands its object to the sweep.
    moves_focal_point(&app, "uma", &id, 10, 10).await;

    let again = location(&get_on(&app, "lab-en", &url).await);
    app.run_scheduler().await;

    // A width-only size keeps its key whatever the focal point: it was generated at the same key.
    assert_eq!(again, first);
    let rows = adhoc_rows(&app, &id).await;
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert_eq!(rows[0]["state"], "ready", "{:?}", rows[0]);
    let key = format!("assets/{id}/{}", rows[0]["storage_key"].as_str().unwrap());
    assert!(
        size_of(&app, &key).await.is_some(),
        "the sweep deleted {key}"
    );
    assert!(garbage(&app).await.is_empty());
}

#[laravel::test]
async fn ac_xform_35_a_changed_spec_breaks_the_signature() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();
    let url = adhoc_for(&app, id, "lab-en", AdHoc::width(500)).await;
    let forged = url.replace("/w500.jpg", "/w501.jpg");
    assert_ne!(forged, url);

    let response = get_on(&app, "lab-en", &forged).await;

    assert_eq!(response.status, 403, "{}", response.text());
    assert_eq!(response.json()["error"]["kind"], "permission_denied");
    assert!(adhoc_rows(&app, id).await.is_empty());
}

#[laravel::test]
async fn ac_xform_53_a_previous_key_still_verifies_and_a_dropped_one_does_not() {
    let app = asset_lab::builder().env("APP_KEY", K1).build().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();
    let url = adhoc_for(&app, &id, "lab-en", AdHoc::width(500)).await;
    let rotated = TestApp::builder()
        .configure(asset_lab::configure)
        .reuse(&app.store())
        .env("APP_KEY", K2)
        .env("APP_PREVIOUS_KEYS", K1)
        .build()
        .await;
    let dropped = TestApp::builder()
        .configure(asset_lab::configure)
        .reuse(&app.store())
        .env("APP_KEY", K2)
        .build()
        .await;

    let with_previous = get_on(&rotated, "lab-en", &url).await;
    let without = get_on(&dropped, "lab-en", &url).await;

    assert_eq!(with_previous.status, 302, "{}", with_previous.text());
    assert_eq!(without.status, 403, "{}", without.text());
}

#[laravel::test]
async fn ac_xform_36_adhoc_url_refuses_sizes_and_qualities_out_of_range() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let asset = resolved(&app, uploaded.id(), "lab-en").await;

    for spec in [
        AdHoc::width(4097),
        AdHoc::width(0),
        AdHoc::width(100).quality(101),
    ] {
        let error = adhoc(&app, &asset, spec).await.expect_err("refused");
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{spec:?}: {error}");
    }
}

#[laravel::test]
async fn ac_xform_37_an_adhoc_size_is_never_larger_than_the_source() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();
    let url = adhoc_for(&app, id, "lab-en", AdHoc::width(2000)).await;

    let target = location(&get_on(&app, "lab-en", &url).await);

    let image = decode(&object_at(&app, id, &target).await, ImageFormat::Jpeg);
    assert_eq!(image.dimensions(), (800, 600));
}

#[laravel::test]
async fn ac_xform_38_an_adhoc_size_crops_around_the_focal_point_or_fits_inside() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.png").await;
    let id = uploaded.id();
    let cover = adhoc_for(&app, id, "lab-en", AdHoc::size(200, 200)).await;
    let contain = adhoc_for(&app, id, "lab-en", AdHoc::size(200, 200).fit(Fit::Contain)).await;

    let covered = location(&get_on(&app, "lab-en", &cover).await);
    let contained = location(&get_on(&app, "lab-en", &contain).await);

    let image = decode(&object_at(&app, id, &covered).await, ImageFormat::Png).to_rgb8();
    assert_eq!(image.dimensions(), (200, 200));
    for (x, y, expected) in [(5, 5, [255, 0, 0]), (195, 5, [0, 255, 0])] {
        let found = image.get_pixel(x, y).0;
        assert!(near(&found, &expected, 2), "({x}, {y}): {found:?}");
    }
    let image = decode(&object_at(&app, id, &contained).await, ImageFormat::Png);
    assert_eq!(image.dimensions(), (200, 150));
}

#[laravel::test]
async fn ac_xform_39_the_65th_adhoc_size_of_an_asset_is_refused() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();
    let asset = resolved(&app, id, "lab-en").await;
    for width in 101..=164 {
        let url = adhoc(&app, &asset, AdHoc::width(width))
            .await
            .expect("a URL");
        let response = get_on(&app, "lab-en", &url).await;
        assert_eq!(response.status, 302, "w{width}: {}", response.text());
    }
    let url = adhoc(&app, &asset, AdHoc::width(165)).await.expect("a URL");

    let response = get_on(&app, "lab-en", &url).await;

    assert_eq!(response.status, 409, "{}", response.text());
    let body = response.json();
    assert_eq!(body["error"]["kind"], "conflict", "{body}");
    assert_eq!(body["error"]["reason"], "adhoc_limit", "{body}");
    assert_eq!(adhoc_rows(&app, id).await.len(), 64);
}

#[laravel::test]
async fn ac_xform_41_a_plain_image_is_served_as_it_is() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "plain.svg").await;
    let asset = resolved(&app, uploaded.id(), "lab-en").await;

    let url = adhoc(&app, &asset, AdHoc::width(500)).await.expect("a URL");

    assert_eq!(url, asset.url);
}

#[laravel::test]
async fn ac_xform_42_a_third_generation_at_a_time_is_answered_503() {
    let app = asset_lab::builder().fake_asset_disk().build().await;
    let id = imports(&app, "quad.jpg", ImportDerivatives::All).await;
    let asset = resolved(&app, &id, "lab-en").await;
    let mut urls = Vec::new();
    for width in [101, 102, 103] {
        urls.push(
            adhoc(&app, &asset, AdHoc::width(width))
                .await
                .expect("a URL"),
        );
    }
    let hold = app.asset_faults().hold_puts();
    let in_flight: Vec<_> = urls[..2]
        .iter()
        .map(|url| {
            let (app, url) = (app.clone(), url.clone());
            tokio::spawn(async move { get_on(&app, "lab-en", &url).await })
        })
        .collect();
    let waiting = |app: &TestApp| {
        puts(app)
            .iter()
            .filter(|key| key.starts_with(&format!("assets/{id}/x/")))
            .count()
    };
    for _ in 0..600 {
        if waiting(&app) == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(waiting(&app), 2, "both generations wait at their put");

    let third = get_on(&app, "lab-en", &urls[2]).await;

    assert_eq!(third.status, 503, "{}", third.text());
    assert_eq!(third.header("retry-after"), Some("1"));
    assert_eq!(third.json()["error"]["kind"], "unavailable");
    hold.release();
    for request in in_flight {
        let response = request.await.expect("the request finishes");
        assert_eq!(response.status, 302, "{}", response.text());
    }
}

#[laravel::test]
async fn ac_xform_43_an_adhoc_url_redirects_to_one_path_on_the_origin_of_each_host() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let office = app.id("asset.office").to_string();
    let url = adhoc_for(&app, &office, "demo-en", AdHoc::width(320)).await;
    let sites = ["demo-en", "demo-nl", "brand-b-en"];

    let mut answers = Vec::new();
    for site in sites {
        let response = get_on(&app, site, &url).await;
        assert_eq!(response.status, 302, "{site}: {}", response.text());
        let target = response.header("location").expect("a Location").to_owned();
        answers.push((site, target));
    }

    let rows = adhoc_rows(&app, &office).await;
    assert_eq!(
        rows.len(),
        1,
        "one ad-hoc size of the office image: {rows:#?}"
    );
    let storage_key = rows[0]["storage_key"].as_str().expect("a storage key");
    let height = u32::try_from(rows[0]["height"].as_u64().expect("a height")).unwrap();
    let key = format!("assets/{office}/{storage_key}");
    assert!(
        key_matches(&key, &format!("assets/{office}/x/"), (320, height), "png"),
        "{key}"
    );
    let mut paths = Vec::new();
    for (site, target) in &answers {
        let (origin, path) = split_origin(target);
        assert_eq!(origin, request_origin(&app, site), "{site}: {target}");
        assert!(path.ends_with(&format!("/{key}")), "{site}: {target}");
        paths.push(path);
    }
    assert_eq!(paths[1], paths[0], "{answers:#?}");
    assert_eq!(paths[2], paths[0], "{answers:#?}");
    assert_ne!(
        request_origin(&app, "brand-b-en"),
        request_origin(&app, "demo-en"),
        "the hosts differ, so one shared Location cannot pass"
    );
}

/// The origin a request on `site` is sent to: the scheme, host and port of the site's origin.
fn request_origin(app: &TestApp, site: &str) -> String {
    split_origin(site_of(app, site).origin()).0
}

/// An absolute URL split into its origin (`scheme://host:port`) and the rest.
fn split_origin(url: &str) -> (String, String) {
    let (scheme, rest) = url
        .split_once("://")
        .unwrap_or_else(|| panic!("{url} is an absolute URL"));
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    (format!("{scheme}://{host}"), path.to_owned())
}

#[laravel::test]
async fn ac_xform_44_a_derivative_missing_after_a_deploy_is_generated_on_demand() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();
    let rebuilt = TestApp::builder()
        .configure(lab_with_extra)
        .reuse(&app.store())
        .build()
        .await;

    let asset = resolved(&rebuilt, &id, "lab-en").await;
    let src = asset.transforms["extra"].src.clone();
    let response = get_on(&rebuilt, "lab-en", &src).await;

    assert!(signed_path_matches(&src, &id, "t-extra-150.jpg"), "{src}");
    let target = location(&response);
    let rows = derivative_rows(&rebuilt, &id).await;
    let extra = rows
        .iter()
        .find(|row| row["transform"] == "extra" && row["width"] == 150)
        .unwrap_or_else(|| panic!("a row of extra 150: {rows:#?}"));
    let key = format!("assets/{id}/{}", extra["storage_key"].as_str().unwrap());
    assert!(
        key_matches(&key, &format!("assets/{id}/t/extra/"), (150, 113), "jpg"),
        "{key}"
    );
    assert_eq!(target, url_of(&rebuilt, &key).await);
    let again = resolved(&rebuilt, &id, "lab-en").await;
    assert_eq!(again.transforms["extra"].src, url_of(&rebuilt, &key).await);
}

#[laravel::test]
async fn ac_xform_45_a_resolved_image_carries_the_site_s_alt_text_and_its_transforms() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();

    let asset = resolved(&app, &hero, "demo-nl").await;

    assert_eq!(asset.alt, "Besneeuwde bergen bij zonsopgang");
    assert_eq!((asset.width, asset.height), (Some(2400), Some(1600)));
    assert_eq!(asset.focal_point, Some(FocalPoint { x: 50, y: 40 }));
    assert_eq!(asset.kind, AssetKind::Image);
    assert_eq!(json!(asset.url), asset_get(&app, "ada", &hero).await["url"]);
    let keys: Vec<&str> = asset.transforms.keys().map(String::as_str).collect();
    assert_eq!(keys, ["card", "square", "wide"]);
}

#[laravel::test]
async fn ac_xform_46_a_transform_s_src_is_its_smallest_fallback_size() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();

    let asset = resolved(&app, &hero, "demo-en").await;

    let card = &asset.transforms["card"];
    assert_eq!((card.width, card.height), (600, 400));
    assert!(card.src.ends_with(".jpg"), "{}", card.src);
    let base = disk_base(&app).await;
    assert!(card.src.starts_with(&base), "{} / {base}", card.src);
    let last = card.sources.last().expect("a source");
    assert_eq!(last.media_type, "image/jpeg");
    let found = candidates(&last.srcset);
    assert_eq!(found.len(), 2, "{}", last.srcset);
    assert_eq!(found[0], format!("{} 600w", card.src));
    assert!(found[1].ends_with(" 1200w"), "{}", last.srcset);
}

#[laravel::test]
async fn ac_xform_47_a_site_without_alt_text_gets_an_empty_one() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.id("asset.teamAda").to_string();

    let asset = resolved(&app, &ada, "brand-b-en").await;

    assert_eq!(asset.alt, "");
    let wide = &asset.transforms["wide"];
    assert!(!wide.sources.is_empty());
    for source in &wide.sources {
        let found = candidates(&source.srcset);
        assert_eq!(found.len(), 1, "{}", source.srcset);
        assert!(found[0].ends_with(" 800w"), "{}", source.srcset);
    }
}

#[laravel::test]
async fn ac_xform_49_a_document_resolves_without_size_or_transforms() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let price_list = app.id("asset.priceList").to_string();

    let asset = resolved(&app, &price_list, "demo-en").await;

    assert_eq!(asset.kind, AssetKind::Document);
    assert_eq!(asset.media_type, "application/pdf");
    assert_eq!(asset.width, None);
    assert_eq!(asset.height, None);
    assert_eq!(asset.focal_point, None);
    assert!(asset.transforms.is_empty());
}

/// Every row of the asset tables, each table's rows sorted.
async fn asset_tables(app: &TestApp) -> Vec<(String, Vec<String>)> {
    let mut tables = Vec::new();
    for table in [
        "oxleaf_assets",
        "oxleaf_asset_meta",
        "oxleaf_asset_folders",
        "oxleaf_asset_derivatives",
        "oxleaf_asset_uploads",
        "oxleaf_asset_garbage",
    ] {
        let mut rows: Vec<String> = app
            .database()
            .query(&format!("SELECT * FROM {table}"), &[])
            .await
            .into_iter()
            .map(|row| Value::Object(row).to_string())
            .collect();
        rows.sort();
        tables.push((table.to_owned(), rows));
    }
    tables
}

#[laravel::test]
async fn ac_xform_50_resolving_reads_no_object_and_writes_nothing() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .fake_asset_disk()
        .build()
        .await;
    let ids: Vec<String> = [
        "asset.heroMountains",
        "asset.teamAda",
        "asset.office",
        "asset.priceList",
        "asset.unusedBanner",
    ]
    .iter()
    .map(|name| app.id(name).to_string())
    .collect();
    let before = asset_tables(&app).await;
    app.asset_faults().clear();

    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let resolved = resolves(&app, &ids, "demo-en").await;

    assert_eq!(resolved.len(), 5);
    let operations = app.asset_faults().operations();
    assert!(!operations.is_empty());
    assert!(
        operations.iter().all(|(op, _)| *op == DiskOp::Url),
        "{operations:?}"
    );
    assert_eq!(asset_tables(&app).await, before);
}

#[laravel::test]
async fn ac_xform_51_the_json_form_has_exactly_the_members_of_asset_ref() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = app.id("asset.heroMountains").to_string();
    let asset = resolved(&app, &hero, "demo-en").await;

    let value = serde_json::to_value(&asset).expect("JSON");

    let keys = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value
            .as_object()
            .expect("an object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    let sorted = |names: &[&str]| -> Vec<String> {
        let mut names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        names.sort();
        names
    };
    assert_eq!(
        keys(&value),
        sorted(&[
            "id",
            "kind",
            "filename",
            "media_type",
            "size",
            "url",
            "width",
            "height",
            "alt",
            "title",
            "credit",
            "focal_point",
            "transforms"
        ])
    );
    let transforms = value["transforms"].as_object().expect("transforms");
    assert_eq!(transforms.len(), 3);
    for transform in transforms.values() {
        assert_eq!(
            keys(transform),
            sorted(&["src", "width", "height", "sources"])
        );
        for source in transform["sources"].as_array().expect("sources") {
            assert_eq!(keys(source), sorted(&["type", "srcset"]));
        }
    }
}

#[laravel::test]
async fn ac_xform_52_derivatives_not_generated_yet_give_on_demand_urls() {
    let app = lab().await;
    let id = imports(&app, "quad.jpg", ImportDerivatives::Skip).await;

    let asset = resolved(&app, &id, "lab-en").await;

    let cover = &asset.transforms["cover"];
    assert!(
        signed_path_matches(&cover.src, &id, "t-cover-300.jpg"),
        "{}",
        cover.src
    );
    let last = cover.sources.last().expect("a source");
    let found = candidates(&last.srcset);
    assert_eq!(found.len(), 2, "{}", last.srcset);
    assert!(
        found[0].ends_with("/t-cover-300.jpg 300w"),
        "{}",
        last.srcset
    );
    assert!(
        found[1].ends_with("/t-cover-600.jpg 600w"),
        "{}",
        last.srcset
    );
}

#[laravel::test]
async fn a_thumbnail_not_generated_yet_is_generated_on_its_first_request() {
    let app = lab().await;
    let id = imports(&app, "quad.jpg", ImportDerivatives::Skip).await;
    let thumbnail_url = asset_get(&app, "uma", &id).await["thumbnail_url"]
        .as_str()
        .expect("a thumbnail URL")
        .to_owned();
    assert!(
        signed_path_matches(&thumbnail_url, &id, "t-oxleaf-thumb-480.jpg"),
        "{thumbnail_url}"
    );

    let target = location(&get_on(&app, "lab-en", &thumbnail_url).await);

    let rows = derivative_rows(&app, &id).await;
    let thumb = rows_of(&rows, "oxleaf-thumb", "jpeg");
    assert_eq!(thumb.len(), 1, "{rows:#?}");
    assert_eq!(thumb[0]["state"], "ready");
    let key = format!("assets/{id}/{}", thumb[0]["storage_key"].as_str().unwrap());
    assert_eq!(target, url_of(&app, &key).await);
    assert_eq!(
        asset_get(&app, "uma", &id).await["thumbnail_url"],
        json!(target)
    );
}

#[laravel::test]
async fn a_path_that_is_not_a_canonical_transform_url_is_not_found() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();
    let url = adhoc_for(&app, id, "lab-en", AdHoc::width(500)).await;

    for path in [
        url.replace("/w500.jpg", "/w500.avif"),
        url.replace("/w500.jpg", "/w500-q80.jpg"),
        url.replace("/w500.jpg", "/w0500.jpg"),
        url.replace(&format!("/{id}/"), &format!("/{}/", id.to_uppercase())),
        "/__oxleaf/assets/i/short/x".to_owned(),
    ] {
        let response = get_on(&app, "lab-en", &path).await;
        assert_eq!(response.status, 404, "{path}: {}", response.text());
        assert_eq!(response.json()["error"]["kind"], "not_found", "{path}");
    }
    assert!(adhoc_rows(&app, id).await.is_empty());
}

#[laravel::test]
async fn ac_xform_23_the_job_does_nothing_for_an_asset_in_the_trash() {
    let app = asset_lab::builder().fake_asset_disk().build().await;
    let id = oxleaf::id::AssetId::new();
    let storage = app.storage();
    let bytes = crate::assets_support::file("quad.jpg");
    app.scope(async move || {
        let mut tx = storage.begin().await.expect("a transaction");
        oxleaf::asset::import(
            &mut tx,
            oxleaf::asset::ImportAsset {
                id,
                filename: "quad.jpg".to_owned(),
                folder: String::new(),
                bytes: bytes.into(),
                meta: std::collections::BTreeMap::new(),
                credit: String::new(),
                focal_point: None,
                uploaded_by: oxleaf::action::Actor::System,
                created_at: oxleaf::testing::FIXTURE_NOW.parse().expect("a time"),
                derivatives: ImportDerivatives::Skip,
                trashed: Some(oxleaf::asset::ImportTrashed {
                    at: oxleaf::testing::FIXTURE_NOW.parse().expect("a time"),
                    by: oxleaf::action::Actor::System,
                    trash_token: "0123456789abcdef0123456789abcdef".to_owned(),
                }),
            },
        )
        .await
        .expect("imported into the trash");
        tx.commit().await.expect("committed");
    })
    .await;
    let id = id.to_string();
    let before = derivative_rows(&app, &id).await;
    assert!(!before.is_empty());
    app.asset_faults().clear();

    generate(&app, &id, 1).await.assert_succeeded();

    let rows = derivative_rows(&app, &id).await;
    assert!(
        rows.iter().all(|row| row["state"] == "pending"),
        "{rows:#?}"
    );
    assert!(puts(&app).is_empty(), "{:?}", puts(&app));
}

#[laravel::test]
async fn ac_xform_40_an_adhoc_url_of_a_trashed_asset_answers_404() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id().to_owned();
    let url = adhoc_for(&app, &id, "lab-en", AdHoc::width(500)).await;
    crate::bin::asset_delete(&app.as_user("uma"), &id)
        .await
        .expect("uma deletes the asset");

    let response = get_on(&app, "lab-en", &url).await;

    assert_eq!(response.status, 404, "{}", response.text());
}

#[laravel::test]
async fn ac_xform_48_a_trashed_or_unknown_asset_does_not_resolve() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let office = app.id("asset.office").to_string();
    let banner = app.id("asset.oldBanner").to_string();

    let found = resolves(
        &app,
        &[&banner, "00000000-0000-4000-8000-000000000001", &office],
        "demo-en",
    )
    .await;

    let keys: Vec<String> = found.keys().map(ToString::to_string).collect();
    assert_eq!(keys, [office]);
}
