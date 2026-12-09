//! The file types and the asset settings of an app: `Oxleaf::assets`, fixed at boot.
//!
//! The registry of file types is fixed in code. A site chooses which of them it allows, may add a
//! custom type of the class `file`, and may change the two upload limits. Boot check 7 refuses a
//! registration that breaks a rule, with one line per error, each starting with `oxleaf: assets:`.

use std::fmt;

use serde::Serialize;

use super::AssetKind;
use super::transform::{Transform, TransformJson, transform_problems};

/// The default largest upload: 52,428,800 bytes (50 MiB).
const DEFAULT_MAX_UPLOAD_BYTES: u64 = 52_428_800;

/// The default largest raster image: 50,000,000 pixels.
const DEFAULT_MAX_IMAGE_PIXELS: u64 = 50_000_000;

/// The range of `max_upload_bytes`: 1 byte to 5 GiB.
const MAX_UPLOAD_BYTES_RANGE: std::ops::RangeInclusive<u64> = 1..=5_368_709_120;

/// The range of `max_image_pixels`.
const MAX_IMAGE_PIXELS_RANGE: std::ops::RangeInclusive<u64> = 1..=268_435_456;

/// Extensions no file type may have: an HTML document is never stored on the public disk.
pub(crate) const DENIED_EXTENSIONS: [&str; 5] = ["html", "htm", "xhtml", "xht", "shtml"];

/// How the module processes a file of a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileClass {
    /// Dimensions are read and the image can be transformed: JPEG, PNG and WebP.
    Raster,
    /// An image that is never transformed: GIF, SVG and AVIF.
    PlainImage,
    /// Stored as it is.
    File,
}

/// How the first bytes of a file prove its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signature {
    /// A registry type: the rule its handle names.
    Builtin,
    /// A custom type: these bytes at this offset.
    At(usize, &'static [u8]),
    /// A custom type without a signature: any bytes pass.
    None,
}

/// A file type: a handle, extensions, one media type, a kind, a signature and a class.
///
/// ```ignore
/// ox.assets(|assets| {
///     assets.allow(FileType::defaults().into_iter().chain([
///         FileType::custom("docx", &["docx"], "application/vnd.openxmlformats-officedocument.wordprocessingml.document", AssetKind::Document)
///             .signature(0, &[0x50, 0x4B, 0x03, 0x04]),
///     ]));
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType {
    pub(crate) handle: &'static str,
    pub(crate) extensions: &'static [&'static str],
    pub(crate) media_type: &'static str,
    pub(crate) kind: AssetKind,
    pub(crate) class: FileClass,
    pub(crate) signature: Signature,
    /// Declared with [`FileType::custom`].
    pub(crate) custom: bool,
}

