//! Asking for an upload: the read `upload_url`, the rows of `oxleaf_asset_uploads`, and
//! [`stage_upload`] for uploads without a browser.
//!
//! An upload has three steps, and all three go through Oxleaf on every disk. The client reads
//! `upload_url` for one file: Oxleaf checks the name, the type, the size and the folder, reserves an
//! [`UploadId`] and answers with a signed URL of the upload endpoint. The client sends the bytes
//! with one `PUT` to that URL; the endpoint validates them before it stores them at
//! `assets/{upload}/{filename}`. The client dispatches `CreateAsset` with the `UploadId`, which
//! becomes the asset's identifier.

use laravel::db::{FromRow, col, values};
use laravel::storage::Bytes;
use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::config::{AssetSettings, FileType};
use super::folder::stored_path;
use super::rows::{actor_columns, query_error};
use super::{AssetStore, keys, normalize_filename, original_key, validate_file};
use crate::action::{Actor, Error, ErrorData, ErrorKind, Permission, Principal, Read, ReadCx};
use crate::action::{ReadMeta, ReadRegistry};
use crate::auth::Capability;
use crate::id::UploadId;
use crate::schema::{FieldPath, Problem, Tier};
use crate::storage::Exec;

/// The table of the uploads that are not finalized yet.
pub(crate) const UPLOADS: &str = "oxleaf_asset_uploads";

/// How long the signed URL of an upload accepts its `PUT`.
const URL_LIFETIME: SignedDuration = SignedDuration::from_mins(60);

/// How long an upload waits to be finalized before the sweep removes it.
const UPLOAD_LIFETIME: SignedDuration = SignedDuration::from_hours(24);

/// The input of `upload_url`: one file to upload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UploadUrl {
    /// The file's name as the user has it; it is normalized.
    pub filename: String,
    /// The file's size in bytes.
    pub size: u64,
    /// The folder path to upload into; `""` (the default) is the root.
    #[serde(default)]
    pub folder: Option<String>,
}

/// What `upload_url` answers: where to send the bytes and how.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UploadTicket {
    /// The reserved upload; `CreateAsset` takes it, and it becomes the asset's identifier.
    pub upload: UploadId,
    /// The signed URL of the upload endpoint on the origin of the request (`APP_URL` outside a
    /// request).
    pub url: String,
    /// Always `PUT`.
    pub method: String,
    /// The `Content-Type` the `PUT` sends: the media type of the file's type.
    pub media_type: String,
    /// The last moment the `PUT` is accepted.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub expires_at: Timestamp,
    /// The normalized filename.
    pub filename: String,
    /// The key of the object on the asset disk: `assets/{upload}/{filename}`.
    pub key: String,
}

/// A row of `oxleaf_asset_uploads`.
#[derive(Clone, Debug, FromRow)]
pub(crate) struct UploadRow {
    pub(crate) id: UploadId,
    /// The normalized filename that was asked for.
    pub(crate) filename: String,
    /// The folder as stored when the upload was asked for; `""` for the root.
    pub(crate) folder: String,
    pub(crate) file_type: String,
    /// The announced size in bytes.
    pub(crate) size: i64,
    pub(crate) actor_kind: String,
    pub(crate) actor_id: Option<Uuid>,
    pub(crate) expires_at: Timestamp,
}

impl UploadRow {
    /// The key the upload's object is stored at.
    pub(crate) fn key(&self) -> String {
        original_key(self.asset_id(), &self.filename)
    }

    /// The identifier the asset gets.
    pub(crate) fn asset_id(&self) -> crate::id::AssetId {
        crate::id::AssetId::from_uuid(self.id.as_uuid())
            .unwrap_or_else(|_| unreachable!("an upload identifier is never nil"))
    }

    /// The announced size.
    pub(crate) fn announced(&self) -> u64 {
        u64::try_from(self.size).unwrap_or(0)
    }

    /// Whether `actor` asked for the upload.
    pub(crate) fn asked_by(&self, actor: Actor) -> bool {
        let (kind, id) = actor_columns(actor);
        self.actor_kind == kind && self.actor_id == id
    }
}

/// The upload row with this identifier.
pub(crate) async fn upload_row(exec: &Exec<'_>, id: UploadId) -> Result<Option<UploadRow>, Error> {
    exec.table(UPLOADS)
        .map_err(Error::from)?
        .filter(col("id").eq(id))
        .first()
        .await
        .map_err(query_error)
}

/// Deletes the upload row with this identifier.
pub(crate) async fn delete_upload_row(exec: &Exec<'_>, id: UploadId) -> Result<(), Error> {
    exec.table(UPLOADS)
        .map_err(Error::from)?
        .filter(col("id").eq(id))
        .delete()
        .await
        .map_err(query_error)?;
    Ok(())
}

/// What the checks of an upload found: the file's type, the normalized filename and the folder as
/// stored.
struct Checked {
    file_type: FileType,
    filename: String,
    folder: String,
}

/// The checks of `upload_url`, in their order; the first that fails ends them with one save-tier
/// problem: a filename without an allowed type, an empty file, a file over the upload limit, a
/// folder that does not exist.
async fn check(
    exec: &Exec<'_>,
    settings: &AssetSettings,
    input: &UploadUrl,
) -> Result<Checked, Error> {
    let problem =
        |path: &str, key: &str| Problem::new(FieldPath::root().child(path), key, Tier::Save);
    let filename = normalize_filename(&input.filename).full();
    let Some(file_type) = settings.type_of(&filename) else {
        return Err(Error::validation_failed(vec![problem(
            "filename",
            keys::TYPE_NOT_ALLOWED,
        )]));
    };
    if input.size == 0 {
        return Err(Error::validation_failed(vec![problem("size", keys::EMPTY)]));
    }
    if input.size > settings.max_upload_bytes {
        return Err(Error::validation_failed(vec![
            problem("size", keys::TOO_LARGE).with("max_bytes", settings.max_upload_bytes),
        ]));
    }
    let folder = match input.folder.as_deref().unwrap_or("") {
        "" => String::new(),
        path => match stored_path(exec, path).await? {
            Some(stored) => stored,
            None => {
                return Err(Error::validation_failed(vec![problem(
                    "folder",
                    keys::FOLDER_NOT_FOUND,
                )]));
            }
        },
    };
    Ok(Checked {
        file_type,
        filename,
        folder,
    })
}

