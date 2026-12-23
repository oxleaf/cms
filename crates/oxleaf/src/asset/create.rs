//! `CreateAsset`: finalizing an upload into an asset of the library.
//!
//! The steps that read the object and validate it run in `validate`, before anything is written;
//! a file that fails is deleted from the disk at once, which stays deleted when the dispatch rolls
//! back, and the upload row stays until the sweep removes it. A transformable image's derivatives
//! are generated there too, from the same decode, and written next to the original. The writes run
//! in `execute`: the
//! folder is recreated when it no longer exists, the filename gets a suffix when the name is taken
//! in the folder, the asset is inserted with the upload's identifier, the upload row goes, and the
//! asset's search fields go to the search index. A derivative that could not be written stays
//! `pending`, and one `GenerateTransforms` is dispatched for the asset after the commit.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::config::FileType;
use super::derivatives::{self, RowState};
use super::generate::dispatch_after_commit;
use super::plan::Planned;
use super::read::detail;
use super::rows::{self, NewAsset};
use super::store::Fetched;
use super::upload::{UploadRow, delete_upload_row, upload_row};
use super::validate::{RenderRequest, validate_and_render};
use super::view::Viewer;
use super::{
    AssetDetail, AssetKind, AssetStore, FileFacts, FocalPoint, hand_off_search, keys, path_key,
    recreate_path, with_suffix,
};
use crate::action::events::AssetCreated;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, Error, EventMeta, Outcome,
    Permission,
};
use crate::audit::TargetKind;
use crate::auth::Capability;
use crate::id::UploadId;
use crate::schema::{FieldPath, Problem, Tier};

/// The input of `CreateAsset`: the upload that `upload_url` reserved and whose bytes the upload
/// endpoint stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateAsset {
    /// The identifier of the upload to finalize, as `upload_url` answered it.
    pub upload: UploadId,
}

/// What `CreateAsset` returns.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct CreatedAsset {
    /// The new asset, as `asset_get` returns it.
    pub asset: AssetDetail,
    /// The filename that was asked for, when the asset got a suffix because the name was taken in
    /// the folder; else `null`.
    pub renamed_from: Option<String>,
}

/// What `validate` hands `execute`: the upload, what its validation took from the file, and the
/// planned derivatives with the state they were generated in.
struct Validated {
    row: UploadRow,
    file_type: FileType,
    facts: FileFacts,
    derivatives: Vec<(Planned, RowState)>,
}

