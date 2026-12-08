//! The test files of the asset ACs and the phrases they use: "`x` uploads `f` to the folder `F`"
//! (`upload_url`, the `PUT` it describes through the app's HTTP layer, `CreateAsset`) and "the test
//! wrote … directly on the disk".
//!
//! The image files are generated with the `image` crate's encoders (`anim.gif` by hand); `icc.jpg`
//! and the three small WebP files are committed under `tests/fixtures/files/`; the others are inline
//! bytes. The helpers at the end read derivative rows and decode derivative objects.

#![allow(
    clippy::result_large_err,
    reason = "the phrases return the oxleaf::Error of the read or the action"
)]

use std::future::Future;
use std::io::Cursor;
use std::pin::Pin;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Rgb,
    RgbImage, Rgba, RgbaImage,
};
use oxleaf::asset::AssetStore;
use oxleaf::testing::{Acting, TestApp, TestResponse};
use serde_json::{Map, Value, json};

/// `plain.svg`.
pub(crate) const PLAIN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80" viewBox="0 0 120 80"><rect width="120" height="80" fill="#0a0"/></svg>"##;

/// The bytes of a test file by its name.
///
/// # Panics
///
/// Panics for a name that is not a test file.
pub(crate) fn file(name: &str) -> Vec<u8> {
    match name {
        "quad.png" => quad_png(),
        "quad.jpg" | "fake.png" => quad_jpg(),
        "quad.webp" => quad_webp(),
        "alpha.png" => alpha_png(),
        "anim.gif" => anim_gif(),
        "icc.jpg" | "anim.webp" | "lossy-alpha.webp" | "photo.webp" => committed(name),
        "rotated.jpg" => rotated_jpg(),
        "gps.jpg" => gps_jpg(),
        "huge.png" => huge_png(),
        "broken.jpg" => quad_jpg()[..200].to_vec(),
        "plain.svg" => PLAIN_SVG.as_bytes().to_vec(),
        "script.svg" => PLAIN_SVG
            .replace("</svg>", "<script>alert(1)</script></svg>")
            .into_bytes(),
        "onload.svg" => PLAIN_SVG
            .replacen("<svg ", "<svg onload=\"alert(1)\" ", 1)
            .into_bytes(),
        "external.svg" => PLAIN_SVG
            .replace(
                "</svg>",
                "<image href=\"https://example.test/x.png\"/></svg>",
            )
            .into_bytes(),
        "entity.svg" => format!("<!DOCTYPE svg [<!ENTITY x \"y\">]>{PLAIN_SVG}").into_bytes(),
        "fake.jpg" => b"<!DOCTYPE html><html><body>x</body></html>".to_vec(),
        "clip.mp4" => ftyp(b"isom", [*b"isom", *b"iso2", *b"avc1", *b"mp41"]),
        "tiny.avif" => ftyp(b"avif", [*b"avif", *b"mif1", *b"miaf", *b"MA1B"]),
        "report.docx" => {
            let mut bytes = vec![0x50, 0x4B, 0x03, 0x04];
            bytes.resize(30, 0);
            bytes
        }
        "notes.html" => b"<p>notes</p>".to_vec(),
        other => panic!("{other} is not a test file"),
    }
}

/// The quadrants: 800 × 600, split at x = 400 and y = 300, red, green, blue and white.
fn quadrants() -> RgbImage {
    RgbImage::from_fn(800, 600, |x, y| match (x < 400, y < 300) {
        (true, true) => Rgb([255, 0, 0]),
        (false, true) => Rgb([0, 255, 0]),
        (true, false) => Rgb([0, 0, 255]),
        (false, false) => Rgb([255, 255, 255]),
    })
}

fn quad_png() -> Vec<u8> {
    let image = quadrants();
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&image, 800, 600, ExtendedColorType::Rgb8)
        .expect("a PNG");
    out
}

