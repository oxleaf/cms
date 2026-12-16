//! The asset library: files with metadata in one library per install.
//!
//! An asset is not a leaf: it has no content type, no place in a tree, no document and no site
//! group. Its alt text and title are kept per site, its credit and focal point once. Every object of
//! every asset lives on one storage disk, `oxleaf-assets` ([`AssetStore::DISK`]), under keys built
//! from the asset's identifier, so a move or a rename never changes a URL. The database holds keys,
//! never URLs: a URL is computed when it is returned, with the framework's `Disk::url`.
//!
//! - [`FileType`], [`AssetConfig`] and `Oxleaf::assets`: which files a site accepts and the upload
//!   limits, fixed at boot.
//! - [`AssetStore`]: the thin wrapper over the disk that every operation of this module goes
//!   through.
//! - [`import`]: how seeds and fixtures create assets with fixed identifiers and times, below the
//!   dispatcher.
//! - Upload: the read `upload_url` ([`UploadUrl`]), the upload endpoint
//!   `PUT /__oxleaf/assets/upload/{upload}`, which validates the bytes before it stores them, and
//!   `CreateAsset`, which finalizes an upload into an asset; [`stage_upload`] for uploads without a
//!   browser. The scheduled job `uploads.sweep` removes uploads that were never finalized.
//! - The reads `asset_list`, `asset_get`, `asset_usages` and `folder_list` ([`AssetList`],
//!   [`AssetGet`], [`AssetUsages`], [`FolderList`]).
//! - Changing the library: [`UpdateAsset`] (filename, credit, focal point, alt text and title per
//!   site), [`MoveAsset`], [`CreateFolder`] and [`DeleteFolder`].
//! - The trash: [`DeleteAsset`] moves an asset to the trash and its objects to an unguessable trash
//!   prefix, [`RestoreAsset`] brings it back, and [`purge`] removes it for good with its files.
//! - Image transforms: [`Transform`] and `Oxleaf::transform` name the sizes an image is wanted
//!   in; every transformable image (JPEG, PNG and still WebP) gets its derivatives, in JPEG, PNG or
//!   lossless WebP, when it is uploaded, and `asset_get` lists them. [`transforms`] lists the
//!   registered ones. A derivative that is missing is generated on its first request through
//!   the transform endpoint `GET /__oxleaf/assets/i/{signature}/{asset_id}/{spec}.{ext}`, which
//!   also serves the signed ad-hoc sizes of [`adhoc_url`] and [`AdHoc`].
//! - [`resolve`]: the data of assets as leaf props carry it ([`ResolvedAsset`]), for one site.
//! - [`lookup`]: the kind and trash state of assets, for the modules that reference them.
//!
//! The free functions act on the current app, like the framework's own facades: they run inside a
//! request, a console command, a job or `Application::scope`.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

mod adhoc;
mod config;
mod create;
mod derivatives;
pub(crate) mod endpoint;
mod engine;
mod filename;
mod folder;
mod generate;
mod import;
mod on_demand;
mod plan;
mod read;
mod resolve;
pub(crate) mod rows;
mod store;
mod svg;
mod sweep;
#[cfg(feature = "testing")]
pub mod testing;
mod transform;
mod trash;
mod update;
mod upload;
mod usages;
mod validate;
mod view;

use serde::{Deserialize, Serialize};

