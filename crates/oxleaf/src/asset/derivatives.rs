//! The derivatives of an image: their rows in `oxleaf_asset_derivatives`, writing them to the
//! asset disk, and the `transforms` of `asset_get`.
//!
//! A row is `pending` (planned, no object yet), `ready` (the object exists at its key; `size` holds
//! its length) or `failed` (the encoder returned an error; `error` holds its text, cut to 500
//! characters). A disk error never makes a row `failed`: it stays `pending`. The same asset and
//! spec always give the same key, so writing a derivative twice is harmless.

use std::collections::HashMap;

use laravel::db::{FromRow, col, values};
use laravel::time::Timestamp;
use serde::Serialize;

use super::engine::Rendered;
use super::plan::{self, ImageFacts, Planned};
use super::rows::{ASSETS, AssetRow, query_error};
use super::sweep::GARBAGE;
use super::transform::{Fit, OutputFormat, THUMBNAIL, Transform};
use super::trash::{TrashState, trash_state_for_update};
use super::{AssetStore, FocalPoint};
use crate::action::Error;
use crate::id::AssetId;
use crate::storage::Exec;

pub(crate) const DERIVATIVES: &str = "oxleaf_asset_derivatives";

/// The most characters of an encoder's error that a `failed` row keeps.
const ERROR_MAX: usize = 500;

/// A row of `oxleaf_asset_derivatives`.
#[allow(
    dead_code,
    reason = "re-planning and the on-demand endpoint read every column"
)]
#[derive(Clone, Debug, FromRow)]
pub(crate) struct DerivativeRow {
    pub(crate) asset_id: AssetId,
    pub(crate) spec_hash: String,
    pub(crate) transform: Option<String>,
    pub(crate) width: i64,
    pub(crate) height: i64,
    pub(crate) format: String,
    pub(crate) lossless: bool,
    pub(crate) storage_key: String,
    pub(crate) size: Option<i64>,
    pub(crate) state: String,
    pub(crate) error: Option<String>,
}

/// The state a planned derivative is written with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowState {
    Pending,
    /// With the object's length in bytes.
    Ready(u64),
    /// With the encoder's error.
    Failed(String),
}

impl RowState {
    fn wire(&self) -> &'static str {
        match self {
            RowState::Pending => "pending",
            RowState::Ready(_) => "ready",
            RowState::Failed(_) => "failed",
        }
    }
}

/// The full key of a derivative on the disk: `assets/{asset id}/{storage key}`.
pub(crate) fn derivative_key(asset: AssetId, storage_key: &str) -> String {
    format!("assets/{asset}/{storage_key}")
}

/// What the plan needs from a stored asset row; `None` for an asset that is not transformable.
pub(crate) fn image_facts(row: &AssetRow) -> Option<ImageFacts> {
    if !row.transformable {
        return None;
    }
    Some(ImageFacts {
        width: u32::try_from(row.width?).ok()?,
        height: u32::try_from(row.height?).ok()?,
        focal_point: FocalPoint {
            x: u8::try_from(row.focal_x.unwrap_or(50)).unwrap_or(50),
            y: u8::try_from(row.focal_y.unwrap_or(50)).unwrap_or(50),
        },
        lossless: row.source_class.as_deref() == Some("lossless"),
        has_alpha: row.has_alpha.unwrap_or(false),
    })
}

/// Writes rendered derivatives of `asset` to the disk, in their order, and says the state of each:
/// `ready` with its size, `failed` with the encoder's error, or `pending` from the first disk
/// error on (the error is returned too; nothing after it is written).
pub(crate) async fn store_rendered(
    store: &AssetStore,
    asset: AssetId,
    rendered: Vec<Rendered>,
) -> (Vec<(Planned, RowState)>, Option<Error>) {
    let mut states = Vec::with_capacity(rendered.len());
    let mut disk_error = None;
    for (planned, bytes) in rendered {
        let state = match bytes {
            Err(error) => RowState::Failed(error),
            Ok(_) if disk_error.is_some() => RowState::Pending,
            Ok(bytes) => {
                let size = bytes.len() as u64;
                match store
                    .put(&derivative_key(asset, &planned.storage_key), bytes)
                    .await
                {
                    Ok(()) => RowState::Ready(size),
                    Err(error) => {
                        disk_error = Some(error);
                        RowState::Pending
                    }
                }
            }
        };
        states.push((planned, state));
    }
    (states, disk_error)
}

