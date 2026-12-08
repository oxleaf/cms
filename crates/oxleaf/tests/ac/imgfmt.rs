//! IMGFMT: the source class of an image, the format list of a transform and the encoders.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The ACs tagged with an
//! `image-formats` outcome start with `skip_unless_outcome!`, so they return at once unless the
//! recorded outcome is theirs. Every test runs on both databases.

use oxleaf::testing::TestApp;
use serde_json::{Map, Value, json};

use crate::assets_support::{
    Uploaded, asset_row, contains, derivative_rows, entry, object_of, resolved, rows_of, sizes,
    truthy, uploads,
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

/// `asset_get` as `uma`.
async fn asset_get(app: &TestApp, asset: &str) -> Value {
    app.as_user("uma")
        .read_json("asset_get", json!({ "asset": asset }))
        .await
        .unwrap_or_else(|error| panic!("asset_get: {error}"))
}

/// The formats of an entry's derivatives grouped by size, each group in its order, the sizes
/// ascending.
fn formats_per_size(entry: &Value) -> Vec<((u64, u64), Vec<String>)> {
    let mut groups: Vec<((u64, u64), Vec<String>)> = Vec::new();
    for (width, height, format) in sizes(entry) {
        match groups.last_mut() {
            Some((size, formats)) if *size == (width, height) => formats.push(format),
            _ => groups.push(((width, height), vec![format])),
        }
    }
    groups
}

/// The derivatives of an entry with `lossless` for each, as (format, lossless).
fn formats_and_lossless(entry: &Value) -> Vec<(String, bool)> {
    entry["derivatives"]
        .as_array()
        .expect("derivatives")
        .iter()
        .map(|derivative| {
            (
                derivative["format"].as_str().expect("a format").to_owned(),
                derivative["lossless"].as_bool().expect("a flag"),
            )
        })
        .collect()
}

/// The rows of one transform.
fn of_transform<'a>(
    rows: &'a [Map<String, Value>],
    transform: &str,
) -> Vec<&'a Map<String, Value>> {
    rows.iter()
        .filter(|row| row["transform"] == transform)
        .collect()
}

#[laravel::test]
async fn ac_imgfmt_01_a_jpeg_is_lossy_and_gets_jpeg_derivatives() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let row = asset_row(&app, id).await;
    let asset = asset_get(&app, id).await;
    let rows = derivative_rows(&app, id).await;

    assert_eq!(row["source_class"], "lossy");
    assert!(!truthy(&row["has_alpha"]));
    let formats: Vec<String> = sizes(entry(&asset, "cover"))
        .into_iter()
        .map(|(_, _, format)| format)
        .collect();
    assert!(formats.contains(&"jpeg".to_owned()), "{formats:?}");
    assert!(!formats.contains(&"png".to_owned()), "{formats:?}");
    let jpegs: Vec<_> = rows.iter().filter(|row| row["format"] == "jpeg").collect();
    assert!(!jpegs.is_empty());
    for row in jpegs {
        let bytes = object_of(&app, id, row).await;
        assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "{row:?}");
    }
}

#[laravel::test]
async fn ac_imgfmt_02_a_png_is_lossless_and_gets_lossless_webp_then_png() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.png").await;
    let id = uploaded.id();

    let row = asset_row(&app, id).await;
    let asset = asset_get(&app, id).await;
    let rows = derivative_rows(&app, id).await;

    assert_eq!(row["source_class"], "lossless");
    let cover = entry(&asset, "cover");
    let groups = formats_per_size(cover);
    assert_eq!(groups.len(), 2, "{groups:?}");
    for (size, formats) in &groups {
        assert_eq!(formats, &["webp", "png"], "{size:?}");
    }
    for (format, lossless) in formats_and_lossless(cover) {
        if format == "webp" {
            assert!(lossless);
        }
    }
    let webps: Vec<_> = rows.iter().filter(|row| row["format"] == "webp").collect();
    assert!(!webps.is_empty());
    for row in webps {
        assert!(truthy(&row["lossless"]));
        let bytes = object_of(&app, id, row).await;
        assert!(contains(&bytes, b"VP8L"), "{row:?}");
    }
    for row in &rows {
        assert_eq!(row["state"], "ready", "{row:?}");
    }
}