/// 400 × 400 RGBA: transparent where x < 200, opaque red elsewhere.
fn alpha_png() -> Vec<u8> {
    let image = RgbaImage::from_fn(400, 400, |x, _| {
        if x < 200 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([255, 0, 0, 255])
        }
    });
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&image, 400, 400, ExtendedColorType::Rgba8)
        .expect("a PNG");
    out
}

/// A 100 × 100 GIF89a with two frames: red, then blue, each covering the whole screen.
fn anim_gif() -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&100_u16.to_le_bytes());
    out.extend_from_slice(&100_u16.to_le_bytes());
    // A global colour table of two entries (red, blue), no background, square pixels.
    out.extend_from_slice(&[0x80, 0x00, 0x00, 255, 0, 0, 0, 0, 255]);
    // The NETSCAPE2.0 loop extension: loop forever.
    out.extend_from_slice(&[0x21, 0xFF, 0x0B]);
    out.extend_from_slice(b"NETSCAPE2.0");
    out.extend_from_slice(&[0x03, 0x01, 0x00, 0x00, 0x00]);
    for index in [0_u8, 1] {
        // A graphic control extension with a delay of 0.5 s.
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 50, 0x00, 0x00, 0x00]);
        out.push(0x2C);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&100_u16.to_le_bytes());
        out.extend_from_slice(&100_u16.to_le_bytes());
        out.push(0x00);
        out.push(2); // the LZW minimum code size
        let data = lzw_one_colour(index, 100 * 100);
        for block in data.chunks(255) {
            out.push(u8::try_from(block.len()).expect("a sub-block"));
            out.extend_from_slice(block);
        }
        out.push(0x00);
    }
    out.push(0x3B);
    out
}

/// The LZW data of `count` pixels of one colour with a minimum code size of 2: a clear code before
/// every two pixels keeps every code 3 bits wide.
fn lzw_one_colour(index: u8, count: usize) -> Vec<u8> {
    const CLEAR: u32 = 4;
    const END: u32 = 5;
    let mut codes = Vec::new();
    for _ in 0..count / 2 {
        codes.extend_from_slice(&[CLEAR, u32::from(index), u32::from(index)]);
    }
    codes.push(CLEAR);
    codes.push(END);
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0_u32, 0);
    for code in codes {
        buffer |= code << bits;
        bits += 3;
        while bits >= 8 {
            out.push((buffer & 0xFF) as u8);
            buffer >>= 8;
            bits -= 8;
        }
    }
    if bits > 0 {
        out.push((buffer & 0xFF) as u8);
    }
    out
}

/// A committed test file of `tests/fixtures/files/`.
fn committed(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/files")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn jpeg(image: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 95)
        .write_image(
            image,
            image.width(),
            image.height(),
            ExtendedColorType::Rgb8,
        )
        .expect("a JPEG");
    out
}

fn quad_jpg() -> Vec<u8> {
    jpeg(&quadrants())
}

fn quad_webp() -> Vec<u8> {
    let image = quadrants();
    let mut out = Cursor::new(Vec::new());
    WebPEncoder::new_lossless(&mut out)
        .write_image(&image, 800, 600, ExtendedColorType::Rgb8)
        .expect("a lossless WebP");
    out.into_inner()
}

