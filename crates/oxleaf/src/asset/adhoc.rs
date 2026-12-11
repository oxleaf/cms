//! Ad-hoc sizes and the signed URLs of the transform endpoint.
//!
//! A template that needs a size no named transform declares asks for it with [`adhoc_url`]. The URL
//! is root-relative, so it works on every host of the app, and signed, so only the app can produce
//! one:
//!
//! ```text
//! /__oxleaf/assets/i/{signature}/{asset_id}/{spec}.{ext}
//! ```
//!
//! `{spec}` is the canonical form of the request (`w500`, `h200`, `w200-h200`,
//! `w200-h200-contain`, each with `-q{quality}` when the quality is not the format's default; or
//! `t-{transform}-{width}` for a planned derivative of a named transform), `{ext}` is `jpg`, `png`
//! or `webp`. The signature is the unpadded base64url form of HMAC-SHA256 over
//! `oxleaf.asset.transform.v1\n{asset_id}/{spec}.{ext}`, keyed with the raw `APP_KEY` string; a
//! signature under one of `APP_PREVIOUS_KEYS` still verifies, so rotating the key does not break
//! the URLs in cached pages at once. The URL never expires.

use base64ct::{Base64UrlUnpadded, Encoding as _};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use super::plan::{self, Encoding, ImageFacts};
use super::resolve::ResolvedAsset;
use super::transform::{Fit, OutputFormat};
use super::{AssetStore, derivatives, original_key, rows};
use crate::action::{Error, ErrorData, ErrorKind, Runtime};
use crate::id::AssetId;
use crate::schema::AssetKind;

/// The path before the signature.
pub(crate) const PREFIX: &str = "/__oxleaf/assets/i/";

/// What the signature covers before `{asset_id}/{spec}.{ext}`.
const CONTEXT: &str = "oxleaf.asset.transform.v1\n";

/// The largest width or height of an ad-hoc size.
const MAX_SIDE: u32 = 4096;

/// The length of a signature: 32 bytes in unpadded base64url.
pub(crate) const SIGNATURE_LEN: usize = 43;

/// An ad-hoc size of an image, for [`adhoc_url`].
///
/// ```ignore
/// adhoc_url(&asset, &AdHoc::width(500))?;
/// adhoc_url(&asset, &AdHoc::size(200, 200).fit(Fit::Contain).format(OutputFormat::Webp))?;
/// ```
///
/// A width or a height scales the image to it; `size` crops to the aspect ratio around the focal
/// point (`Fit::Cover`) or fits inside (`Fit::Contain`). An image is never scaled up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdHoc {
    width: Option<u32>,
    height: Option<u32>,
    fit: Option<Fit>,
    format: OutputFormat,
    quality: Option<u8>,
}

impl AdHoc {
    /// Scaled to this width: from 1 to 4096.
    #[must_use]
    pub fn width(px: u32) -> AdHoc {
        AdHoc::new(Some(px), None)
    }

    /// Scaled to this height: from 1 to 4096.
    #[must_use]
    pub fn height(px: u32) -> AdHoc {
        AdHoc::new(None, Some(px))
    }

    /// Cropped to this size around the focal point ([`Fit::Cover`]), unless [`fit`](Self::fit)
    /// says otherwise.
    #[must_use]
    pub fn size(width: u32, height: u32) -> AdHoc {
        AdHoc::new(Some(width), Some(height))
    }

    /// How the image fits the size; only after [`size`](Self::size).
    #[must_use]
    pub fn fit(mut self, fit: Fit) -> AdHoc {
        self.fit = Some(fit);
        self
    }

    /// The output format. Default [`OutputFormat::Auto`]: the image's fallback format.
    #[must_use]
    pub fn format(mut self, format: OutputFormat) -> AdHoc {
        self.format = format;
        self
    }

    /// The quality of a lossy format: from 1 to 100. Default per format (JPEG 80).
    #[must_use]
    pub fn quality(mut self, quality: u8) -> AdHoc {
        self.quality = Some(quality);
        self
    }

