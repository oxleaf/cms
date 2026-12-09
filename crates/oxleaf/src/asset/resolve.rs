//! The data of an asset as leaf props carry it: [`ResolvedAsset`], for one site.
//!
//! A transformable image gets one entry per registered transform: its planned derivatives grouped
//! by format, best format first and the fallback format last. A derivative that is `ready` gives its
//! disk URL; one that is not gives the on-demand URL of the transform endpoint when its format is
//! the fallback, and is left out otherwise, so `src` and the fallback source always exist. Resolving
//! reads the database with a fixed number of queries, never touches the asset disk (URLs come from
//! the disk's configuration) and writes nothing.

use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::db::col;
use serde::{Deserialize, Serialize};

use super::adhoc::transform_url;
use super::config::AssetSettings;
use super::derivatives::{self, DerivativeRow, derivative_key};
use super::plan::{self, ImageFacts};
use super::rows::{ASSETS, AssetRow, META, MetaRow, query_error};
use super::transform::Transform;
use super::{AssetKind, AssetStore, FocalPoint, original_key};
use crate::action::{Error, Runtime};
use crate::id::AssetId;
use crate::site::Site;
use crate::storage::Exec;

/// An asset as leaf props carry it, for one site. Its JSON form is `AssetRef`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedAsset {
    /// The identifier of the asset.
    pub id: AssetId,
    /// The asset kind.
    pub kind: AssetKind,
    /// The normalized filename, with its extension.
    pub filename: String,
    /// The media type of the file, from its file type.
    pub media_type: String,
    /// Bytes.
    pub size: u64,
    /// The public URL of the original.
    pub url: String,
    /// Display pixels; `None` when the asset is no image.
    pub width: Option<u32>,
    /// Display pixels; `None` when the asset is no image.
    pub height: Option<u32>,
    /// For the site asked for; `""` when empty.
    pub alt: String,
    /// For the site asked for; `""` when empty.
    pub title: String,
    /// The same on every site; `""` when empty.
    pub credit: String,
    /// The point a crop keeps in view; `Some` for an image, `None` otherwise.
    pub focal_point: Option<FocalPoint>,
    /// One entry per registered transform of a transformable image, by handle; empty otherwise.
    pub transforms: BTreeMap<String, ResolvedTransform>,
    /// What the derivative plan needs, for a transformable image.
    #[serde(skip)]
    pub(crate) image: Option<ImageFacts>,
}

/// One transform of a resolved image.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedTransform {
    /// The fallback: the smallest size in the last format of the list.
    pub src: String,
    /// The intrinsic size of `src`.
    pub width: u32,
    /// The intrinsic height of `src`, in pixels.
    pub height: u32,
    /// One entry per format, best first; the last entry is the fallback format.
    pub sources: Vec<ImageSource>,
}

/// The sizes of a transform in one format.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageSource {
    /// The media type of the format.
    #[serde(rename = "type")]
    pub media_type: String,
    /// `{url} {width}w` per size, ascending by width, joined by `, `.
    pub srcset: String,
}