#[laravel::test]
async fn ac_imgfmt_03_a_lossless_webp_is_lossless() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.webp").await;
    let id = uploaded.id();

    let row = asset_row(&app, id).await;
    let asset = asset_get(&app, id).await;

    assert_eq!(row["source_class"], "lossless");
    let cover = entry(&asset, "cover");
    let groups = formats_per_size(cover);
    assert_eq!(groups.len(), 2, "{groups:?}");
    for (size, formats) in &groups {
        assert_eq!(formats, &["webp", "png"], "{size:?}");
    }
    let derivatives = formats_and_lossless(cover);
    assert_eq!(derivatives.len(), 4, "{derivatives:?}");
    for (format, lossless) in derivatives {
        assert!(lossless, "{format}");
    }
}

#[laravel::test]
async fn ac_imgfmt_04_png_only_gives_one_png() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;

    let only = of_transform(&rows, "png-only");
    assert_eq!(only.len(), 1, "{rows:#?}");
    assert_eq!(only[0]["format"], "png");
    assert_eq!(
        (only[0]["width"].as_u64(), only[0]["height"].as_u64()),
        (Some(200), Some(150))
    );
    let bytes = object_of(&app, id, only[0]).await;
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
}

#[laravel::test]
async fn ac_imgfmt_05_a_lossy_webp_with_alpha_falls_back_to_png() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "lossy-alpha.webp").await;
    let id = uploaded.id();

    let row = asset_row(&app, id).await;
    let asset = asset_get(&app, id).await;

    assert_eq!(row["source_class"], "lossy");
    assert!(truthy(&row["has_alpha"]));
    let groups = formats_per_size(entry(&asset, "cover"));
    assert!(!groups.is_empty());
    for (size, formats) in groups {
        assert_eq!(formats.last().map(String::as_str), Some("png"), "{size:?}");
    }
}

#[laravel::test]
async fn ac_imgfmt_06_a_lossy_webp_without_alpha_falls_back_to_jpeg() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "photo.webp").await;
    let id = uploaded.id();

    let row = asset_row(&app, id).await;
    let asset = asset_get(&app, id).await;

    assert_eq!(row["source_class"], "lossy");
    assert!(!truthy(&row["has_alpha"]));
    let groups = formats_per_size(entry(&asset, "cover"));
    assert!(!groups.is_empty());
    for (size, formats) in groups {
        assert_eq!(formats.last().map(String::as_str), Some("jpeg"), "{size:?}");
    }
}

#[laravel::test]
async fn ac_imgfmt_07_an_animated_webp_is_never_transformed() {
    let app = lab().await;
    let uploaded = uma_uploads(&app, "anim.webp").await;
    let asset = uploaded.asset();

    assert_eq!(asset["kind"], "image", "{asset:#}");
    assert_eq!(asset["transformable"], false);
    assert_eq!(asset["transforms"], json!([]));
    assert!(derivative_rows(&app, uploaded.id()).await.is_empty());
}

#[laravel::test]
async fn ac_imgfmt_10_avif_rows_wait_for_the_queue_and_lead_each_size() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "avif", "on");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;
    let asset = asset_get(&app, id).await;

    assert!(rows.iter().any(|row| row["format"] == "avif"), "{rows:#?}");
    for row in &rows {
        let expected = if row["format"] == "avif" {
            "pending"
        } else {
            "ready"
        };
        assert_eq!(row["state"], expected, "{row:?}");
    }
    for (size, formats) in formats_per_size(entry(&asset, "cover")) {
        assert_eq!(
            formats.first().map(String::as_str),
            Some("avif"),
            "{size:?}"
        );
    }
}

#[laravel::test]
async fn ac_imgfmt_11_the_queue_writes_the_avif_objects() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "avif", "on");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    app.run_queue().await;

    let rows = derivative_rows(&app, id).await;
    let avif: Vec<_> = rows.iter().filter(|row| row["format"] == "avif").collect();
    assert!(!avif.is_empty(), "{rows:#?}");
    for row in avif {
        assert_eq!(row["state"], "ready", "{row:?}");
        assert!(row["size"].as_u64().is_some_and(|size| size > 0), "{row:?}");
        let bytes = object_of(&app, id, row).await;
        assert_eq!(bytes.get(4..12), Some(&b"ftypavif"[..]), "{row:?}");
    }
}

