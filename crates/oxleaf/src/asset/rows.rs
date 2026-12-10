//! The rows of the asset tables: how the module reads and writes them with the framework's query
//! builder, inside an action's `Tx` scope or through the storage reader, and the search hand-off.
//!
//! The tables are ordinary tables of this module; no other module names them. Every read asks for
//! the write connection, as every builder read of the crate does.

use std::collections::HashMap;

use laravel::db::{FromRow, col, values};
use laravel::time::Timestamp;
use uuid::Uuid;

use super::AssetKind;
use crate::action::{Actor, Error};
use crate::audit::{ActorKind, ActorRef, TargetState};
use crate::id::{AssetId, TokenId, UserId};
use crate::search::AssetSearchDoc;
use crate::storage::{Exec, StorageError, Tx, database_error};

pub(crate) const ASSETS: &str = "oxleaf_assets";
pub(crate) const META: &str = "oxleaf_asset_meta";

/// A row of `oxleaf_assets`.
#[derive(Clone, Debug, FromRow)]
pub(crate) struct AssetRow {
    pub(crate) id: AssetId,
    pub(crate) filename: String,
    pub(crate) folder: String,
    pub(crate) file_type: String,
    pub(crate) media_type: String,
    pub(crate) kind: String,
    pub(crate) size: i64,
    pub(crate) width: Option<i64>,
    pub(crate) height: Option<i64>,
    pub(crate) transformable: bool,
    /// `lossy` or `lossless` for a transformable image.
    pub(crate) source_class: Option<String>,
    /// For a transformable image.
    pub(crate) has_alpha: Option<bool>,
    pub(crate) focal_x: Option<i64>,
    pub(crate) focal_y: Option<i64>,
    pub(crate) credit: String,
    pub(crate) storage_name: String,
    pub(crate) uploaded_by_kind: String,
    pub(crate) uploaded_by_id: Option<Uuid>,
    pub(crate) updated_by_kind: String,
    pub(crate) updated_by_id: Option<Uuid>,
    pub(crate) version: i64,
    pub(crate) created_at: Timestamp,
    pub(crate) updated_at: Timestamp,
    pub(crate) trashed_at: Option<Timestamp>,
}

impl AssetRow {
    /// The kind; `Other` for a text the module never writes.
    pub(crate) fn kind(&self) -> AssetKind {
        AssetKind::from_wire(&self.kind).unwrap_or(AssetKind::Other)
    }
}

/// A row of `oxleaf_asset_meta`.
#[derive(Clone, Debug, FromRow)]
pub(crate) struct MetaRow {
    pub(crate) asset_id: AssetId,
    pub(crate) site: String,
    pub(crate) alt: String,
    pub(crate) title: String,
}

/// A new row of `oxleaf_assets`, as `import` and the upload write it.
pub(crate) struct NewAsset<'a> {
    pub(crate) id: AssetId,
    pub(crate) filename: &'a str,
    pub(crate) folder: &'a str,
    pub(crate) file_type: &'a str,
    pub(crate) media_type: &'a str,
    pub(crate) kind: AssetKind,
    pub(crate) facts: &'a super::FileFacts,
    pub(crate) focal_point: Option<super::FocalPoint>,
    pub(crate) credit: &'a str,
    pub(crate) storage_name: &'a str,
    pub(crate) actor: Actor,
    pub(crate) at: Timestamp,
}

/// The error of a failed statement.
pub(crate) fn query_error(error: laravel::Error) -> Error {
    Error::from(database_error(error))
}

fn storage(error: StorageError) -> Error {
    Error::from(error)
}

/// The kind and the identifier columns of an actor.
pub(crate) fn actor_columns(actor: Actor) -> (&'static str, Option<Uuid>) {
    match actor {
        Actor::User { user } => ("user", Some(user.as_uuid())),
        Actor::Token { token, .. } => ("token", Some(token.as_uuid())),
        Actor::System => ("system", None),
        Actor::Extension { .. } => ("extension", None),
    }
}