/// A JPEG with an APP1 segment inserted right after its SOI marker.
fn with_app1(jpeg: &[u8], tiff: &[u8]) -> Vec<u8> {
    let length = u16::try_from(2 + 6 + tiff.len()).expect("a short segment");
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(tiff);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// 600 × 400 stored pixels with the EXIF orientation 6.
fn rotated_jpg() -> Vec<u8> {
    let image = RgbImage::from_fn(600, 400, |x, _| {
        if x < 300 {
            Rgb([255, 0, 0])
        } else {
            Rgb([0, 0, 255])
        }
    });
    let tiff: [u8; 26] = [
        b'M', b'M', 0x00, 0x2A, 0x00, 0x00, 0x00, 0x08, // header, IFD0 at 8
        0x00, 0x01, // one entry
        0x01, 0x12, 0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x06, 0x00,
        0x00, // Orientation 6
        0x00, 0x00, 0x00, 0x00, // no next IFD
    ];
    with_app1(&jpeg(&image), &tiff)
}

/// The quadrants JPEG with an EXIF block that holds GPS tags.
fn gps_jpg() -> Vec<u8> {
    let tiff: [u8; 56] = [
        b'M', b'M', 0x00, 0x2A, 0x00, 0x00, 0x00, 0x08, // header, IFD0 at 8
        0x00, 0x01, // one entry
        0x88, 0x25, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x1A, // GPS IFD at 26
        0x00, 0x00, 0x00, 0x00, // no next IFD
        0x00, 0x02, // the GPS IFD: two entries
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x02, 0x02, 0x00, 0x00, // version 2.2
        0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, b'N', 0x00, 0x00, 0x00, // latitude N
        0x00, 0x00, 0x00, 0x00, // no next IFD
    ];
    with_app1(&quad_jpg(), &tiff)
}

/// A PNG signature, an IHDR chunk that declares 10000 × 6000, and an IEND chunk.
fn huge_png() -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&10_000_u32.to_be_bytes());
    ihdr.extend_from_slice(&6_000_u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    out.extend(chunk(b"IHDR", &ihdr));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// A PNG chunk: length, type, data, CRC-32 of type and data.
fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(data.len())
        .expect("a short chunk")
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut covered = kind.to_vec();
    covered.extend_from_slice(data);
    out.extend_from_slice(&crc32(&covered).to_be_bytes());
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// 32 bytes: a `ftyp` box with this major brand and four compatible brands.
fn ftyp(major: &[u8; 4], compatible: [[u8; 4]; 4]) -> Vec<u8> {
    let mut out = vec![0x00, 0x00, 0x00, 0x20];
    out.extend_from_slice(b"ftyp");
    out.extend_from_slice(major);
    out.extend_from_slice(&[0x00, 0x00, 0x02, 0x00]);
    for brand in compatible {
        out.extend_from_slice(&brand);
    }
    out
}

/// `upload_url` as `acting` for a file of this name and size in a folder.
///
/// # Errors
///
/// The read's error.
pub(crate) async fn ticket(
    acting: &Acting<'_>,
    filename: &str,
    size: usize,
    folder: &str,
) -> Result<Value, oxleaf::Error> {
    acting
        .read_json(
            "upload_url",
            json!({ "filename": filename, "size": size, "folder": folder }),
        )
        .await
}

/// The `PUT` that an `upload_url` answer describes: its `url` through the app's HTTP layer, with
/// `Content-Type` set to its `media_type` and no session.
pub(crate) async fn put(app: &TestApp, ticket: &Value, bytes: Vec<u8>) -> TestResponse {
    let media_type = ticket["media_type"].as_str().expect("a media type");
    put_with(app, ticket, media_type, bytes).await
}

/// The `PUT` of an `upload_url` answer with another `Content-Type`.
pub(crate) async fn put_with(
    app: &TestApp,
    ticket: &Value,
    content_type: &str,
    bytes: Vec<u8>,
) -> TestResponse {
    let url = ticket["url"].as_str().expect("an upload URL");
    let (host, path) = host_and_path(url);
    app.request("PUT", &path)
        .host(&host)
        .body(content_type, bytes)
        .send()
        .await
}

/// The host (with its port) and the path with its query of a URL.
pub(crate) fn host_and_path(url: &str) -> (String, String) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    (host.to_owned(), path.to_owned())
}

/// What an upload of the phrase gives: the `upload_url` answer and the output of `CreateAsset`.
pub(crate) struct Uploaded {
    pub(crate) ticket: Value,
    pub(crate) output: Value,
}

impl Uploaded {
    /// The new asset, as `CreateAsset` returned it.
    pub(crate) fn asset(&self) -> &Value {
        &self.output["asset"]
    }