pub(crate) use self::adhoc::adhoc_url_of;
pub use self::adhoc::{AdHoc, adhoc_url};
pub use self::config::{AssetConfig, AssetsConfigJson, FileType, FileTypeJson};
pub(crate) use self::config::{AssetSettings, AssetSettingsError};
pub use self::create::{CreateAsset, CreatedAsset};
pub use self::derivatives::{AssetTransform, DeclaredTransform, DerivativeView, TransformCrop};
pub use self::folder::{
    CreateFolder, CreatedFolder, DeleteFolder, DeletedFolder, FolderItem, FolderList, FolderListing,
};
pub use self::generate::GenerateTransforms;
pub(crate) use self::generate::{TransformsReport, TransformsRun, run_transforms};
pub use self::import::{ImportAsset, ImportDerivatives, ImportTrashed, import};
pub(crate) use self::read::summaries as asset_summaries;
pub use self::read::{AssetGet, AssetList, AssetPage};
pub use self::resolve::{ImageSource, ResolvedAsset, ResolvedTransform, resolve};
pub use self::rows::{AssetState, lookup};
pub use self::store::AssetStore;
pub(crate) use self::sweep::UploadsSweep;
pub use self::transform::{Fit, OutputFormat, Transform, TransformJson, transforms};
pub(crate) use self::trash::trash_below;
pub use self::trash::{DeleteAsset, DeletedAsset, PurgedAsset, RestoreAsset, RestoredAsset, purge};
pub use self::update::{
    FocalPointInput, MetaInput, MoveAsset, MovedAsset, UpdateAsset, UpdatedAsset,
};
pub use self::upload::{UploadTicket, UploadUrl, stage_upload};
pub use self::usages::{AssetUsage, AssetUsageList, AssetUsages};
pub use self::view::{AssetDetail, AssetView};
pub use crate::id::UploadId;
/// What kind of file an asset is: `image`, `document`, `video` or `other`, the asset type filter
/// of `asset_list`.
pub use crate::schema::AssetKind;

pub(crate) use self::filename::normalize_filename;
pub(crate) use self::filename::with_suffix;
pub(crate) use self::folder::{path_key, recreate_path, validate_path};
pub(crate) use self::rows::{hand_off_search, states_in, target_states};
pub(crate) use self::validate::{FileFacts, validate_file};

use crate::action::Actor;
use crate::id::AssetId;
use crate::storage::Version;
use laravel::time::Timestamp;

/// An asset in the library, as the module stores it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    /// The identifier of the asset.
    pub id: AssetId,
    /// The version of the asset: 1 when created, one more with every committed write to it.
    pub version: Version,
    /// Normalized, with its extension.
    pub filename: String,
    /// The folder path; `""` is the root.
    pub folder: String,
    /// The asset kind, from its file type.
    pub kind: AssetKind,
    /// The handle of its file type: `jpeg`, `pdf`, a custom type's handle.
    pub file_type: String,
    /// From the file type registry, never from the client.
    pub media_type: String,
    /// Bytes.
    pub size: u64,
    /// Display pixels, after the EXIF orientation; `None` when unknown.
    pub width: Option<u32>,
    /// Display pixels, after the EXIF orientation; `None` when unknown.
    pub height: Option<u32>,
    /// Whether Oxleaf generates derivatives of the asset: a JPEG, PNG or still WebP image.
    pub transformable: bool,
    /// `Some` for an image, `None` otherwise.
    pub focal_point: Option<FocalPoint>,
    /// The credit line of the asset; `""` for none.
    pub credit: String,
    /// Who uploaded the asset.
    pub uploaded_by: Actor,
    /// When the asset was created.
    pub created_at: Timestamp,
    /// Who last changed the asset.
    pub updated_by: Actor,
    /// When the asset was last changed.
    pub updated_at: Timestamp,
}

/// The point of an image that a crop keeps in view: percent of the width and the height, each 0
/// to 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FocalPoint {
    /// The horizontal position, in percent of the width from the left edge.
    #[schemars(range(max = 100))]
    pub x: u8,
    /// The vertical position, in percent of the height from the top edge.
    #[schemars(range(max = 100))]
    pub y: u8,
}

impl FocalPoint {
    /// 50 / 50: the focal point of a new image.
    pub const CENTER: FocalPoint = FocalPoint { x: 50, y: 50 };
}

/// The alt text and the title of an asset on one site; `""` means empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AssetMeta {
    /// The alt text of the asset on the site.
    pub alt: String,
    /// The title of the asset on the site.
    pub title: String,
}