/// Inserts an asset row, version 1, inside the scope of `exec`'s transaction.
pub(crate) async fn insert(exec: &Exec<'_>, asset: &NewAsset<'_>) -> Result<(), Error> {
    let (actor_kind, actor_id) = actor_columns(asset.actor);
    let at = crate::clock::truncate_to_millis(asset.at);
    let facts = asset.facts;
    exec.table(ASSETS)
        .map_err(storage)?
        .insert(values! {
            id: asset.id,
            filename: asset.filename,
            folder: asset.folder,
            folder_key: super::path_key(asset.folder),
            file_type: asset.file_type,
            media_type: asset.media_type,
            kind: asset.kind.wire(),
            size: i64::try_from(facts.size).unwrap_or(i64::MAX),
            width: facts.width.map(i64::from),
            height: facts.height.map(i64::from),
            transformable: facts.transformable,
            source_class: facts.source_class,
            has_alpha: facts.has_alpha,
            focal_x: asset.focal_point.map(|point| i64::from(point.x)),
            focal_y: asset.focal_point.map(|point| i64::from(point.y)),
            credit: asset.credit,
            storage_name: asset.storage_name,
            checksum: facts.checksum.as_str(),
            uploaded_by_kind: actor_kind,
            uploaded_by_id: actor_id,
            updated_by_kind: actor_kind,
            updated_by_id: actor_id,
            version: 1_i64,
            created_at: at,
            updated_at: at,
            trashed_at: Option::<Timestamp>::None,
            trash_token: Option::<String>::None,
            objects_in_trash: false,
        })
        .await
        .map_err(query_error)?;
    Ok(())
}

/// Inserts the meta row of an asset on a site; the caller writes only rows with a non-empty alt
/// text or title.
pub(crate) async fn insert_meta(
    exec: &Exec<'_>,
    asset: AssetId,
    site: &str,
    meta: &super::AssetMeta,
) -> Result<(), Error> {
    exec.table(META)
        .map_err(storage)?
        .insert(values! {
            asset_id: asset,
            site: site,
            alt: meta.alt.as_str(),
            title: meta.title.as_str(),
        })
        .await
        .map_err(query_error)?;
    Ok(())
}

/// What an action changes of an asset row: the shared metadata and the folder, written together
/// with the version bump and the stamp of the change.
pub(crate) struct RowChange<'a> {
    pub(crate) filename: &'a str,
    pub(crate) folder: &'a str,
    pub(crate) credit: &'a str,
    pub(crate) focal_point: Option<super::FocalPoint>,
    pub(crate) actor: Actor,
    pub(crate) at: Timestamp,
}

/// Writes a change of the asset `id`: its filename, folder, credit and focal point, `version + 1`,
/// `updated_by` and `updated_at`. With `expected`, only while the row is at that version; `false`
/// when no row was changed.
pub(crate) async fn update(
    exec: &Exec<'_>,
    id: AssetId,
    expected: Option<i64>,
    change: &RowChange<'_>,
) -> Result<bool, Error> {
    let (actor_kind, actor_id) = actor_columns(change.actor);
    let mut target = col("id").eq(id);
    if let Some(version) = expected {
        target &= col("version").eq(version);
    }
    let changes = values! {
        filename: change.filename,
        folder: change.folder,
        folder_key: super::path_key(change.folder),
        credit: change.credit,
        focal_x: change.focal_point.map(|point| i64::from(point.x)),
        focal_y: change.focal_point.map(|point| i64::from(point.y)),
        updated_by_kind: actor_kind,
        updated_by_id: actor_id,
        updated_at: crate::clock::truncate_to_millis(change.at),
    }
    .set("version", col("version") + 1);
    let changed = exec
        .table(ASSETS)
        .map_err(storage)?
        .filter(target)
        .update(changes)
        .await
        .map_err(query_error)?;
    Ok(changed == 1)
}

/// Replaces the alt text and the title of an asset on a site: the row is inserted, updated, or
/// deleted when both values are empty.
pub(crate) async fn write_meta(
    exec: &Exec<'_>,
    asset: AssetId,
    site: &str,
    meta: &super::AssetMeta,
) -> Result<(), Error> {
    let row = || {
        Ok::<_, Error>(
            exec.table(META)
                .map_err(storage)?
                .filter(col("asset_id").eq(asset) & col("site").eq(site)),
        )
    };
    if meta.alt.is_empty() && meta.title.is_empty() {
        row()?.delete().await.map_err(query_error)?;
        return Ok(());
    }
    let updated = row()?
        .update(values! {
            alt: meta.alt.as_str(),
            title: meta.title.as_str(),
        })
        .await
        .map_err(query_error)?;
    if updated == 0 {
        insert_meta(exec, asset, site, meta).await?;
    }
    Ok(())
}