    /// The new asset's identifier.
    pub(crate) fn id(&self) -> &str {
        self.asset()["id"].as_str().expect("an asset id")
    }
}

/// "`acting` uploads `name` to the folder `folder`": `upload_url`, the `PUT` (which must answer
/// 204), then `CreateAsset` with the answered upload.
///
/// # Errors
///
/// The error of `upload_url` or of `CreateAsset`.
pub(crate) async fn uploads(
    app: &TestApp,
    acting: &Acting<'_>,
    name: &str,
    folder: &str,
) -> Result<Uploaded, oxleaf::Error> {
    uploads_as(app, acting, name, name, folder).await
}

/// "… uploads `name` under the name `filename` to the folder `folder`".
///
/// # Errors
///
/// As [`uploads`].
pub(crate) async fn uploads_as(
    app: &TestApp,
    acting: &Acting<'_>,
    name: &str,
    filename: &str,
    folder: &str,
) -> Result<Uploaded, oxleaf::Error> {
    let bytes = file(name);
    let ticket = ticket(acting, filename, bytes.len(), folder).await?;
    let response = put(app, &ticket, bytes).await;
    assert_eq!(
        response.status,
        204,
        "the PUT of {name}: {}",
        response.text()
    );
    let output = acting
        .dispatch_json("asset_create", json!({ "upload": ticket["upload"] }))
        .await?;
    Ok(Uploaded { ticket, output })
}

/// "The test wrote … directly on the disk at `key`": `Disk::put` on the app's disk
/// `oxleaf-assets`, around the upload endpoint.
pub(crate) async fn write_on_disk(app: &TestApp, key: &str, bytes: Vec<u8>) {
    let key = key.to_owned();
    app.scope(async move || {
        let disk = laravel::storage::disk(AssetStore::DISK).expect("the asset disk");
        let put: Pin<Box<dyn Future<Output = laravel::Result<()>> + Send>> =
            Box::pin(async move { disk.put(&key, bytes).await });
        put.await
    })
    .await
    .expect("the object is written");
}

/// `AssetStore::size` of a key in the app's context.
pub(crate) async fn size_of(app: &TestApp, key: &str) -> Option<u64> {
    let key = key.to_owned();
    app.scope(async move || AssetStore::current().await.size(&key).await)
        .await
        .expect("the size of the object")
}

/// `AssetStore::get` of a key in the app's context, up to the default upload limit.
pub(crate) async fn bytes_of(app: &TestApp, key: &str) -> Option<Vec<u8>> {
    let key = key.to_owned();
    app.scope(async move || AssetStore::current().await.get(&key, 52_428_800).await)
        .await
        .expect("the object")
        .map(|bytes| bytes.to_vec())
}

/// The rows of `oxleaf_asset_derivatives` of an asset, ordered by transform, width and format.
pub(crate) async fn derivative_rows(app: &TestApp, asset: &str) -> Vec<Map<String, Value>> {
    app.database()
        .query(
            "SELECT spec_hash, transform, width, height, format, lossless, storage_key, size, \
             state, error FROM oxleaf_asset_derivatives WHERE asset_id = $1 \
             ORDER BY transform, width, format",
            &[json!(asset)],
        )
        .await
}

/// A boolean column as the test database returns it: `true`/`false`, or 1/0 on SQLite.
pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_i64() == Some(1),
        other => panic!("not a boolean: {other}"),
    }
}

/// The row of `oxleaf_assets` of an asset: its `source_class`, `has_alpha` and `transformable`.
pub(crate) async fn asset_row(app: &TestApp, asset: &str) -> Map<String, Value> {
    app.database()
        .query(
            "SELECT source_class, has_alpha, transformable FROM oxleaf_assets WHERE id = $1",
            &[json!(asset)],
        )
        .await
        .into_iter()
        .next()
        .expect("the asset's row")
}