impl Action for CreateAsset {
    type Output = CreatedAsset;
    const META: ActionMeta = ActionMeta {
        name: "CreateAsset",
        wire_name: "asset_create",
        audit_code: "asset_uploaded",
        event: "AssetCreated",
        title: "Create an asset",
        description: "The last of three steps to upload a file. Finalizes an upload into an asset \
                      of the library: the upload that upload_url answered, after the PUT of the \
                      file's bytes to its url. Needs the capability assets.upload.",
        needs: &[Permission::Capability(Capability::AssetsUpload)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsUpload, None)
            .await
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let upload = self.upload;
        let now = cx.now();
        let actor = *cx.principal().actor();
        let row = cx
            .tx()
            .scope(async |tx| upload_row(&tx.framework(), upload).await)
            .await?
            .filter(|row| row.expires_at > now && row.asked_by(actor))
            .ok_or_else(|| Error::not_found("upload", upload.to_string()))?;

        let settings = cx.asset_settings();
        let store = AssetStore::current().await;
        let key = row.key();
        let failed = |key_of_problem: &str| {
            Error::validation_failed(vec![Problem::new(
                FieldPath::root().child("upload"),
                key_of_problem,
                Tier::Save,
            )])
        };
        let Some(file_type) = settings.type_by_handle(&row.file_type) else {
            discard(&store, &key).await;
            return Err(failed(keys::TYPE_NOT_ALLOWED));
        };
        let bytes = match store.fetch(&key, settings.max_upload_bytes).await? {
            Fetched::Found(bytes) => bytes,
            Fetched::Missing => return Err(failed(keys::MISSING)),
            Fetched::TooLarge => {
                discard(&store, &key).await;
                return Err(failed(keys::SIZE_MISMATCH));
            }
        };
        let render = RenderRequest {
            transforms: settings.transforms.clone(),
            focal_point: FocalPoint::CENTER,
        };
        match validate_and_render(settings, file_type, bytes, row.announced(), Some(render)).await {
            Ok((facts, rendered)) => {
                let (derivatives, disk_error) =
                    derivatives::store_rendered(&store, row.asset_id(), rendered).await;
                if let Some(error) = disk_error {
                    tracing::warn!(
                        target: "oxleaf",
                        "oxleaf: derivatives of the upload {} stay pending: {error}",
                        row.id
                    );
                }
                cx.carry(Validated {
                    row,
                    file_type,
                    facts,
                    derivatives,
                });
                Ok(())
            }
            Err(error) => {
                discard(&store, &key).await;
                Err(error)
            }
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<CreatedAsset>, Error> {
        let Validated {
            row,
            file_type,
            facts,
            derivatives,
        } = cx.carried::<Validated>().ok_or_else(Error::internal)?;
        let now = cx.now();
        let actor = *cx.principal().actor();
        let id = row.asset_id();

        let folder = recreate_path(cx.tx(), &row.folder, now).await?;
        let focal_point = (file_type.kind() == AssetKind::Image).then_some(FocalPoint::CENTER);
        let filename = cx
            .tx()
            .scope(async |tx| -> Result<String, Error> {
                let exec = tx.framework();
                let taken: HashSet<String> = rows::library(&exec, Some(&path_key(&folder)), None)
                    .await?
                    .into_iter()
                    .map(|row| row.filename)
                    .collect();
                let filename = with_suffix(&row.filename, |name| taken.contains(name));
                rows::insert(
                    &exec,
                    &NewAsset {
                        id,
                        filename: &filename,
                        folder: &folder,
                        file_type: file_type.handle(),
                        media_type: file_type.media_type(),
                        kind: file_type.kind(),
                        facts: &facts,
                        focal_point,
                        credit: "",
                        storage_name: &row.filename,
                        actor,
                        at: now,
                    },
                )
                .await?;
                derivatives::insert_rows(&exec, id, &derivatives, now).await?;
                delete_upload_row(&exec, row.id).await?;
                Ok(filename)
            })
            .await?;
        if derivatives
            .iter()
            .any(|(_, state)| *state == RowState::Pending)
        {
            dispatch_after_commit(cx.tx(), id).await?;
        }
        hand_off_search(cx.tx(), id).await?;

        let viewer = Viewer::of(cx.access(), cx.principal(), cx.sites()).await?;
        let asset = cx
            .tx()
            .scope(async |tx| -> Result<AssetDetail, Error> {
                let mut exec = tx.framework();
                let stored = rows::by_id(&exec, id).await?.ok_or_else(Error::internal)?;
                detail(&mut exec, &viewer, stored).await
            })
            .await?;
        let renamed_from = (filename != row.filename).then(|| row.filename.clone());
        let event = AssetCreated {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            asset: id,
            filename: filename.clone(),
            folder: folder.clone(),
            kind: file_type.kind(),
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Asset,
                id: Some(id.as_uuid()),
                label: filename,
            }),
            site: None,
            site_group: None,
            details: json!({
                "folder": folder,
                "size": facts.size,
                "file_type": file_type.handle(),
            }),
        };
        Ok(Outcome::changed(
            CreatedAsset {
                asset,
                renamed_from,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}

/// Deletes an upload's object that failed its validation. The upload row stays, so a failed delete
/// leaves the object to the sweep; it is logged and does not change the answer.
async fn discard(store: &AssetStore, key: &str) {
    if let Err(error) = store.delete(key).await {
        tracing::warn!(target: "oxleaf", "oxleaf: the invalid upload {key} was not deleted: {error}");
    }
}