impl FileType {
    const fn registry(
        handle: &'static str,
        extensions: &'static [&'static str],
        media_type: &'static str,
        kind: AssetKind,
        class: FileClass,
    ) -> FileType {
        FileType {
            handle,
            extensions,
            media_type,
            kind,
            class,
            signature: Signature::Builtin,
            custom: false,
        }
    }

    /// JPEG (`jpeg`): `.jpg` and `.jpeg`, `image/jpeg`; a raster image that can be transformed.
    pub const JPEG: FileType = FileType::registry(
        "jpeg",
        &["jpg", "jpeg"],
        "image/jpeg",
        AssetKind::Image,
        FileClass::Raster,
    );
    /// PNG (`png`): `.png`, `image/png`; a raster image that can be transformed.
    pub const PNG: FileType = FileType::registry(
        "png",
        &["png"],
        "image/png",
        AssetKind::Image,
        FileClass::Raster,
    );
    /// WebP (`webp`): `.webp`, `image/webp`; a raster image that can be transformed.
    pub const WEBP: FileType = FileType::registry(
        "webp",
        &["webp"],
        "image/webp",
        AssetKind::Image,
        FileClass::Raster,
    );
    /// GIF (`gif`): `.gif`, `image/gif`; an image that is never transformed.
    pub const GIF: FileType = FileType::registry(
        "gif",
        &["gif"],
        "image/gif",
        AssetKind::Image,
        FileClass::PlainImage,
    );
    /// SVG (`svg`): `.svg`, `image/svg+xml`; an image that is never transformed.
    pub const SVG: FileType = FileType::registry(
        "svg",
        &["svg"],
        "image/svg+xml",
        AssetKind::Image,
        FileClass::PlainImage,
    );
    /// AVIF (`avif`): `.avif`, `image/avif`; an image that is never transformed.
    pub const AVIF: FileType = FileType::registry(
        "avif",
        &["avif"],
        "image/avif",
        AssetKind::Image,
        FileClass::PlainImage,
    );
    /// PDF (`pdf`): `.pdf`, `application/pdf`; a document stored as it is.
    pub const PDF: FileType = FileType::registry(
        "pdf",
        &["pdf"],
        "application/pdf",
        AssetKind::Document,
        FileClass::File,
    );
    /// MP4 (`mp4`): `.mp4` and `.m4v`, `video/mp4`; a video stored as it is.
    pub const MP4: FileType = FileType::registry(
        "mp4",
        &["mp4", "m4v"],
        "video/mp4",
        AssetKind::Video,
        FileClass::File,
    );
    /// QuickTime (`mov`): `.mov`, `video/quicktime`; a video stored as it is.
    pub const MOV: FileType = FileType::registry(
        "mov",
        &["mov"],
        "video/quicktime",
        AssetKind::Video,
        FileClass::File,
    );
    /// WebM (`webm`): `.webm`, `video/webm`; a video stored as it is.
    pub const WEBM: FileType = FileType::registry(
        "webm",
        &["webm"],
        "video/webm",
        AssetKind::Video,
        FileClass::File,
    );
    /// MP3 (`mp3`): `.mp3`, `audio/mpeg`; an asset of the kind `other`, stored as it is.
    pub const MP3: FileType = FileType::registry(
        "mp3",
        &["mp3"],
        "audio/mpeg",
        AssetKind::Other,
        FileClass::File,
    );
    /// ZIP (`zip`): `.zip`, `application/zip`; an asset of the kind `other`, stored as it is.
    pub const ZIP: FileType = FileType::registry(
        "zip",
        &["zip"],
        "application/zip",
        AssetKind::Other,
        FileClass::File,
    );

    /// Every type of the registry, in its order.
    pub(crate) const REGISTRY: [FileType; 12] = [
        FileType::JPEG,
        FileType::PNG,
        FileType::WEBP,
        FileType::GIF,
        FileType::SVG,
        FileType::AVIF,
        FileType::PDF,
        FileType::MP4,
        FileType::MOV,
        FileType::WEBM,
        FileType::MP3,
        FileType::ZIP,
    ];

    /// The types allowed without configuration: JPEG, PNG, WebP, GIF, SVG, PDF and MP4.
    #[must_use]
    pub fn defaults() -> Vec<FileType> {
        vec![
            FileType::JPEG,
            FileType::PNG,
            FileType::WEBP,
            FileType::GIF,
            FileType::SVG,
            FileType::PDF,
            FileType::MP4,
        ]
    }

    /// A type of the app's own, of the class `file`: stored as it is, never an image. Without
    /// [`signature`](Self::signature) any bytes pass its content check.
    #[must_use]
    pub fn custom(
        handle: &'static str,
        extensions: &'static [&'static str],
        media_type: &'static str,
        kind: AssetKind,
    ) -> FileType {
        FileType {
            handle,
            extensions,
            media_type,
            kind,
            class: FileClass::File,
            signature: Signature::None,
            custom: true,
        }
    }

    /// The bytes a file of a custom type has at `offset`. A registry type keeps its own rule.
    #[must_use]
    pub fn signature(mut self, offset: usize, bytes: &'static [u8]) -> FileType {
        if self.custom {
            self.signature = Signature::At(offset, bytes);
        }
        self
    }

    /// The handle: `jpeg`, or a custom type's.
    #[must_use]
    pub fn handle(&self) -> &'static str {
        self.handle
    }

    /// The media type a file of this type is served and stored with.
    #[must_use]
    pub fn media_type(&self) -> &'static str {
        self.media_type
    }

    /// The asset kind of a file of this type.
    #[must_use]
    pub fn kind(&self) -> AssetKind {
        self.kind
    }

    /// Whether the type lists `extension`, compared in ASCII lowercase.
    pub(crate) fn lists(&self, extension: &str) -> bool {
        self.extensions
            .iter()
            .any(|listed| listed.eq_ignore_ascii_case(extension))
    }

    fn json(&self) -> FileTypeJson {
        FileTypeJson {
            handle: self.handle.to_owned(),
            extensions: self
                .extensions
                .iter()
                .map(|ext| (*ext).to_owned())
                .collect(),
            media_type: self.media_type.to_owned(),
            kind: self.kind,
        }
    }
}

/// The asset settings a site registers with `Oxleaf::assets`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetConfig {
    max_upload_bytes: u64,
    max_image_pixels: u64,
    /// `None`: [`FileType::defaults`].
    allowed: Option<Vec<FileType>>,
}