/// The entry of a transform in the `transforms` of an `asset_get` answer.
pub(crate) fn entry<'a>(asset: &'a Value, transform: &str) -> &'a Value {
    asset["transforms"]
        .as_array()
        .expect("transforms")
        .iter()
        .find(|entry| entry["transform"] == transform)
        .unwrap_or_else(|| panic!("no transform {transform} in {asset:#}"))
}

/// The derivatives of a transform entry as (width, height, format), in their order.
pub(crate) fn sizes(entry: &Value) -> Vec<(u64, u64, String)> {
    entry["derivatives"]
        .as_array()
        .expect("derivatives")
        .iter()
        .map(|derivative| {
            (
                derivative["width"].as_u64().expect("a width"),
                derivative["height"].as_u64().expect("a height"),
                derivative["format"].as_str().expect("a format").to_owned(),
            )
        })
        .collect()
}

/// The derivatives of a transform entry in one format as (width, height), in their order.
pub(crate) fn sizes_in(entry: &Value, format: &str) -> Vec<(u64, u64)> {
    sizes(entry)
        .into_iter()
        .filter(|(_, _, found)| found == format)
        .map(|(width, height, _)| (width, height))
        .collect()
}

/// The crop of a transform entry as (x, y, width, height).
pub(crate) fn crop(entry: &Value) -> (u64, u64, u64, u64) {
    let crop = &entry["crop"];
    let at = |member: &str| crop[member].as_u64().expect("a number");
    (at("x"), at("y"), at("width"), at("height"))
}

/// The bytes of a derivative row's object: `assets/{asset}/{storage_key}`.
pub(crate) async fn object_of(app: &TestApp, asset: &str, row: &Map<String, Value>) -> Vec<u8> {
    let key = format!(
        "assets/{asset}/{}",
        row["storage_key"].as_str().expect("a storage key")
    );
    bytes_of(app, &key)
        .await
        .unwrap_or_else(|| panic!("no object at {key}"))
}

/// The derivative rows of one transform and format, ascending by width.
pub(crate) fn rows_of<'a>(
    rows: &'a [Map<String, Value>],
    transform: &str,
    format: &str,
) -> Vec<&'a Map<String, Value>> {
    let mut found: Vec<&Map<String, Value>> = rows
        .iter()
        .filter(|row| row["transform"] == transform && row["format"] == format)
        .collect();
    found.sort_by_key(|row| row["width"].as_u64());
    found
}

/// Decodes an object in the given format.
pub(crate) fn decode(bytes: &[u8], format: ImageFormat) -> DynamicImage {
    ImageReader::with_format(Cursor::new(bytes), format)
        .decode()
        .unwrap_or_else(|error| panic!("the object does not decode as {format:?}: {error}"))
}

/// The ICC profile embedded in a JPEG.
pub(crate) fn jpeg_icc(bytes: &[u8]) -> Option<Vec<u8>> {
    ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg)
        .into_decoder()
        .expect("a JPEG decoder")
        .icc_profile()
        .expect("the profile reads")
}

/// Whether `haystack` contains `needle`.
pub(crate) fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Whether each channel of a pixel is within `tolerance` of `expected`.
pub(crate) fn near(found: &[u8], expected: &[u8], tolerance: u8) -> bool {
    found
        .iter()
        .zip(expected)
        .all(|(found, expected)| found.abs_diff(*expected) <= tolerance)
}

/// "An asset imported from `name` with `derivatives`": `oxleaf::asset::import` as the `system`
/// actor with a new identifier, in the root folder, committed. Returns the asset's identifier.
pub(crate) async fn imports(
    app: &TestApp,
    name: &str,
    derivatives: oxleaf::asset::ImportDerivatives,
) -> String {
    let id = oxleaf::id::AssetId::new();
    let bytes = file(name);
    let storage = app.storage();
    let filename = name.to_owned();
    app.scope(async move || {
        let mut tx = storage.begin().await.expect("a transaction");
        oxleaf::asset::import(
            &mut tx,
            oxleaf::asset::ImportAsset {
                id,
                filename,
                folder: String::new(),
                bytes: bytes.into(),
                meta: std::collections::BTreeMap::new(),
                credit: String::new(),
                focal_point: None,
                uploaded_by: oxleaf::action::Actor::System,
                created_at: oxleaf::testing::FIXTURE_NOW.parse().expect("a time"),
                derivatives,
                trashed: None,
            },
        )
        .await
        .expect("imported");
        tx.commit().await.expect("committed");
    })
    .await;
    id.to_string()
}