/// Where an asset was when the rows of its new derivatives were written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placed {
    /// In the library: the objects stay at their live keys.
    Library,
    /// In the trash: the `ready` rows were written with `objects_in_trash` false, so the objects
    /// still have to move under its trash prefix ([`super::trash::settle_on`]).
    Trash,
    /// Purged: no row was written.
    Gone,
}

/// How [`write_stored`] writes the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowWrite {
    /// Only rows that exist are written: a row that a re-planning removed meanwhile stays removed.
    Update,
    /// A row that does not exist is inserted, else updated.
    Upsert,
}

/// Writes the rows of derivatives of an existing asset that [`store_rendered`] just stored at their
/// live keys, inside the scope of `exec`'s transaction; every writer of a `ready` row outside the
/// transaction that creates the asset goes through it. It does no disk work.
///
/// The asset row is locked first and stays locked until the transaction ends (on SQLite the
/// transaction holds the database's write lock), so no delete commits between this look at the
/// trash and the rows: a delete that committed first is seen here, and one that comes later finds
/// the rows `ready` and moves their objects itself. Each key that a row holds as `ready` after the
/// write leaves the garbage table, so the sweep never deletes an object a row needs: a new focal
/// point hands every ad-hoc key to the sweep, and an ad-hoc size whose crop does not follow the
/// focal point is generated again at the same key. A key whose row a re-planning removed meanwhile
/// stays in the garbage table, and the sweep deletes the object just stored there. When the asset
/// is in the trash and a row became `ready`, `objects_in_trash` becomes false in the same write:
/// the caller then moves the objects under the trash prefix with [`super::trash::settle_on`] once
/// this transaction has committed, and the sweep finishes a move that did not.
///
/// # Errors
///
/// The storage errors of the writes.
pub(crate) async fn write_stored(
    exec: &Exec<'_>,
    asset: AssetId,
    stored: &[(Planned, RowState)],
    write: RowWrite,
    at: Timestamp,
) -> Result<Placed, Error> {
    let placed = match trash_state_for_update(exec, asset).await? {
        None => return Ok(Placed::Gone),
        Some(TrashState {
            trashed_at: None, ..
        }) => Placed::Library,
        Some(_) => Placed::Trash,
    };
    let mut held = Vec::new();
    for (planned, state) in stored {
        let written = match write {
            RowWrite::Update => set_state(exec, asset, &planned.spec_hash, state, at).await?,
            RowWrite::Upsert => {
                upsert_row(exec, asset, planned, state, at).await?;
                true
            }
        };
        if written && matches!(state, RowState::Ready(_)) {
            held.push(derivative_key(asset, &planned.storage_key));
        }
    }
    if held.is_empty() {
        return Ok(placed);
    }
    exec.table(GARBAGE)
        .map_err(Error::from)?
        .filter(col("storage_key").is_in(held))
        .delete()
        .await
        .map_err(query_error)?;
    if placed == Placed::Trash {
        exec.table(ASSETS)
            .map_err(Error::from)?
            .filter(col("id").eq(asset))
            .update(values! { objects_in_trash: false })
            .await
            .map_err(query_error)?;
    }
    Ok(placed)
}

/// Inserts a row per planned derivative of a new asset, with its state, inside the scope of
/// `exec`'s transaction.
pub(crate) async fn insert_rows(
    exec: &Exec<'_>,
    asset: AssetId,
    rows: &[(Planned, RowState)],
    at: Timestamp,
) -> Result<(), Error> {
    for (planned, state) in rows {
        insert_row(exec, asset, planned, state, at, false).await?;
    }
    Ok(())
}

/// Writes the row of a planned derivative with its state, inside the scope of `exec`'s
/// transaction: inserted when it does not exist, else updated.
pub(crate) async fn upsert_row(
    exec: &Exec<'_>,
    asset: AssetId,
    planned: &Planned,
    state: &RowState,
    at: Timestamp,
) -> Result<(), Error> {
    insert_row(exec, asset, planned, state, at, true).await?;
    set_state(exec, asset, &planned.spec_hash, state, at)
        .await
        .map(drop)
}