impl Default for AssetConfig {
    fn default() -> Self {
        AssetConfig {
            max_upload_bytes: DEFAULT_MAX_UPLOAD_BYTES,
            max_image_pixels: DEFAULT_MAX_IMAGE_PIXELS,
            allowed: None,
        }
    }
}

impl AssetConfig {
    /// The largest file an upload may have, in bytes: from 1 to 5,368,709,120. Default 52,428,800.
    pub fn max_upload_bytes(&mut self, bytes: u64) -> &mut Self {
        self.max_upload_bytes = bytes;
        self
    }

    /// The most pixels (width × height) a raster image may have: from 1 to 268,435,456. Default
    /// 50,000,000.
    pub fn max_image_pixels(&mut self, pixels: u64) -> &mut Self {
        self.max_image_pixels = pixels;
        self
    }

    /// The allowed file types, in this order; replaces the allowed list.
    pub fn allow(&mut self, types: impl IntoIterator<Item = FileType>) -> &mut Self {
        self.allowed = Some(types.into_iter().collect());
        self
    }
}

impl crate::Oxleaf {
    /// Asset settings: the allowed file types and the upload limits.
    ///
    /// ```ignore
    /// ox.assets(|assets| {
    ///     assets.max_upload_bytes(20 * 1024 * 1024).allow([FileType::JPEG, FileType::PNG]);
    /// });
    /// ```
    pub fn assets(&mut self, configure: impl FnOnce(&mut AssetConfig)) -> &mut Self {
        configure(&mut self.assets);
        self
    }
}

/// The asset settings an app booted with: a finished instance of its container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AssetSettings {
    pub(crate) max_upload_bytes: u64,
    pub(crate) max_image_pixels: u64,
    /// In registration order.
    pub(crate) file_types: Vec<FileType>,
    /// The registered image transforms, in registration order, without the built-in thumbnail.
    pub(crate) transforms: Vec<Transform>,
}

impl Default for AssetSettings {
    fn default() -> Self {
        AssetSettings {
            max_upload_bytes: DEFAULT_MAX_UPLOAD_BYTES,
            max_image_pixels: DEFAULT_MAX_IMAGE_PIXELS,
            file_types: FileType::defaults(),
            transforms: Vec::new(),
        }
    }
}

impl AssetSettings {
    /// The settings of a registration and its transforms, or every rule they break.
    pub(crate) fn build(
        config: &AssetConfig,
        transforms: &[Transform],
    ) -> Result<AssetSettings, AssetSettingsError> {
        let mut errors = Vec::new();
        if !MAX_UPLOAD_BYTES_RANGE.contains(&config.max_upload_bytes) {
            errors.push("max_upload_bytes is out of range".to_owned());
        }
        if !MAX_IMAGE_PIXELS_RANGE.contains(&config.max_image_pixels) {
            errors.push("max_image_pixels is out of range".to_owned());
        }
        let file_types = config.allowed.clone().unwrap_or_else(FileType::defaults);
        if file_types.is_empty() {
            errors.push("no file types allowed".to_owned());
        }
        let mut seen: Vec<String> = Vec::new();
        for file_type in &file_types {
            if file_type.custom {
                let registry_handle = FileType::REGISTRY
                    .iter()
                    .any(|registry| registry.handle == file_type.handle);
                if !crate::site::is_type_handle(file_type.handle) || registry_handle {
                    errors.push(format!("invalid file type handle \"{}\"", file_type.handle));
                }
                if file_type.kind == AssetKind::Image {
                    errors.push(format!(
                        "custom file type \"{}\" cannot be an image",
                        file_type.handle
                    ));
                }
                for extension in file_type.extensions {
                    let lower = extension.to_ascii_lowercase();
                    if DENIED_EXTENSIONS.contains(&lower.as_str()) {
                        errors.push(format!("extension \"{extension}\" is never allowed"));
                    }
                }
            }
            for extension in file_type.extensions {
                let lower = extension.to_ascii_lowercase();
                if seen.contains(&lower) {
                    errors.push(format!("extension \"{extension}\" is declared twice"));
                } else {
                    seen.push(lower);
                }
            }
        }
        let transform_errors = transform_problems(transforms);
        if errors.is_empty() && transform_errors.is_empty() {
            Ok(AssetSettings {
                max_upload_bytes: config.max_upload_bytes,
                max_image_pixels: config.max_image_pixels,
                file_types,
                transforms: transforms.to_vec(),
            })
        } else {
            Err(AssetSettingsError(errors, transform_errors))
        }
    }

