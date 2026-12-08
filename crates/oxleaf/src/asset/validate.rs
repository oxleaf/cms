//! Validating the bytes of a file before the library stores or keeps them, and the values taken
//! from them.
//!
//! The first step that fails ends the validation with `ValidationFailed` carrying one problem
//! (path `upload`, tier `save`). The work is CPU work and runs on the framework's blocking pool:
//! the HTML sniff, the signature, the SVG check, the raster header with its pixel limit (read from
//! the header before any pixel data is decoded), the full decode and the checksum.

use image::ImageFormat;
use laravel::storage::Bytes;
use sha2::{Digest, Sha256};

use super::config::{AssetSettings, FileClass, FileType, Signature};
use super::engine::{DecodeFailure, Decoded, Rendered, TransformEngine};
use super::plan::ImageFacts;
use super::transform::Transform;
use super::{FocalPoint, keys};
use crate::action::{Error, ErrorData, ErrorKind};
use crate::schema::{FieldPath, Problem, Tier};

/// What validation took from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileFacts {
    pub(crate) size: u64,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) transformable: bool,
    /// `lossy` or `lossless` for a transformable image.
    pub(crate) source_class: Option<&'static str>,
    /// For a transformable image.
    pub(crate) has_alpha: Option<bool>,
    /// The SHA-256 of the bytes, 64 lowercase hex characters.
    pub(crate) checksum: String,
}

/// Why a step failed: the message key and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Failure {
    key: &'static str,
    max: Option<u64>,
}

impl Failure {
    const fn of(key: &'static str) -> Failure {
        Failure { key, max: None }
    }
}

/// Validates the bytes of a file of `file_type` whose announced size is `announced`, on the
/// blocking pool: its size, the HTML sniff (not for SVG), the signature, the SVG check and, for a
/// raster type, the header, the pixel limit and a full decode. Returns the values taken from the
/// file.
///
/// # Errors
///
/// `ValidationFailed` with the problem of the first step that fails; `Internal` when the blocking
/// pool fails.
///
/// # Panics
///
/// Panics outside an app context.
pub(crate) async fn validate_file(
    settings: &AssetSettings,
    file_type: FileType,
    bytes: Bytes,
    announced: u64,
) -> Result<FileFacts, Error> {
    validate_and_render(settings, file_type, bytes, announced, None)
        .await
        .map(|(facts, _)| facts)
}

/// What [`validate_and_render`] renders for a file that passes: the planned derivatives of the
/// registered transforms, for a new image whose focal point is `focal_point`.
pub(crate) struct RenderRequest {
    pub(crate) transforms: Vec<Transform>,
    pub(crate) focal_point: FocalPoint,
}

/// [`validate_file`], and for a transformable image with a `render` request every planned
/// derivative encoded from the same decode, in plan order.
///
/// # Errors
///
/// As [`validate_file`].
///
/// # Panics
///
/// Panics outside an app context.
pub(crate) async fn validate_and_render(
    settings: &AssetSettings,
    file_type: FileType,
    bytes: Bytes,
    announced: u64,
    render: Option<RenderRequest>,
) -> Result<(FileFacts, Vec<Rendered>), Error> {
    let max_upload_bytes = settings.max_upload_bytes;
    let max_image_pixels = settings.max_image_pixels;
    let outcome = laravel::task::spawn_blocking(move || {
        let (facts, decoded) = check(
            file_type,
            &bytes,
            announced,
            max_upload_bytes,
            max_image_pixels,
        )?;
        let rendered = match (render, decoded, image_facts(&facts)) {
            (Some(request), Some(decoded), Some(image)) if facts.transformable => {
                let image = ImageFacts {
                    focal_point: request.focal_point,
                    ..image
                };
                let planned = super::plan::plan(&request.transforms, &image);
                TransformEngine::render(decoded, planned)
            }
            _ => Vec::new(),
        };
        Ok((facts, rendered))
    })
    .await
    .map_err(|error| {
        Error::new(
            ErrorKind::Internal,
            format!("the file check did not finish: {error}"),
            ErrorData::None,
        )
    })?;
    outcome.map_err(|failure: Failure| {
        let mut problem = Problem::new(FieldPath::root().child("upload"), failure.key, Tier::Save);
        if let Some(max) = failure.max {
            problem = problem.with("max", max);
        }
        Error::validation_failed(vec![problem])
    })
}