/// The asset row with this identifier, in the library or in the trash.
pub(crate) async fn by_id(exec: &Exec<'_>, id: AssetId) -> Result<Option<AssetRow>, Error> {
    exec.table(ASSETS)
        .map_err(storage)?
        .filter(col("id").eq(id))
        .first()
        .await
        .map_err(query_error)
}

/// The most assets one statement of [`by_ids`] names.
pub(crate) const IDS_PER_STATEMENT: usize = 1_000;

/// The asset rows with these identifiers, in the library or in the trash, in no particular order;
/// one statement for at most [`IDS_PER_STATEMENT`] identifiers.
pub(crate) async fn by_ids(exec: &Exec<'_>, ids: &[AssetId]) -> Result<Vec<AssetRow>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    exec.table(ASSETS)
        .map_err(storage)?
        .filter(col("id").is_in(ids.to_vec()))
        .get()
        .await
        .map_err(query_error)
}

/// [`by_id`], with the row locked until the transaction ends on Postgres, so no other transaction
/// changes or deletes it between this read and the caller's writes (on SQLite the transaction holds
/// the write lock already, and the builder leaves the lock out).
pub(crate) async fn by_id_for_update(
    exec: &Exec<'_>,
    id: AssetId,
) -> Result<Option<AssetRow>, Error> {
    exec.table(ASSETS)
        .map_err(storage)?
        .filter(col("id").eq(id))
        .lock_for_update()
        .first()
        .await
        .map_err(query_error)
}

/// The library's assets (not in the trash), optionally only those directly in one folder (by its
/// key) and of one kind.
pub(crate) async fn library(
    exec: &Exec<'_>,
    folder_key: Option<&str>,
    kind: Option<AssetKind>,
) -> Result<Vec<AssetRow>, Error> {
    let mut query = exec
        .table(ASSETS)
        .map_err(storage)?
        .filter(col("trashed_at").is_null());
    if let Some(folder_key) = folder_key {
        query = query.filter(col("folder_key").eq(folder_key));
    }
    if let Some(kind) = kind {
        query = query.filter(col("kind").eq(kind.wire()));
    }
    query.get().await.map_err(query_error)
}

/// The meta rows of the given assets.
pub(crate) async fn meta_of(exec: &Exec<'_>, assets: &[AssetId]) -> Result<Vec<MetaRow>, Error> {
    if assets.is_empty() {
        return Ok(Vec::new());
    }
    exec.table(META)
        .map_err(storage)?
        .filter(col("asset_id").is_in(assets.to_vec()))
        .get()
        .await
        .map_err(query_error)
}

/// Whether an asset in the library already has this filename in the folder with this key.
pub(crate) async fn name_taken(
    exec: &Exec<'_>,
    folder_key: &str,
    filename: &str,
) -> Result<bool, Error> {
    exec.table(ASSETS)
        .map_err(storage)?
        .filter(
            col("folder_key").eq(folder_key)
                & col("filename").eq(filename)
                & col("trashed_at").is_null(),
        )
        .exists()
        .await
        .map_err(query_error)
}

/// The number of library assets directly in each folder, by folder key.
pub(crate) async fn counts_by_folder(exec: &Exec<'_>) -> Result<HashMap<String, u64>, Error> {
    let keys: Vec<String> = exec
        .table(ASSETS)
        .map_err(storage)?
        .filter(col("trashed_at").is_null())
        .pluck("folder_key")
        .await
        .map_err(query_error)?;
    let mut counts = HashMap::new();
    for key in keys {
        *counts.entry(key).or_insert(0) += 1;
    }
    Ok(counts)
}

/// Hands the search fields of an asset to the search index, in the same transaction as the write
/// that changed them: its filename, its folder, and every stored title and alt text. An asset in the
/// trash, or one that does not exist, has no entry.
///
/// # Errors
///
/// The storage errors of the reads and the write.
pub(crate) async fn hand_off_search(tx: &mut Tx, asset: AssetId) -> Result<(), Error> {
    let (row, meta) = tx
        .scope(
            async |tx| -> Result<(Option<AssetRow>, Vec<MetaRow>), Error> {
                let exec = tx.framework();
                let row = by_id(&exec, asset).await?;
                let meta = meta_of(&exec, &[asset]).await?;
                Ok((row, meta))
            },
        )
        .await?;
    let Some(row) = row.filter(|row| row.trashed_at.is_none()) else {
        return tx.remove_asset_doc(asset).await.map_err(Error::from);
    };
    let texts = meta
        .into_iter()
        .flat_map(|meta| [meta.title, meta.alt])
        .filter(|text| !text.is_empty())
        .collect();
    tx.put_asset_doc(AssetSearchDoc {
        asset,
        filename: row.filename,
        folder: row.folder,
        texts,
        updated_at: row.updated_at,
    })
    .await
    .map_err(Error::from)
}