#[laravel::test]
async fn ac_imgfmt_12_the_resolved_asset_gains_its_avif_source_after_the_queue() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "avif", "on");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let before = resolved(&app, id, "lab-en").await;
    app.run_queue().await;
    let after = resolved(&app, id, "lab-en").await;

    let types = |asset: &oxleaf::asset::ResolvedAsset| -> Vec<String> {
        asset.transforms["cover"]
            .sources
            .iter()
            .map(|source| source.media_type.clone())
            .collect()
    };
    assert!(
        types(&before).iter().all(|kind| kind != "image/avif"),
        "{:?}",
        types(&before)
    );
    let sources = &after.transforms["cover"].sources;
    let first = sources.first().expect("a source");
    assert_eq!(first.media_type, "image/avif");
    assert_eq!(first.srcset.split(", ").count(), 2, "{}", first.srcset);
    assert_eq!(sources.last().expect("a source").media_type, "image/jpeg");
}

#[laravel::test]
async fn ac_imgfmt_13_a_lossless_source_never_gets_avif() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "avif", "on");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.png").await;

    let rows = derivative_rows(&app, uploaded.id()).await;

    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| row["format"] != "avif"), "{rows:#?}");
}

#[laravel::test]
async fn ac_imgfmt_15_without_avif_no_row_is_avif_or_pending() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "avif", "off");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;

    let rows = derivative_rows(&app, uploaded.id()).await;

    assert!(!rows.is_empty());
    for row in &rows {
        assert_ne!(row["format"], "avif", "{row:?}");
        assert_ne!(row["state"], "pending", "{row:?}");
    }
}

#[laravel::test]
async fn ac_imgfmt_17_a_lossy_source_gets_lossy_webp_before_jpeg() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "webp-lossy", "on");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;
    let asset = asset_get(&app, id).await;

    let webps = rows_of(&rows, "cover", "webp");
    assert_eq!(webps.len(), 2, "{rows:#?}");
    for row in webps {
        assert!(!truthy(&row["lossless"]));
        assert_eq!(row["state"], "ready");
        let bytes = object_of(&app, id, row).await;
        assert!(contains(&bytes, b"VP8 ") && !contains(&bytes, b"VP8L"));
    }
    for (size, formats) in formats_per_size(entry(&asset, "cover")) {
        let webp = formats.iter().position(|format| format == "webp");
        let jpeg = formats.iter().position(|format| format == "jpeg");
        assert_eq!(webp.map(|at| at + 1), jpeg, "{size:?}");
    }
    let types: Vec<String> = resolved(&app, id, "lab-en").await.transforms["cover"]
        .sources
        .iter()
        .map(|source| source.media_type.clone())
        .collect();
    let webp = types.iter().position(|kind| kind == "image/webp");
    let jpeg = types.iter().position(|kind| kind == "image/jpeg");
    assert!(webp.is_some(), "{types:?}");
    assert_eq!(webp.map(|at| at + 1), jpeg, "{types:?}");
}

#[laravel::test]
async fn ac_imgfmt_18_webp_only_is_lossy_for_a_lossy_source() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "webp-lossy", "on");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;

    let rows = derivative_rows(&app, uploaded.id()).await;

    let only = of_transform(&rows, "webp-only");
    assert_eq!(only.len(), 1, "{rows:#?}");
    assert!(!truthy(&only[0]["lossless"]));
}

#[laravel::test]
async fn ac_imgfmt_19_without_lossy_webp_webp_only_is_lossless() {
    oxleaf::testing::skip_unless_outcome!("image-formats", "webp-lossy", "off");
    let app = lab().await;
    let uploaded = uma_uploads(&app, "quad.jpg").await;
    let id = uploaded.id();

    let rows = derivative_rows(&app, id).await;

    assert!(rows_of(&rows, "cover", "webp").is_empty(), "{rows:#?}");
    let only = of_transform(&rows, "webp-only");
    assert_eq!(only.len(), 1, "{rows:#?}");
    assert_eq!(only[0]["format"], "webp");
    assert!(truthy(&only[0]["lossless"]));
    let bytes = object_of(&app, id, only[0]).await;
    assert!(contains(&bytes, b"VP8L"));
}