    fn new(width: Option<u32>, height: Option<u32>) -> AdHoc {
        AdHoc {
            width,
            height,
            fit: None,
            format: OutputFormat::Auto,
            quality: None,
        }
    }

    /// The first problem of the size, if any.
    fn problem(&self) -> Option<&'static str> {
        if [self.width, self.height]
            .into_iter()
            .flatten()
            .any(|px| !(1..=MAX_SIDE).contains(&px))
        {
            return Some("An ad-hoc width or height is from 1 to 4096.");
        }
        if self.quality.is_some_and(|q| !(1..=100).contains(&q)) {
            return Some("An ad-hoc quality is from 1 to 100.");
        }
        if self.fit.is_some() && (self.width.is_none() || self.height.is_none()) {
            return Some("An ad-hoc fit needs both a width and a height.");
        }
        None
    }
}

/// The URL of an ad-hoc size of a resolved asset: for a transformable image the signed,
/// root-relative URL of the transform endpoint; for a plain image (GIF, SVG, AVIF, animated WebP)
/// its `url`, because the original is served as it is. Pure: no I/O, no database access; it reads
/// `APP_KEY` from the app's configuration.
///
/// # Errors
///
/// `InvalidInput` for an asset that is not an image, a width or height outside 1 to 4096, a quality
/// outside 1 to 100, or a fit without both a width and a height. `Internal` when the app has no
/// `APP_KEY`.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub fn adhoc_url(asset: &ResolvedAsset, spec: &AdHoc) -> Result<String, Error> {
    if let Some(problem) = spec.problem() {
        return Err(Error::invalid_input("", "range", problem));
    }
    if asset.kind != AssetKind::Image {
        return Err(Error::invalid_input(
            "",
            "format",
            "Only an image has ad-hoc sizes.",
        ));
    }
    let Some(facts) = asset.image else {
        return Ok(asset.url.clone());
    };
    signed_size_url(asset.id, &facts, spec)
}

/// [`adhoc_url`] of the asset with this identifier, read from the library: the admin's way to a
/// bounded image of an asset it shows (the asset detail). `None` for an asset that does not exist,
/// is in the trash or is not an image.
///
/// # Errors
///
/// `InvalidInput` for a spec [`adhoc_url`] refuses; `Unavailable` when the asset disk gives no URL;
/// the storage errors of the read; `Internal` when the app has no `APP_KEY`.
pub(crate) async fn adhoc_url_of(
    runtime: &Runtime,
    id: AssetId,
    spec: &AdHoc,
) -> Result<Option<String>, Error> {
    if let Some(problem) = spec.problem() {
        return Err(Error::invalid_input("", "range", problem));
    }
    let exec = runtime.reader.exec();
    let Some(row) = rows::by_id(&exec, id)
        .await?
        .filter(|row| row.trashed_at.is_none() && row.kind() == AssetKind::Image)
    else {
        return Ok(None);
    };
    match derivatives::image_facts(&row) {
        Some(facts) => signed_size_url(id, &facts, spec).map(Some),
        None => Ok(Some(
            AssetStore::current()
                .await
                .url(&original_key(id, &row.storage_name))
                .await?,
        )),
    }
}

/// The signed URL of an ad-hoc size of a transformable image.
fn signed_size_url(id: AssetId, facts: &ImageFacts, spec: &AdHoc) -> Result<String, Error> {
    let encoding = *plan::format_list(spec.format, facts)
        .last()
        .unwrap_or(&Encoding::Jpeg);
    let size = Spec::Size {
        width: spec.width,
        height: spec.height,
        contain: spec.fit == Some(Fit::Contain),
        quality: spec.quality,
    };
    transform_url(id, &size.canonical(encoding), encoding.extension())
}