/// The kind of an asset and whether it is in the trash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetState {
    /// The asset kind.
    pub kind: AssetKind,
    /// Whether the asset is in the trash.
    pub in_trash: bool,
}

/// The kind and trash state of the given assets. Identifiers that are unknown or purged are absent
/// from the result.
///
/// # Errors
///
/// `Internal` or `Unavailable` when the database fails.
///
/// # Panics
///
/// Panics outside an app.
pub async fn lookup(ids: &[AssetId]) -> Result<HashMap<AssetId, AssetState>, Error> {
    let runtime = laravel::resolve::<crate::action::Runtime>()
        .await
        .map_err(|error| Error::from(database_error(error)))?;
    states_in(&runtime.reader.exec(), ids).await
}

/// [`lookup`] on any `Exec`.
pub(crate) async fn states_in(
    exec: &Exec<'_>,
    ids: &[AssetId],
) -> Result<HashMap<AssetId, AssetState>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<AssetRow> = exec
        .table(ASSETS)
        .map_err(storage)?
        .filter(col("id").is_in(ids.to_vec()))
        .get()
        .await
        .map_err(query_error)?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.id,
                AssetState {
                    kind: row.kind(),
                    in_trash: row.trashed_at.is_some(),
                },
            )
        })
        .collect())
}

/// The audit state of asset targets: `trashed` in the trash, `gone` without a row, else `exists`.
pub(crate) async fn target_states(
    exec: &Exec<'_>,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, TargetState>, Error> {
    let assets: Vec<AssetId> = ids
        .iter()
        .filter_map(|id| AssetId::from_uuid(*id).ok())
        .collect();
    let states = states_in(exec, &assets).await?;
    Ok(ids
        .iter()
        .map(|id| {
            let state = match AssetId::from_uuid(*id)
                .ok()
                .and_then(|asset| states.get(&asset))
            {
                None => TargetState::Gone,
                Some(state) if state.in_trash => TargetState::Trashed,
                Some(_) => TargetState::Exists,
            };
            (*id, state)
        })
        .collect())
}

/// The actor reference of stored actor columns, with the names the users and tokens tables hold
/// now: a user's name; a token's name, owner and owner's name. A token that is gone keeps only its
/// identifier.
pub(crate) async fn actor_ref(
    exec: &mut Exec<'_>,
    kind: &str,
    id: Option<Uuid>,
    cache: &mut HashMap<(String, Option<Uuid>), ActorRef>,
) -> Result<ActorRef, Error> {
    let key = (kind.to_owned(), id);
    if let Some(known) = cache.get(&key) {
        return Ok(known.clone());
    }
    let reference = match (kind, id.map(UserId::from_uuid), id.map(TokenId::from_uuid)) {
        ("user", Some(Ok(user)), _) => ActorRef {
            namespace: None,
            kind: ActorKind::User,
            user: Some(user),
            name: crate::auth::store::find_user_in(exec, user)
                .await?
                .map(|record| record.name),
            token: None,
            token_name: None,
        },
        ("token", _, Some(Ok(token))) => match crate::auth::token::get_in(exec, token).await? {
            Some(record) => ActorRef {
                namespace: None,
                kind: ActorKind::Token,
                user: Some(record.owner),
                name: crate::auth::store::find_user_in(exec, record.owner)
                    .await?
                    .map(|owner| owner.name),
                token: Some(token),
                token_name: Some(record.name),
            },
            None => ActorRef {
                namespace: None,
                kind: ActorKind::Token,
                user: None,
                name: None,
                token: Some(token),
                token_name: None,
            },
        },
        _ => ActorRef {
            namespace: None,
            kind: ActorKind::System,
            user: None,
            name: None,
            token: None,
            token_name: None,
        },
    };
    cache.insert(key, reference.clone());
    Ok(reference)
}