/// What the plan needs from the facts of a transformable image, with the focal point 50 / 50.
pub(crate) fn image_facts(facts: &FileFacts) -> Option<ImageFacts> {
    if !facts.transformable {
        return None;
    }
    Some(ImageFacts {
        width: facts.width?,
        height: facts.height?,
        focal_point: FocalPoint::CENTER,
        lossless: facts.source_class? == "lossless",
        has_alpha: facts.has_alpha?,
    })
}

/// The steps of the validation, in their order, and the decoded image of a raster file.
fn check(
    file_type: FileType,
    bytes: &[u8],
    announced: u64,
    max_upload_bytes: u64,
    max_image_pixels: u64,
) -> Result<(FileFacts, Option<Decoded>), Failure> {
    let size = bytes.len() as u64;
    if size != announced || size > max_upload_bytes {
        return Err(Failure::of(keys::SIZE_MISMATCH));
    }
    let svg = file_type.handle == FileType::SVG.handle && !file_type.custom;
    if !svg && looks_like_html(bytes) {
        return Err(Failure::of(keys::TYPE_NOT_ALLOWED));
    }
    let mut facts = FileFacts {
        size,
        width: None,
        height: None,
        transformable: false,
        source_class: None,
        has_alpha: None,
        checksum: checksum(bytes),
    };
    if svg {
        match super::svg::check(bytes) {
            Ok(dimensions) => {
                facts.width = dimensions.map(|(width, _)| width);
                facts.height = dimensions.map(|(_, height)| height);
            }
            Err(super::svg::SvgFailure::NotSvg) => {
                return Err(Failure::of(keys::CONTENT_MISMATCH));
            }
            Err(super::svg::SvgFailure::Unsafe) => return Err(Failure::of(keys::UNSAFE_SVG)),
        }
        return Ok((facts, None));
    }
    if !matches_signature(file_type, bytes) {
        return Err(Failure::of(keys::CONTENT_MISMATCH));
    }
    if file_type.custom {
        return Ok((facts, None));
    }
    match file_type.class {
        FileClass::Raster => {
            let decoded = raster(file_type, bytes, max_image_pixels, &mut facts)?;
            return Ok((facts, Some(decoded)));
        }
        FileClass::PlainImage if file_type.handle == FileType::GIF.handle => {
            if let (Some(width), Some(height)) = (le_u16(bytes, 6), le_u16(bytes, 8)) {
                facts.width = Some(u32::from(width));
                facts.height = Some(u32::from(height));
            }
        }
        FileClass::PlainImage | FileClass::File => {}
    }
    Ok((facts, None))
}

/// Step 6 for JPEG, PNG and WebP: the header, the pixel limit before any decoding, a full decode,
/// the EXIF orientation, and the values of a transformable image.
fn raster(
    file_type: FileType,
    bytes: &[u8],
    max_image_pixels: u64,
    facts: &mut FileFacts,
) -> Result<Decoded, Failure> {
    let decoded =
        TransformEngine::decode(bytes, file_type.handle, max_image_pixels).map_err(|failure| {
            match failure {
                DecodeFailure::TooManyPixels => Failure {
                    key: keys::TOO_MANY_PIXELS,
                    max: Some(max_image_pixels / 1_000_000),
                },
                DecodeFailure::Unreadable => Failure::of(keys::UNREADABLE_IMAGE),
            }
        })?;
    let (width, height) = decoded.display_size();
    facts.width = Some(width);
    facts.height = Some(height);
    let (transformable, source_class) = match file_type.handle {
        "jpeg" => (true, "lossy"),
        "png" => (true, "lossless"),
        _ => match webp_chunks(bytes) {
            WebpKind::Animated => (false, ""),
            WebpKind::Lossless => (true, "lossless"),
            WebpKind::Lossy => (true, "lossy"),
        },
    };
    if transformable {
        facts.transformable = true;
        facts.source_class = Some(source_class);
        facts.has_alpha = Some(decoded.has_alpha());
    }
    Ok(decoded)
}

/// The image format and the pixel dimensions in the header of a JPEG, PNG or WebP file, read
/// without decoding any pixel data.
pub(crate) fn header(handle: &str, bytes: &[u8]) -> (ImageFormat, Option<(u32, u32)>) {
    match handle {
        "jpeg" => (ImageFormat::Jpeg, jpeg_dimensions(bytes)),
        "png" => (ImageFormat::Png, png_dimensions(bytes)),
        _ => (ImageFormat::WebP, webp_dimensions(bytes)),
    }
}