/// `upload_url`: needs `assets.upload`. It writes no audit entry and is not in the write log; the
/// one row it inserts, the reservation, no read returns.
impl Read for UploadUrl {
    type Output = UploadTicket;
    const META: ReadMeta = ReadMeta {
        name: "upload_url",
        struct_name: "UploadUrl",
        title: "Ask for an upload URL",
        description: "The first of three steps to upload a file. Checks a file's name, its exact \
                      size in bytes and its folder, and answers with upload, url and media_type. \
                      Second, send the file's raw bytes to url with one HTTP PUT within 60 \
                      minutes, with the header Content-Type set to media_type; the URL is signed, \
                      so the PUT needs no token, and it answers 204. Third, call asset_create \
                      with upload. Needs the capability assets.upload.",
        needs: &[Permission::Capability(Capability::AssetsUpload)],
        user_only: false,
        cli: true,
        mcp: true,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<UploadTicket, Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsUpload, None)
            .await?;
        let settings = cx.asset_settings();
        let now = cx.now();
        let upload = UploadId::new();
        let mut tx = cx.source().begin().await?;
        let actor = *cx.principal().actor();
        let reserved = tx
            .scope(async |tx| -> Result<Checked, Error> {
                let exec = tx.framework();
                let checked = check(&exec, settings, &self).await?;
                let (actor_kind, actor_id) = actor_columns(actor);
                exec.table(UPLOADS)
                    .map_err(Error::from)?
                    .insert(values! {
                        id: upload,
                        filename: checked.filename.as_str(),
                        folder: checked.folder.as_str(),
                        file_type: checked.file_type.handle(),
                        size: i64::try_from(self.size).unwrap_or(i64::MAX),
                        actor_kind: actor_kind,
                        actor_id: actor_id,
                        created_at: now,
                        expires_at: now + UPLOAD_LIFETIME,
                    })
                    .await
                    .map_err(query_error)?;
                Ok(checked)
            })
            .await;
        let checked = match reserved {
            Ok(checked) => checked,
            Err(error) => {
                tx.rollback().await?;
                return Err(error);
            }
        };
        let expires_at = now + URL_LIFETIME;
        // The framework checks the expiry against its own clock, so it also sets it from that
        // clock: a test-mode app may hold Oxleaf's clock at another time than the framework's.
        let url = laravel::url::temporary_signed_route(
            super::endpoint::upload,
            URL_LIFETIME,
            upload.as_uuid(),
        )
        .map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                format!("the upload URL could not be signed: {error:#}"),
                ErrorData::None,
            )
        });
        let url = match url {
            Ok(url) => url,
            Err(error) => {
                tx.rollback().await?;
                return Err(error);
            }
        };
        tx.commit().await?;
        let key = original_key(
            crate::id::AssetId::from_uuid(upload.as_uuid())
                .unwrap_or_else(|_| unreachable!("a new identifier is never nil")),
            &checked.filename,
        );
        Ok(UploadTicket {
            upload,
            url,
            method: "PUT".to_owned(),
            media_type: checked.file_type.media_type().to_owned(),
            expires_at,
            filename: checked.filename,
            key,
        })
    }
}

/// Uploads a file without a browser: runs the checks of `upload_url` as `principal` (which reserves
/// the upload), validates `bytes` as the upload endpoint does, and stores them at the upload's key.
/// Returns the [`UploadId`] to pass to `CreateAsset`.
///
/// # Errors
///
/// The errors of `upload_url` (`Unauthenticated`, `PermissionDenied`, `ValidationFailed` for the
/// name, the size or the folder); `ValidationFailed` with the problem of the content validation;
/// `Unavailable` when the disk fails.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub async fn stage_upload(
    principal: &Principal,
    filename: &str,
    folder: &str,
    bytes: Bytes,
) -> Result<UploadId, Error> {
    let reads = laravel::resolve::<ReadRegistry>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let settings = laravel::resolve::<AssetSettings>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let ticket = reads
        .run(
            principal,
            UploadUrl {
                filename: filename.to_owned(),
                size: bytes.len() as u64,
                folder: Some(folder.to_owned()),
            },
        )
        .await?;
    let file_type = settings
        .type_of(&ticket.filename)
        .ok_or_else(Error::internal)?;
    let size = bytes.len() as u64;
    validate_file(&settings, file_type, bytes.clone(), size).await?;
    AssetStore::current().await.put(&ticket.key, bytes).await?;
    Ok(ticket.upload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_must_be_a_whole_number_from_0() {
        for input in [
            serde_json::json!({ "filename": "a.png", "size": -1 }),
            serde_json::json!({ "filename": "a.png", "size": 1.5 }),
            serde_json::json!({ "filename": "a.png" }),
            serde_json::json!({ "size": 10 }),
        ] {
            assert!(
                serde_json::from_value::<UploadUrl>(input.clone()).is_err(),
                "{input}"
            );
        }
        let ok: UploadUrl =
            serde_json::from_value(serde_json::json!({ "filename": "a.png", "size": 3 }))
                .expect("decodes");
        assert_eq!(ok.folder, None);
    }
}