/// Inserts the row of a planned derivative; with `or_ignore`, an existing row stays as it is.
async fn insert_row(
    exec: &Exec<'_>,
    asset: AssetId,
    planned: &Planned,
    state: &RowState,
    at: Timestamp,
    or_ignore: bool,
) -> Result<(), Error> {
    let at = crate::clock::truncate_to_millis(at);
    let (size, error) = match state {
        RowState::Pending => (None, None),
        RowState::Ready(size) => (Some(i64::try_from(*size).unwrap_or(i64::MAX)), None),
        RowState::Failed(error) => (None, Some(cut(error))),
    };
    let row = values! {
        asset_id: asset,
        spec_hash: planned.spec_hash.as_str(),
        transform: (!planned.adhoc).then_some(planned.transform.as_str()),
        width: i64::from(planned.width),
        height: i64::from(planned.height),
        format: planned.encoding.format(),
        lossless: planned.encoding.lossless(),
        storage_key: planned.storage_key.as_str(),
        size: size,
        state: state.wire(),
        error: error,
        created_at: at,
        updated_at: at,
    };
    let table = exec.table(DERIVATIVES).map_err(Error::from)?;
    if or_ignore {
        table.insert_or_ignore(row).await.map_err(query_error)?;
    } else {
        table.insert(row).await.map_err(query_error)?;
    }
    Ok(())
}

/// Writes the state of an existing row of `asset`: `ready` with its size, `failed` with its error,
/// or back to `pending`. `false` when no such row exists.
pub(crate) async fn set_state(
    exec: &Exec<'_>,
    asset: AssetId,
    spec_hash: &str,
    state: &RowState,
    at: Timestamp,
) -> Result<bool, Error> {
    let (size, error) = match state {
        RowState::Pending => (None, None),
        RowState::Ready(size) => (Some(i64::try_from(*size).unwrap_or(i64::MAX)), None),
        RowState::Failed(error) => (None, Some(cut(error))),
    };
    let updated = exec
        .table(DERIVATIVES)
        .map_err(Error::from)?
        .filter(col("asset_id").eq(asset) & col("spec_hash").eq(spec_hash))
        .update(values! {
            size: size,
            state: state.wire(),
            error: error,
            updated_at: crate::clock::truncate_to_millis(at),
        })
        .await
        .map_err(query_error)?;
    Ok(updated > 0)
}

/// The derivative rows of the given assets.
pub(crate) async fn rows_of(
    exec: &Exec<'_>,
    assets: &[AssetId],
) -> Result<Vec<DerivativeRow>, Error> {
    if assets.is_empty() {
        return Ok(Vec::new());
    }
    exec.table(DERIVATIVES)
        .map_err(Error::from)?
        .filter(col("asset_id").is_in(assets.to_vec()))
        .get()
        .await
        .map_err(query_error)
}

/// The thumbnail rows of the given assets.
async fn thumbnail_rows(exec: &Exec<'_>, assets: &[AssetId]) -> Result<Vec<DerivativeRow>, Error> {
    if assets.is_empty() {
        return Ok(Vec::new());
    }
    exec.table(DERIVATIVES)
        .map_err(Error::from)?
        .filter(col("asset_id").is_in(assets.to_vec()) & col("transform").eq(THUMBNAIL))
        .get()
        .await
        .map_err(query_error)
}

fn cut(error: &str) -> String {
    error.chars().take(ERROR_MAX).collect()
}

/// The full key of each transformable asset's built-in thumbnail whose planned row is `ready`.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn thumbnail_keys(
    exec: &Exec<'_>,
    assets: &[AssetRow],
) -> Result<HashMap<AssetId, String>, Error> {
    let planned: HashMap<AssetId, Planned> = assets
        .iter()
        .filter_map(|row| Some((row.id, plan::thumbnail(&image_facts(row)?)?)))
        .collect();
    let ids: Vec<AssetId> = planned.keys().copied().collect();
    let mut keys = HashMap::new();
    for row in thumbnail_rows(exec, &ids).await? {
        let current = planned
            .get(&row.asset_id)
            .is_some_and(|thumbnail| thumbnail.spec_hash == row.spec_hash);
        if current && row.state == "ready" {
            keys.insert(row.asset_id, derivative_key(row.asset_id, &row.storage_key));
        }
    }
    Ok(keys)
}