/// Whether the bytes start, after an optional UTF-8 byte order mark and leading ASCII white space,
/// with an HTML tag or a comment, without regard to case.
fn looks_like_html(bytes: &[u8]) -> bool {
    const TAGS: [&[u8]; 16] = [
        b"<!DOCTYPE HTML",
        b"<HTML",
        b"<HEAD",
        b"<BODY",
        b"<SCRIPT",
        b"<IFRAME",
        b"<STYLE",
        b"<TITLE",
        b"<TABLE",
        b"<DIV",
        b"<FONT",
        b"<H1",
        b"<A",
        b"<B",
        b"<P",
        b"<BR",
    ];
    let rest = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let start = rest
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0C'))
        .unwrap_or(rest.len());
    let rest = &rest[start..];
    if rest.starts_with(b"<!--") {
        return true;
    }
    TAGS.iter().any(|tag| {
        rest.len() > tag.len()
            && rest[..tag.len()].eq_ignore_ascii_case(tag)
            && matches!(rest[tag.len()], b' ' | b'>' | b'/')
    })
}

/// Whether the bytes match the signature of the file type. A custom type without a signature
/// passes; SVG is checked by its parser.
fn matches_signature(file_type: FileType, bytes: &[u8]) -> bool {
    let at = |offset: usize, expected: &[u8]| {
        bytes
            .get(offset..offset + expected.len())
            .is_some_and(|found| found == expected)
    };
    match file_type.signature {
        Signature::None => true,
        Signature::At(offset, expected) => at(offset, expected),
        Signature::Builtin => match file_type.handle {
            "jpeg" => at(0, &[0xFF, 0xD8, 0xFF]),
            "png" => at(0, &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
            "webp" => at(0, b"RIFF") && at(8, b"WEBP"),
            "gif" => at(0, b"GIF87a") || at(0, b"GIF89a"),
            "avif" => at(4, b"ftyp") && (at(8, b"avif") || at(8, b"avis")),
            "pdf" => at(0, b"%PDF-"),
            "mp4" => {
                const OTHERS: [&[u8; 4]; 9] = [
                    b"avif", b"avis", b"heic", b"heix", b"hevc", b"hevx", b"mif1", b"msf1", b"qt  ",
                ];
                at(4, b"ftyp") && bytes.len() >= 12 && !OTHERS.iter().any(|brand| at(8, *brand))
            }
            "mov" => at(4, b"ftyp") && at(8, b"qt  "),
            "webm" => at(0, &[0x1A, 0x45, 0xDF, 0xA3]),
            "mp3" => {
                at(0, b"ID3")
                    || (bytes.first() == Some(&0xFF)
                        && bytes.get(1).is_some_and(|b| b & 0xE0 == 0xE0))
            }
            "zip" => at(0, &[0x50, 0x4B, 0x03, 0x04]),
            _ => false,
        },
    }
}

/// The lowercase hex SHA-256 of the bytes.
fn checksum(bytes: &[u8]) -> String {
    super::hex(&Sha256::digest(bytes))
}

fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn le_u24(bytes: &[u8], at: usize) -> Option<u32> {
    let three = bytes.get(at..at + 3)?;
    Some(u32::from(three[0]) | (u32::from(three[1]) << 8) | (u32::from(three[2]) << 16))
}

/// The width and height of a PNG's `IHDR` chunk, the first chunk after the signature.
fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let (width, height) = (be_u32(bytes, 16)?, be_u32(bytes, 20)?);
    (width > 0 && height > 0).then_some((width, height))
}

/// The width and height of a JPEG's first start-of-frame marker, walking the segments from SOI.
fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        while *bytes.get(at)? != 0xFF {
            at += 1;
        }
        while *bytes.get(at)? == 0xFF {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        match marker {
            0xD8 | 0x01 | 0xD0..=0xD7 => continue,
            0xD9 | 0xDA => return None,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                let height = u32::from(be_u16(bytes, at + 3)?);
                let width = u32::from(be_u16(bytes, at + 5)?);
                return (width > 0 && height > 0).then_some((width, height));
            }
            _ => {
                let length = usize::from(be_u16(bytes, at)?);
                if length < 2 {
                    return None;
                }
                at += length;
            }
        }
    }
}