    /// The allowed type that lists the extension of a normalized filename; `None` without an
    /// extension, for a denied one and for one no allowed type lists.
    pub(crate) fn type_of(&self, filename: &str) -> Option<FileType> {
        let (_, extension) = filename.rsplit_once('.')?;
        let extension = extension.to_ascii_lowercase();
        if extension.is_empty() || DENIED_EXTENSIONS.contains(&extension.as_str()) {
            return None;
        }
        self.file_types
            .iter()
            .find(|file_type| file_type.lists(&extension))
            .copied()
    }

    /// The allowed type with this handle.
    #[allow(dead_code, reason = "finalizing an upload reads its type by handle")]
    pub(crate) fn type_by_handle(&self, handle: &str) -> Option<FileType> {
        self.file_types
            .iter()
            .find(|file_type| file_type.handle == handle)
            .copied()
    }

    /// The member `assets` of `schema_describe`.
    pub(crate) fn json(&self) -> AssetsConfigJson {
        AssetsConfigJson {
            max_upload_bytes: self.max_upload_bytes,
            max_image_pixels: self.max_image_pixels,
            file_types: self.file_types.iter().map(FileType::json).collect(),
            transforms: self.transforms.iter().map(Transform::json).collect(),
        }
    }
}

/// Why the asset settings or the transforms of a registration are refused: one line per rule
/// broken, those of the settings starting with `oxleaf: assets:`, those of a transform with
/// `oxleaf: transform "{handle}":`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AssetSettingsError(pub(crate) Vec<String>, pub(crate) Vec<String>);

impl fmt::Display for AssetSettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<String> = self
            .0
            .iter()
            .map(|error| format!("oxleaf: assets: {error}"))
            .chain(self.1.iter().map(|error| format!("oxleaf: {error}")))
            .collect();
        f.write_str(&lines.join("\n"))
    }
}

/// The member `assets` of the `schema_describe` output: the upload limits, the allowed file types
/// and the transforms, each list in registration order. The admin checks a file in the browser
/// with it before it asks for an upload URL.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AssetsConfigJson {
    /// The largest file an upload may have, in bytes.
    pub max_upload_bytes: u64,
    /// The most pixels (width × height) a raster image may have.
    pub max_image_pixels: u64,
    /// The allowed file types, in registration order.
    pub file_types: Vec<FileTypeJson>,
    /// The registered image transforms, without the built-in thumbnail.
    pub transforms: Vec<TransformJson>,
}

/// One allowed file type in [`AssetsConfigJson`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct FileTypeJson {
    /// The handle of the type, such as `jpeg`.
    pub handle: String,
    /// The filename extensions the type lists, without the dot, as declared.
    pub extensions: Vec<String>,
    /// The media type a file of this type is served and stored with.
    pub media_type: String,
    /// The asset kind of a file of this type.
    pub kind: AssetKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(configure: impl FnOnce(&mut AssetConfig)) -> Vec<String> {
        let mut config = AssetConfig::default();
        configure(&mut config);
        AssetSettings::build(&config, &[])
            .expect_err("the settings are refused")
            .0
    }

    #[test]
    fn the_defaults_allow_seven_types_and_the_registry_limits() {
        let settings = AssetSettings::build(&AssetConfig::default(), &[]).expect("valid");

        let handles: Vec<&str> = settings.file_types.iter().map(FileType::handle).collect();
        assert_eq!(handles, ["jpeg", "png", "webp", "gif", "svg", "pdf", "mp4"]);
        assert_eq!(settings.max_upload_bytes, 52_428_800);
        assert_eq!(settings.max_image_pixels, 50_000_000);
    }

    #[test]
    fn each_rule_of_the_registration_has_its_message() {
        assert_eq!(
            refused(|assets| {
                assets.max_image_pixels(268_435_457);
            }),
            ["max_image_pixels is out of range"]
        );
        assert_eq!(
            refused(|assets| {
                assets.allow([FileType::custom(
                    "page",
                    &["HTM"],
                    "text/html",
                    AssetKind::Document,
                )]);
            }),
            ["extension \"HTM\" is never allowed"]
        );
    }

    #[test]
    fn a_type_is_found_by_its_extension_in_any_case() {
        let settings = AssetSettings::default();

        assert_eq!(settings.type_of("a.JPEG"), Some(FileType::JPEG));
        assert_eq!(settings.type_of("a.avif"), None);
        assert_eq!(settings.type_of("page.html"), None);
        assert_eq!(settings.type_of("noext"), None);
    }

    #[test]
    fn a_signature_is_for_custom_types_only() {
        assert_eq!(FileType::PNG.signature(0, b"x"), FileType::PNG);
        assert_eq!(
            FileType::custom("raw", &["raw"], "x/raw", AssetKind::Other)
                .signature(2, b"ab")
                .signature,
            Signature::At(2, b"ab")
        );
    }
}