/// A site of the app by its handle.
pub(crate) fn site_of(app: &TestApp, handle: &str) -> oxleaf::site::Site {
    app.resolve::<oxleaf::site::SiteRegistry>()
        .site(handle)
        .unwrap_or_else(|| panic!("the app has no site {handle}"))
        .clone()
}

/// "The test resolves `ids` for `site`": `oxleaf::asset::resolve` in the app's context.
pub(crate) async fn resolves(
    app: &TestApp,
    ids: &[&str],
    site: &str,
) -> std::collections::HashMap<oxleaf::id::AssetId, oxleaf::asset::ResolvedAsset> {
    let site = site_of(app, site);
    let ids: Vec<oxleaf::id::AssetId> = ids
        .iter()
        .map(|id| id.parse().expect("an asset id"))
        .collect();
    app.scope(async move || oxleaf::asset::resolve(&ids, &site).await)
        .await
        .expect("the assets resolve")
}

/// The one asset `id` resolved for `site`.
pub(crate) async fn resolved(app: &TestApp, id: &str, site: &str) -> oxleaf::asset::ResolvedAsset {
    resolves(app, &[id], site)
        .await
        .remove(&id.parse().expect("an asset id"))
        .unwrap_or_else(|| panic!("{id} resolves for {site}"))
}

/// `oxleaf::asset::adhoc_url` in the app's context.
pub(crate) async fn adhoc(
    app: &TestApp,
    asset: &oxleaf::asset::ResolvedAsset,
    spec: oxleaf::asset::AdHoc,
) -> Result<String, oxleaf::Error> {
    let asset = asset.clone();
    app.scope(async move || oxleaf::asset::adhoc_url(&asset, &spec))
        .await
}

/// "A request for that URL on `site`": a `GET` of the root-relative URL as it is, with the site's
/// host, without following redirects.
pub(crate) async fn get_on(app: &TestApp, site: &str, url: &str) -> TestResponse {
    let (host, _) = host_and_path(site_of(app, site).origin());
    app.request("GET", url).host(&host).send().await
}

/// `AssetStore::url` of a key in the app's context.
pub(crate) async fn url_of(app: &TestApp, key: &str) -> String {
    let key = key.to_owned();
    app.scope(async move || AssetStore::current().await.url(&key).await)
        .await
        .expect("the URL of the object")
}

/// Whether `key` is `{prefix}{width}x{height}-{16 hexadecimal characters}.{ext}`.
pub(crate) fn key_matches(key: &str, prefix: &str, (width, height): (u32, u32), ext: &str) -> bool {
    key.strip_prefix(&format!("{prefix}{width}x{height}-"))
        .and_then(|rest| rest.strip_suffix(&format!(".{ext}")))
        .is_some_and(|hash| {
            hash.len() == 16
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

/// Whether `url` is `/__oxleaf/assets/i/{43 base64url characters}/{asset}/{file}`.
pub(crate) fn signed_path_matches(url: &str, asset: &str, file: &str) -> bool {
    url.strip_prefix("/__oxleaf/assets/i/")
        .and_then(|rest| rest.strip_suffix(&format!("/{asset}/{file}")))
        .is_some_and(|signature| {
            signature.len() == 43
                && signature
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        })
}

/// The derivative rows of an asset without a transform: its ad-hoc sizes.
pub(crate) async fn adhoc_rows(app: &TestApp, asset: &str) -> Vec<Map<String, Value>> {
    derivative_rows(app, asset)
        .await
        .into_iter()
        .filter(|row| row["transform"].is_null())
        .collect()
}