/// The message keys of the asset library. The admin's bundles ship their English and Dutch texts;
/// a problem carries only the key.
pub(crate) mod keys {
    /// "This file type isn't allowed." / "Dit bestandstype is niet toegestaan."
    pub(crate) const TYPE_NOT_ALLOWED: &str = "asset.upload.typeNotAllowed";
    /// "This file is empty." / "Dit bestand is leeg."
    pub(crate) const EMPTY: &str = "asset.upload.empty";
    /// "Larger than {max}." / "Groter dan {max}."; argument `max_bytes`.
    pub(crate) const TOO_LARGE: &str = "asset.upload.tooLarge";
    /// "The file didn't arrive. Try again." / "Het bestand is niet aangekomen. Probeer het opnieuw."
    pub(crate) const MISSING: &str = "asset.upload.missing";
    /// "The upload is incomplete. Try again." / "De upload is onvolledig. Probeer het opnieuw."
    pub(crate) const SIZE_MISMATCH: &str = "asset.upload.sizeMismatch";
    /// "The file's content doesn't match its type." / "De inhoud van het bestand past niet bij het
    /// type."
    pub(crate) const CONTENT_MISMATCH: &str = "asset.upload.contentMismatch";
    /// "This SVG contains scripts or external content, which isn't allowed." / "Deze SVG bevat
    /// scripts of externe inhoud. Dat is niet toegestaan."
    pub(crate) const UNSAFE_SVG: &str = "asset.upload.unsafeSvg";
    /// "This image can't be read." / "Deze afbeelding kan niet worden gelezen."
    pub(crate) const UNREADABLE_IMAGE: &str = "asset.upload.unreadableImage";
    /// "This image is too large: at most {max} megapixels." / "Deze afbeelding is te groot: maximaal
    /// {max} megapixel."
    pub(crate) const TOO_MANY_PIXELS: &str = "asset.upload.tooManyPixels";
    /// "Enter a file name." / "Voer een bestandsnaam in."
    pub(crate) const FILENAME_INVALID: &str = "asset.filename.invalid";
    /// "The file extension can't be changed." / "De bestandsextensie kan niet worden gewijzigd."
    pub(crate) const FILENAME_EXTENSION: &str = "asset.filename.extension";
    /// "A file with this name already exists in this folder." / "Er bestaat al een bestand met deze
    /// naam in deze map."
    pub(crate) const FILENAME_EXISTS: &str = "asset.filename.exists";
    /// "Only images have a focal point." / "Alleen afbeeldingen hebben een focuspunt."
    pub(crate) const FOCAL_POINT_NOT_IMAGE: &str = "asset.focalPoint.notImage";
    /// "Remove line breaks and control characters." / "Verwijder regeleinden en stuurtekens."
    pub(crate) const CONTROL_CHARACTER: &str = "asset.meta.controlCharacter";
    /// "Use letters, digits, hyphens and underscores only." / "Gebruik alleen letters, cijfers,
    /// koppeltekens en underscores."
    pub(crate) const FOLDER_INVALID_NAME: &str = "asset.folder.invalidName";
    /// "A folder with this name already exists." / "Er bestaat al een map met deze naam."
    pub(crate) const FOLDER_EXISTS: &str = "asset.folder.exists";
    /// "Folders can be nested {max} levels deep at most." / "Mappen kunnen maximaal {max} niveaus
    /// diep zijn."; argument `max`.
    pub(crate) const FOLDER_TOO_DEEP: &str = "asset.folder.tooDeep";
    /// "This folder doesn't exist." / "Deze map bestaat niet."
    pub(crate) const FOLDER_NOT_FOUND: &str = "asset.folder.notFound";
}

/// The key of an asset's original on the disk: `assets/{asset id}/{storage name}`.
#[must_use]
pub(crate) fn original_key(asset: AssetId, storage_name: &str) -> String {
    format!("assets/{asset}/{storage_name}")
}

/// Lowercase hex, two characters per byte.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}