/// The request a transform URL names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Spec {
    /// An ad-hoc size.
    Size {
        width: Option<u32>,
        height: Option<u32>,
        /// `Fit::Contain` (only with both a width and a height); else `Fit::Cover`.
        contain: bool,
        quality: Option<u8>,
    },
    /// A planned derivative of a named transform, by its width.
    Named { transform: String, width: u32 },
}

impl Spec {
    /// Reads a spec in its canonical form for an output in `encoding`; `None` for any other
    /// spelling.
    pub(crate) fn parse(text: &str, encoding: Encoding) -> Option<Spec> {
        let spec = Spec::read(text)?;
        (spec.canonical(encoding) == text).then_some(spec)
    }

    fn read(text: &str) -> Option<Spec> {
        if let Some(rest) = text.strip_prefix("t-") {
            let (transform, width) = rest.rsplit_once('-')?;
            let valid = !transform.is_empty()
                && transform
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
            if !valid {
                return None;
            }
            return Some(Spec::Named {
                transform: transform.to_owned(),
                width: number(width, MAX_SIDE)?,
            });
        }
        let mut parts = text.split('-').peekable();
        let first = parts.next()?;
        let (width, height) = match first.split_at_checked(1)? {
            ("w", px) => {
                let width = number(px, MAX_SIDE)?;
                let next = parts.peek().copied();
                let height = match next.and_then(|part| part.strip_prefix('h')) {
                    Some(px) => {
                        let height = number(px, MAX_SIDE)?;
                        parts.next();
                        Some(height)
                    }
                    None => None,
                };
                (Some(width), height)
            }
            ("h", px) => (None, Some(number(px, MAX_SIDE)?)),
            _ => return None,
        };
        let contain = height.is_some() && width.is_some() && parts.next_if_eq(&"contain").is_some();
        let quality = match parts.next() {
            Some(part) => Some(u8::try_from(number(part.strip_prefix('q')?, 100)?).ok()?),
            None => None,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Spec::Size {
            width,
            height,
            contain,
            quality,
        })
    }

    /// The canonical form for an output in `encoding`: the quality only when it is not the
    /// format's default.
    pub(crate) fn canonical(&self, encoding: Encoding) -> String {
        match self {
            Spec::Named { transform, width } => format!("t-{transform}-{width}"),
            Spec::Size {
                width,
                height,
                contain,
                quality,
            } => {
                let mut text = match (width, height) {
                    (Some(width), Some(height)) if *contain => {
                        format!("w{width}-h{height}-contain")
                    }
                    (Some(width), Some(height)) => format!("w{width}-h{height}"),
                    (Some(width), None) => format!("w{width}"),
                    (None, Some(height)) => format!("h{height}"),
                    (None, None) => String::new(),
                };
                if let Some(quality) = quality.filter(|q| Some(*q) != encoding.default_quality()) {
                    text.push_str(&format!("-q{quality}"));
                }
                text
            }
        }
    }
}

/// A decimal number from 1 to `max` without leading zeros.
fn number(text: &str, max: u32) -> Option<u32> {
    if text.is_empty() || text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>()
        .ok()
        .filter(|value| (1..=max).contains(value))
}

/// The signed, root-relative URL of the transform endpoint for `{asset}/{spec}.{ext}`.
///
/// # Errors
///
/// `Internal` when the app has no `APP_KEY`.
pub(crate) fn transform_url(asset: AssetId, spec: &str, ext: &str) -> Result<String, Error> {
    let config = laravel::config();
    let key = config
        .app
        .key
        .as_deref()
        .filter(|key| !key.is_empty())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::Internal,
                "APP_KEY is not set, so no transform URL can be signed.",
                ErrorData::None,
            )
        })?;
    let target = format!("{asset}/{spec}.{ext}");
    Ok(format!(
        "{PREFIX}{}/{target}",
        Base64UrlUnpadded::encode_string(&tag(key.as_bytes(), &target))
    ))
}

