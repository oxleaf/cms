//! The asset as the reads and the asset actions return it.

use std::collections::{BTreeMap, HashMap};

use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::{Map, Value};

use super::config::{FileClass, FileType};
use super::rows::{self, AssetRow, MetaRow};
use super::{AssetKind, AssetMeta, AssetStore, AssetTransform, FocalPoint, original_key};
use crate::action::{Error, Principal};
use crate::audit::ActorRef;
use crate::auth::{Access, ViewFilter};
use crate::id::AssetId;
use crate::site::SiteRegistry;
use crate::storage::{Exec, Version};

/// An asset as `asset_list` lists it and every asset action returns it.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AssetView {
    /// The identifier of the asset.
    pub id: AssetId,
    /// The version of the asset: 1 when created, one more with every committed write to it.
    pub version: Version,
    /// The normalized filename, with its extension.
    pub filename: String,
    /// The folder path; `""` for the root.
    pub folder: String,
    /// The asset kind.
    pub kind: AssetKind,
    /// The handle of its file type: `jpeg`, `pdf`, a custom type's handle.
    pub file_type: String,
    /// The media type of the file, from its file type.
    pub media_type: String,
    /// The size of the original, in bytes.
    pub size: u64,
    /// Display pixels, after the EXIF orientation; `null` when unknown.
    pub width: Option<u32>,
    /// Display pixels, after the EXIF orientation; `null` when unknown.
    pub height: Option<u32>,
    /// Whether Oxleaf generates derivatives of the asset: a JPEG, PNG or still WebP image.
    pub transformable: bool,
    /// The point a crop keeps in view; set for an image, `null` otherwise.
    pub focal_point: Option<FocalPoint>,
    /// The credit line of the asset; `""` for none.
    pub credit: String,
    /// The public URL of the original.
    pub url: String,
    /// The URL of the asset's thumbnail: the built-in thumbnail of a transformable image, the
    /// original's for a GIF, SVG or AVIF, `null` for a file that is no image.
    pub thumbnail_url: Option<String>,
    /// One member per site the principal may view, in registration order, with empty strings where
    /// nothing is stored.
    #[schemars(with = "BTreeMap<String, AssetMeta>")]
    pub meta: Map<String, Value>,
    /// The sites of `meta` whose alt text and title the principal may change, in registration
    /// order.
    pub editable_meta_sites: Vec<String>,
    /// Who uploaded the asset.
    pub uploaded_by: ActorRef,
    /// When the asset was created.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub created_at: Timestamp,
    /// Who last changed the asset.
    pub updated_by: ActorRef,
    /// When the asset was last changed.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub updated_at: Timestamp,
}

/// An asset as `asset_get` returns it: [`AssetView`] and its transforms.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AssetDetail {
    /// The asset; its members are flattened into this object.
    #[serde(flatten)]
    pub asset: AssetView,
    /// One entry per registered transform for a transformable asset, in registration order; empty
    /// for every other asset.
    pub transforms: Vec<AssetTransform>,
}

/// What a principal may see and change of every asset: computed once per read.
pub(crate) struct Viewer {
    /// The sites where the principal holds the leaf action `view`, in registration order.
    viewable: Vec<String>,
    /// The viewable sites whose alt text and title it may change.
    editable: Vec<String>,
}

impl Viewer {
    /// The viewer that `principal` is.
    ///
    /// # Errors
    ///
    /// `Internal` or `Unavailable` when the database fails.
    pub(crate) async fn of(
        access: &Access,
        principal: &Principal,
        sites: &SiteRegistry,
    ) -> Result<Viewer, Error> {
        let mut viewable = Vec::new();
        let mut editable = Vec::new();
        for group in sites.groups() {
            for site in group.sites() {
                let handle = site.handle();
                if access.view_filter(principal, handle).await == ViewFilter::Nothing {
                    continue;
                }
                viewable.push(handle.to_owned());
                if access.alt_text(principal, handle).await.is_ok() {
                    editable.push(handle.to_owned());
                }
            }
        }
        Ok(Viewer { viewable, editable })
    }