/// Resolves assets for one site. Assets that do not exist or are in the trash are absent from the
/// result.
///
/// # Errors
///
/// `Internal` or `Unavailable` when the database fails; `Unavailable` when the asset disk gives no
/// URL; `Internal` when the app has no `APP_KEY` and an on-demand URL is needed.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub async fn resolve(
    ids: &[AssetId],
    site: &Site,
) -> Result<HashMap<AssetId, ResolvedAsset>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let runtime = laravel::resolve::<Runtime>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let settings = laravel::resolve::<AssetSettings>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let exec = runtime.reader.exec();
    let unique: Vec<AssetId> = ids
        .iter()
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let assets = library_rows(&exec, &unique).await?;
    let found: Vec<AssetId> = assets.iter().map(|row| row.id).collect();
    let meta = meta_on(&exec, &found, site.handle()).await?;
    let images: Vec<AssetId> = assets
        .iter()
        .filter(|row| derivatives::image_facts(row).is_some())
        .map(|row| row.id)
        .collect();
    let mut stored: HashMap<AssetId, HashMap<String, DerivativeRow>> = HashMap::new();
    for row in derivatives::rows_of(&exec, &images).await? {
        stored
            .entry(row.asset_id)
            .or_default()
            .insert(row.spec_hash.clone(), row);
    }

    let store = AssetStore::current().await;
    let mut resolved = HashMap::with_capacity(assets.len());
    for row in assets {
        let meta = meta.iter().find(|meta| meta.asset_id == row.id);
        let image = derivatives::image_facts(&row);
        let mut transforms = BTreeMap::new();
        if let Some(facts) = &image {
            let rows = stored.remove(&row.id).unwrap_or_default();
            for transform in &settings.transforms {
                if let Some(entry) =
                    resolved_transform(&store, row.id, transform, facts, &rows).await?
                {
                    transforms.insert(transform.handle().to_owned(), entry);
                }
            }
        }
        let asset = ResolvedAsset {
            id: row.id,
            kind: row.kind(),
            url: store.url(&original_key(row.id, &row.storage_name)).await?,
            filename: row.filename,
            media_type: row.media_type,
            size: u64::try_from(row.size).unwrap_or(0),
            width: row.width.and_then(|width| u32::try_from(width).ok()),
            height: row.height.and_then(|height| u32::try_from(height).ok()),
            alt: meta.map(|meta| meta.alt.clone()).unwrap_or_default(),
            title: meta.map(|meta| meta.title.clone()).unwrap_or_default(),
            credit: row.credit,
            focal_point: match (row.focal_x, row.focal_y) {
                (Some(x), Some(y)) => Some(FocalPoint {
                    x: u8::try_from(x).unwrap_or(50),
                    y: u8::try_from(y).unwrap_or(50),
                }),
                _ => None,
            },
            transforms,
            image,
        };
        resolved.insert(asset.id, asset);
    }
    Ok(resolved)
}

/// One transform of an image: its planned derivatives grouped by format in list order. A `ready`
/// derivative gives its disk URL; one that is not gives its on-demand URL when its format is the
/// last of the list, and is left out otherwise. `None` when the plan has no size.
async fn resolved_transform(
    store: &AssetStore,
    asset: AssetId,
    transform: &Transform,
    facts: &ImageFacts,
    rows: &HashMap<String, DerivativeRow>,
) -> Result<Option<ResolvedTransform>, Error> {
    let formats = plan::format_list(transform.format, facts);
    let Some(&fallback) = formats.last() else {
        return Ok(None);
    };
    let (_, planned) = plan::plan_transform(transform, facts);
    let mut sources = Vec::with_capacity(formats.len());
    let mut src = None;
    for encoding in formats {
        let mut candidates: Vec<(String, u32, u32)> = Vec::new();
        for derivative in planned
            .iter()
            .filter(|planned| planned.encoding == encoding)
        {
            let url = match rows.get(&derivative.spec_hash) {
                Some(row) if row.state == "ready" => {
                    store.url(&derivative_key(asset, &row.storage_key)).await?
                }
                _ if encoding == fallback => transform_url(
                    asset,
                    &format!("t-{}-{}", derivative.transform, derivative.width),
                    encoding.extension(),
                )?,
                _ => continue,
            };
            candidates.push((url, derivative.width, derivative.height));
        }
        candidates.sort_by_key(|(_, width, height)| (*width, *height));
        if candidates.is_empty() {
            continue;
        }
        if encoding == fallback {
            src = candidates.first().cloned();
        }
        let srcset = candidates
            .iter()
            .map(|(url, width, _)| format!("{url} {width}w"))
            .collect::<Vec<_>>()
            .join(", ");
        sources.push(ImageSource {
            media_type: encoding.media_type().to_owned(),
            srcset,
        });
    }
    Ok(src.map(|(src, width, height)| ResolvedTransform {
        src,
        width,
        height,
        sources,
    }))
}

/// The library rows (not in the trash) among `ids`, in one query.
async fn library_rows(exec: &Exec<'_>, ids: &[AssetId]) -> Result<Vec<AssetRow>, Error> {
    exec.table(ASSETS)
        .map_err(Error::from)?
        .filter(col("id").is_in(ids.to_vec()) & col("trashed_at").is_null())
        .get()
        .await
        .map_err(query_error)
}

/// The meta rows of the given assets on one site, in one query.
async fn meta_on(exec: &Exec<'_>, assets: &[AssetId], site: &str) -> Result<Vec<MetaRow>, Error> {
    if assets.is_empty() {
        return Ok(Vec::new());
    }
    exec.table(META)
        .map_err(Error::from)?
        .filter(col("asset_id").is_in(assets.to_vec()) & col("site").eq(site))
        .get()
        .await
        .map_err(query_error)
}