/// Whether `signature` signs `{asset}/{spec}.{ext}` under `APP_KEY` or one of
/// `APP_PREVIOUS_KEYS`, each compared in constant time.
pub(crate) fn verify(signature: &str, target: &str) -> bool {
    let mut bytes = [0_u8; 32];
    let Ok(decoded) = Base64UrlUnpadded::decode(signature, &mut bytes) else {
        return false;
    };
    if decoded.len() != bytes.len() {
        return false;
    }
    let config = laravel::config();
    let keys = config.app.key.iter().chain(&config.app.previous_keys);
    let mut valid = false;
    for key in keys.filter(|key| !key.is_empty()) {
        valid |= mac(key.as_bytes(), target).verify_slice(&bytes).is_ok();
    }
    valid
}

fn mac(key: &[u8], target: &str) -> Hmac<Sha256> {
    // An HMAC takes a key of any length.
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key)
        .unwrap_or_else(|_| unreachable!("HMAC accepts every key length"));
    mac.update(CONTEXT.as_bytes());
    mac.update(target.as_bytes());
    mac
}

fn tag(key: &[u8], target: &str) -> [u8; 32] {
    mac(key, target).finalize().into_bytes().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: Option<u32>, height: Option<u32>, contain: bool, quality: Option<u8>) -> Spec {
        Spec::Size {
            width,
            height,
            contain,
            quality,
        }
    }

    #[test]
    fn canonical_specs_read_back() {
        let cases = [
            ("w500", Encoding::Jpeg, size(Some(500), None, false, None)),
            ("h200", Encoding::Png, size(None, Some(200), false, None)),
            (
                "w200-h200",
                Encoding::Jpeg,
                size(Some(200), Some(200), false, None),
            ),
            (
                "w200-h200-contain-q60",
                Encoding::WebpLossless,
                size(Some(200), Some(200), true, Some(60)),
            ),
            (
                "w500-q70",
                Encoding::Jpeg,
                size(Some(500), None, false, Some(70)),
            ),
            (
                "t-oxleaf-thumb-480",
                Encoding::Jpeg,
                Spec::Named {
                    transform: "oxleaf-thumb".to_owned(),
                    width: 480,
                },
            ),
        ];
        for (text, encoding, expected) in cases {
            assert_eq!(
                Spec::parse(text, encoding),
                Some(expected.clone()),
                "{text}"
            );
            assert_eq!(expected.canonical(encoding), text);
        }
    }

    #[test]
    fn other_spellings_are_not_specs() {
        for text in [
            "",
            "w",
            "w0",
            "w05",
            "w4097",
            "w+5",
            "w500-q80",
            "w500-q0",
            "w500-q101",
            "h200-w100",
            "w200-contain",
            "w200-h200-cover",
            "w200-h200-q60-contain",
            "x500",
            "w500-",
            "t-card",
            "t--300",
            "t-Card-300",
            "t-card-0300",
            "w500-q60-q60",
        ] {
            assert_eq!(Spec::parse(text, Encoding::Jpeg), None, "{text}");
        }
    }

    #[test]
    fn the_tag_is_hmac_sha256_over_the_context_and_the_target() {
        // RFC 4231 test case 2 checks the primitive; here the message is the context plus target.
        let mut reference = <Hmac<Sha256> as KeyInit>::new_from_slice(b"Jefe").unwrap();
        reference.update(b"what do ya want for nothing?");
        assert_eq!(
            crate::asset::hex(&reference.finalize().into_bytes()),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let target = "5d0f3c1a-8a55-4f0e-9b7e-2f1c0a9d4e10/w500.jpg";
        let mut whole = <Hmac<Sha256> as KeyInit>::new_from_slice(b"k").unwrap();
        whole.update(format!("oxleaf.asset.transform.v1\n{target}").as_bytes());
        assert_eq!(
            tag(b"k", target),
            <[u8; 32]>::from(whole.finalize().into_bytes())
        );
        assert_eq!(
            Base64UrlUnpadded::encode_string(&tag(b"k", target)).len(),
            SIGNATURE_LEN
        );
    }
}