/// The RIFF chunks of a WebP after `WEBP`, as (fourcc, payload start, payload length).
fn riff_chunks(bytes: &[u8]) -> Vec<([u8; 4], usize, usize)> {
    let mut chunks = Vec::new();
    let mut at = 12;
    while let (Some(fourcc), Some(length)) = (bytes.get(at..at + 4), le_u32(bytes, at + 4)) {
        let Ok(length) = usize::try_from(length) else {
            break;
        };
        let mut name = [0; 4];
        name.copy_from_slice(fourcc);
        chunks.push((name, at + 8, length));
        at = match (at + 8).checked_add(length + (length & 1)) {
            Some(next) => next,
            None => break,
        };
    }
    chunks
}

/// The canvas size of a WebP: from `VP8X`, or from the first `VP8L` or `VP8 ` chunk.
fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    for (fourcc, start, _) in riff_chunks(bytes) {
        match &fourcc {
            b"VP8X" => return Some((le_u24(bytes, start + 4)? + 1, le_u24(bytes, start + 7)? + 1)),
            b"VP8L" => {
                if *bytes.get(start)? != 0x2F {
                    return None;
                }
                let bits = le_u32(bytes, start + 1)?;
                return Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1));
            }
            b"VP8 " => {
                if bytes.get(start + 3..start + 6)? != [0x9D, 0x01, 0x2A] {
                    return None;
                }
                let width = u32::from(le_u16(bytes, start + 6)? & 0x3FFF);
                let height = u32::from(le_u16(bytes, start + 8)? & 0x3FFF);
                return (width > 0 && height > 0).then_some((width, height));
            }
            _ => {}
        }
    }
    None
}

/// What the RIFF chunks of a WebP say about it.
enum WebpKind {
    Animated,
    Lossless,
    Lossy,
}

fn webp_chunks(bytes: &[u8]) -> WebpKind {
    let chunks = riff_chunks(bytes);
    if chunks.iter().any(|(fourcc, _, _)| fourcc == b"ANIM") {
        return WebpKind::Animated;
    }
    let image_data = chunks
        .iter()
        .find(|(fourcc, _, _)| fourcc == b"VP8L" || fourcc == b"VP8 ");
    if image_data.is_some_and(|(fourcc, _, _)| fourcc == b"VP8L") {
        WebpKind::Lossless
    } else {
        WebpKind::Lossy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(file_type: FileType, bytes: &[u8]) -> Result<FileFacts, Failure> {
        check(file_type, bytes, bytes.len() as u64, 52_428_800, 50_000_000).map(|(facts, _)| facts)
    }

    #[test]
    fn html_is_sniffed_after_a_bom_and_white_space() {
        assert!(looks_like_html(b"\xEF\xBB\xBF  \n<!doctype html><html>"));
        assert!(looks_like_html(b"<p>notes</p>"));
        assert!(looks_like_html(b"<!-- x -->"));
        assert!(looks_like_html(b"<a href=x>"));
        assert!(!looks_like_html(b"<abbr>"));
        assert!(!looks_like_html(b"%PDF-1.4"));
    }

    #[test]
    fn the_size_must_be_the_announced_one() {
        let failure = check(FileType::PDF, b"%PDF-1.4", 9, 100, 100)
            .map(|_| ())
            .expect_err("refused");
        assert_eq!(failure.key, keys::SIZE_MISMATCH);
        let failure = check(FileType::PDF, b"%PDF-1.4", 8, 7, 100)
            .map(|_| ())
            .expect_err("refused");
        assert_eq!(failure.key, keys::SIZE_MISMATCH);
    }

    #[test]
    fn a_header_over_the_pixel_limit_is_refused_before_decoding() {
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&10_000u32.to_be_bytes());
        png.extend_from_slice(&6_000u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);

        let failure = checked(FileType::PNG, &png).expect_err("refused");

        assert_eq!(
            failure,
            Failure {
                key: keys::TOO_MANY_PIXELS,
                max: Some(50)
            }
        );
    }

    #[test]
    fn a_signature_that_does_not_match_is_a_content_mismatch() {
        let failure = checked(FileType::PNG, &[0xFF, 0xD8, 0xFF, 0xE0]).expect_err("refused");
        assert_eq!(failure.key, keys::CONTENT_MISMATCH);
        let clip = [
            0, 0, 0, 32, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm', 0, 0, 0, 0,
        ];
        assert!(checked(FileType::MP4, &clip).is_ok());
        let mut avif = clip;
        avif[8..12].copy_from_slice(b"avif");
        assert_eq!(
            checked(FileType::MP4, &avif).expect_err("refused").key,
            keys::CONTENT_MISMATCH
        );
    }

    #[test]
    fn the_checksum_is_lowercase_hex() {
        assert_eq!(
            checksum(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