/// A registered transform of an asset as `asset_get` lists it.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AssetTransform {
    /// The transform's handle.
    pub transform: String,
    /// What the transform declares: its sizes, fit, densities and format.
    pub declared: DeclaredTransform,
    /// The rectangle of the image the derivatives show.
    pub crop: TransformCrop,
    /// The planned derivatives, in plan order: each size ascending, in each format of the
    /// transform's list.
    pub derivatives: Vec<DerivativeView>,
}

/// What a transform declares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DeclaredTransform {
    /// The width in pixels at density 1; `null` when the transform declares no width.
    pub width: Option<u32>,
    /// The height in pixels at density 1; `null` when the transform declares no height.
    pub height: Option<u32>,
    /// `null` unless both a width and a height are declared.
    pub fit: Option<Fit>,
    /// The pixel densities the transform generates, each from 1 to 3.
    pub densities: Vec<u8>,
    /// The output format the transform asks for.
    pub format: OutputFormat,
}

/// A rectangle of the image, in display pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TransformCrop {
    /// The left edge of the rectangle, from the left of the image.
    pub x: u32,
    /// The top edge of the rectangle, from the top of the image.
    pub y: u32,
    /// The width of the rectangle.
    pub width: u32,
    /// The height of the rectangle.
    pub height: u32,
}

/// One planned derivative of a transform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DerivativeView {
    /// The width of the derivative, in pixels.
    pub width: u32,
    /// The height of the derivative, in pixels.
    pub height: u32,
    /// `jpeg`, `png` or `webp`.
    pub format: String,
    /// Whether the encoding is lossless: PNG and lossless WebP; JPEG and lossy WebP are not.
    pub lossless: bool,
    /// `pending`, `ready` or `failed`; `pending` when no row exists.
    pub state: String,
    /// Bytes; `null` unless `ready`.
    pub size: Option<u64>,
    /// The derivative's public URL; `null` unless `ready`.
    pub url: Option<String>,
}

/// The `transforms` of `asset_get` for an asset: one entry per registered transform for a
/// transformable image, in registration order; empty for every other asset.
///
/// # Errors
///
/// `Unavailable` when the disk gives no URL.
pub(crate) async fn transform_entries(
    store: &AssetStore,
    asset: &AssetRow,
    transforms: &[Transform],
    rows: &[DerivativeRow],
) -> Result<Vec<AssetTransform>, Error> {
    let Some(facts) = image_facts(asset) else {
        return Ok(Vec::new());
    };
    let by_hash: HashMap<&str, &DerivativeRow> = rows
        .iter()
        .filter(|row| row.asset_id == asset.id)
        .map(|row| (row.spec_hash.as_str(), row))
        .collect();
    let mut entries = Vec::with_capacity(transforms.len());
    for transform in transforms {
        let (geometry, planned) = plan::plan_transform(transform, &facts);
        let mut derivatives = Vec::with_capacity(planned.len());
        for planned in planned {
            let row = by_hash.get(planned.spec_hash.as_str());
            let state = row.map_or("pending", |row| row.state.as_str()).to_owned();
            let (size, url) = match row {
                Some(row) if row.state == "ready" => (
                    row.size.and_then(|size| u64::try_from(size).ok()),
                    Some(
                        store
                            .url(&derivative_key(asset.id, &row.storage_key))
                            .await?,
                    ),
                ),
                _ => (None, None),
            };
            derivatives.push(DerivativeView {
                width: planned.width,
                height: planned.height,
                format: planned.encoding.format().to_owned(),
                lossless: planned.encoding.lossless(),
                state,
                size,
                url,
            });
        }
        entries.push(AssetTransform {
            transform: transform.handle.to_owned(),
            declared: DeclaredTransform {
                width: transform.width,
                height: transform.height,
                fit: transform.effective_fit(),
                densities: transform.densities.clone(),
                format: transform.format,
            },
            crop: TransformCrop {
                x: geometry.crop.x,
                y: geometry.crop.y,
                width: geometry.crop.width,
                height: geometry.crop.height,
            },
            derivatives,
        });
    }
    Ok(entries)
}