    /// Whether the principal may view a site.
    pub(crate) fn may_view(&self, site: &str) -> bool {
        self.viewable.iter().any(|viewable| viewable == site)
    }
}

/// The views of the given rows, in their order.
///
/// # Errors
///
/// `Unavailable` when the disk gives no URL; the storage errors of the reads.
pub(crate) async fn views(
    exec: &mut Exec<'_>,
    viewer: &Viewer,
    rows: Vec<AssetRow>,
) -> Result<Vec<AssetView>, Error> {
    let ids: Vec<AssetId> = rows.iter().map(|row| row.id).collect();
    let mut meta: HashMap<AssetId, Vec<MetaRow>> = HashMap::new();
    for row in rows::meta_of(exec, &ids).await? {
        meta.entry(row.asset_id).or_default().push(row);
    }
    let store = AssetStore::current().await;
    let thumbnails = super::derivatives::thumbnail_keys(exec, &rows).await?;
    let mut actors = HashMap::new();
    let mut views = Vec::with_capacity(rows.len());
    for row in rows {
        let url = store.url(&original_key(row.id, &row.storage_name)).await?;
        let plain_image = FileType::REGISTRY.iter().any(|file_type| {
            file_type.handle == row.file_type && file_type.class == FileClass::PlainImage
        });
        let thumbnail_url = if plain_image {
            Some(url.clone())
        } else {
            match thumbnails.get(&row.id) {
                Some(key) => Some(store.url(key).await?),
                None => on_demand_thumbnail(&row)?,
            }
        };
        let stored = meta.remove(&row.id).unwrap_or_default();
        let mut by_site = Map::new();
        for site in &viewer.viewable {
            let found = stored.iter().find(|meta| &meta.site == site);
            let value = AssetMeta {
                alt: found.map(|meta| meta.alt.clone()).unwrap_or_default(),
                title: found.map(|meta| meta.title.clone()).unwrap_or_default(),
            };
            by_site.insert(
                site.clone(),
                serde_json::to_value(value).unwrap_or(Value::Null),
            );
        }
        let uploaded_by =
            rows::actor_ref(exec, &row.uploaded_by_kind, row.uploaded_by_id, &mut actors).await?;
        let updated_by =
            rows::actor_ref(exec, &row.updated_by_kind, row.updated_by_id, &mut actors).await?;
        let kind = row.kind();
        views.push(AssetView {
            id: row.id,
            version: version(row.version),
            filename: row.filename,
            folder: row.folder,
            kind,
            file_type: row.file_type,
            media_type: row.media_type,
            size: u64::try_from(row.size).unwrap_or(0),
            width: row.width.and_then(|width| u32::try_from(width).ok()),
            height: row.height.and_then(|height| u32::try_from(height).ok()),
            transformable: row.transformable,
            focal_point: match (row.focal_x, row.focal_y) {
                (Some(x), Some(y)) => Some(FocalPoint {
                    x: u8::try_from(x).unwrap_or(50),
                    y: u8::try_from(y).unwrap_or(50),
                }),
                _ => None,
            },
            credit: row.credit,
            url,
            thumbnail_url,
            meta: by_site,
            editable_meta_sites: viewer.editable.clone(),
            uploaded_by,
            created_at: row.created_at,
            updated_by,
            updated_at: row.updated_at,
        });
    }
    Ok(views)
}

/// The on-demand URL of the built-in thumbnail of a transformable image whose thumbnail is not
/// `ready`; `None` for any other asset.
fn on_demand_thumbnail(row: &AssetRow) -> Result<Option<String>, Error> {
    let Some(thumbnail) =
        super::derivatives::image_facts(row).and_then(|facts| super::plan::thumbnail(&facts))
    else {
        return Ok(None);
    };
    super::adhoc::transform_url(
        row.id,
        &format!("t-{}-{}", thumbnail.transform, thumbnail.width),
        thumbnail.encoding.extension(),
    )
    .map(Some)
}

/// The version of a stored number; 1 for a number the module never writes.
fn version(stored: i64) -> Version {
    u64::try_from(stored)
        .ok()
        .and_then(Version::new)
        .unwrap_or(Version::FIRST)
}
