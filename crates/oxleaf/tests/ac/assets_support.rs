//! The test files of the asset ACs and the phrases they use: "`x` uploads `f` to the folder `F`"
//! (`upload_url`, the `PUT` it describes through the app's HTTP layer, `CreateAsset`) and "the test
//! wrote … directly on the disk".
//!
//! The image files are generated with the `image` crate's encoders; the others are inline bytes.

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
use image::{ExtendedColorType, ImageEncoder, Rgb, RgbImage};
use oxleaf::asset::AssetStore;
use oxleaf::testing::{Acting, TestApp, TestResponse};
use serde_json::{Value, json};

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
