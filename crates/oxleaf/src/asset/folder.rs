//! Folders: stored paths that group assets, the actions `CreateFolder` and `DeleteFolder`, and the
//! read `folder_list`.
//!
//! A folder is not a directory on the asset disk: creating, deleting or filling one never touches
//! the disk. A path has 1 to 8 segments of 1 to 64 characters from `A`–`Z`, `a`–`z`, `0`–`9`, `-`
//! and `_`, joined by `/`. Paths are stored as entered and compared without case (ASCII), through
//! their key, the path in ASCII lowercase. The root is the empty path; it is no row.

use laravel::db::{FromRow, col, values};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::keys;
use super::rows::{self, counts_by_folder, query_error};
use crate::action::events::{FolderCreated, FolderDeleted};
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, Error, EventMeta, Outcome,
    Permission, Read, ReadCx, ReadMeta,
};
use crate::audit::TargetKind;
use crate::auth::Capability;
use crate::schema::{FieldPath, Problem, Tier};
use crate::storage::{Exec, Tx};

pub(crate) const FOLDERS: &str = "oxleaf_asset_folders";

/// The most segments a folder path has.
pub(crate) const MAX_DEPTH: usize = 8;

/// The most characters a segment has.
const MAX_SEGMENT_CHARS: usize = 64;

/// The key of a path: the path in ASCII lowercase.
#[must_use]
pub(crate) fn path_key(path: &str) -> String {
    path.to_ascii_lowercase()
}

/// Checks a folder path that is not the root, as the problem of the path `folder` that comes
/// first: a segment that breaks the rule (`asset.folder.invalidName`), then more than eight
/// segments (`asset.folder.tooDeep`, argument `max`).
pub(crate) fn validate_path(path: &str) -> Result<(), Problem> {
    let at = FieldPath::root().child("folder");
    let segments: Vec<&str> = path.split('/').collect();
    let valid = |segment: &&str| {
        (1..=MAX_SEGMENT_CHARS).contains(&segment.len())
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    };
    if !segments.iter().all(valid) {
        return Err(Problem::new(at, keys::FOLDER_INVALID_NAME, Tier::Save));
    }
    if segments.len() > MAX_DEPTH {
        return Err(Problem::new(at, keys::FOLDER_TOO_DEEP, Tier::Save).with("max", MAX_DEPTH));
    }
    Ok(())
}

/// A row of `oxleaf_asset_folders`.
#[derive(Clone, Debug, FromRow)]
pub(crate) struct FolderRow {
    pub(crate) path: String,
    pub(crate) path_key: String,
}

/// Every folder.
pub(crate) async fn all(exec: &Exec<'_>) -> Result<Vec<FolderRow>, Error> {
    exec.table(FOLDERS)
        .map_err(Error::from)?
        .get()
        .await
        .map_err(query_error)
}

/// The stored path of the folder with this path, compared without case.
pub(crate) async fn stored_path(exec: &Exec<'_>, path: &str) -> Result<Option<String>, Error> {
    let row: Option<FolderRow> = exec
        .table(FOLDERS)
        .map_err(Error::from)?
        .filter(col("path_key").eq(path_key(path)))
        .first()
        .await
        .map_err(query_error)?;
    Ok(row.map(|row| row.path))
}

/// Inserts a folder row with the path as given.
pub(crate) async fn insert(exec: &Exec<'_>, path: &str, at: Timestamp) -> Result<(), Error> {
    exec.table(FOLDERS)
        .map_err(Error::from)?
        .insert(values! {
            id: uuid::Uuid::new_v4(),
            path: path,
            path_key: path_key(path),
            created_at: crate::clock::truncate_to_millis(at),
        })
        .await
        .map_err(query_error)?;
    Ok(())
}

/// Recreates a folder path inside `tx`: every missing folder on it is inserted, from the top down,
/// with the spelling of `path`; existing folders keep their spelling. Returns the stored path, `""`
/// for the root. Writes no audit entry and emits no event.
///
/// # Errors
///
/// The storage errors of the statements.
pub(crate) async fn recreate_path(tx: &mut Tx, path: &str, at: Timestamp) -> Result<String, Error> {
    if path.is_empty() {
        return Ok(String::new());
    }
    let path = path.to_owned();
    tx.scope(async |tx| -> Result<String, Error> {
        let exec = tx.framework();
        let mut stored = String::new();
        let mut given = String::new();
        for segment in path.split('/') {
            if !given.is_empty() {
                given.push('/');
            }
            given.push_str(segment);
            let found = match stored_path(&exec, &given).await? {
                Some(found) => found,
                None => {
                    let spelled = if stored.is_empty() {
                        segment.to_owned()
                    } else {
                        format!("{stored}/{segment}")
                    };
                    insert(&exec, &spelled, at).await?;
                    spelled
                }
            };
            stored = found;
        }
        Ok(stored)
    })
    .await
}

/// Creates an asset folder. Its parent must exist; the root needs no folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateFolder {
    /// The full path of the new folder: `images/press`.
    #[schemars(length(max = 512))]
    pub folder: String,
}

/// What `CreateFolder` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct CreatedFolder {
    /// The new folder, as `folder_list` lists it.
    pub folder: FolderItem,
}

/// Deletes an empty asset folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteFolder {
    /// The full path of the folder, compared without case.
    #[schemars(length(max = 512))]
    pub folder: String,
}

/// What `DeleteFolder` returns: no members (`{}`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct DeletedFolder {}

/// The `InvalidInput` of an action given the root, which is no folder.
fn root_refused() -> Error {
    Error::invalid_input(
        "/folder",
        "format",
        "The root is no folder: give a folder path.",
    )
}

/// The audit draft of a folder action: the folder as the target, labelled with its path; a folder
/// has no identifier.
fn folder_audit(path: &str) -> AuditDraft {
    AuditDraft {
        target: Some(AuditTargetDraft {
            kind: TargetKind::Folder,
            id: None,
            label: path.to_owned(),
        }),
        site: None,
        site_group: None,
        details: json!({}),
    }
}

impl Action for CreateFolder {
    type Output = CreatedFolder;
    const META: ActionMeta = ActionMeta {
        name: "CreateFolder",
        wire_name: "folder_create",
        audit_code: "folder_created",
        event: "FolderCreated",
        title: "Create an asset folder",
        description: "Creates a folder of the asset library from its full path (images/press); \
                      its parent must exist. Needs the capability assets.upload.",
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
        if self.folder.is_empty() {
            return Err(root_refused());
        }
        validate_path(&self.folder).map_err(|problem| Error::validation_failed(vec![problem]))?;
        let (parent, name) = match self.folder.rsplit_once('/') {
            Some((parent, name)) => (Some(parent.to_owned()), name.to_owned()),
            None => (None, self.folder.clone()),
        };
        let wanted = self.folder.clone();
        let (parent_stored, exists) = cx
            .tx()
            .scope(
                async |tx| -> Result<(Option<Option<String>>, bool), Error> {
                    let exec = tx.framework();
                    let parent_stored = match &parent {
                        Some(parent) => Some(stored_path(&exec, parent).await?),
                        None => None,
                    };
                    Ok((parent_stored, stored_path(&exec, &wanted).await?.is_some()))
                },
            )
            .await?;
        let stored = match (parent, parent_stored) {
            (Some(parent), Some(None)) => return Err(Error::not_found("folder", parent)),
            (_, Some(Some(parent))) => format!("{parent}/{name}"),
            (_, _) => name,
        };
        if exists {
            return Err(Error::validation_failed(vec![Problem::new(
                FieldPath::root().child("folder"),
                keys::FOLDER_EXISTS,
                Tier::Save,
            )]));
        }
        cx.carry(stored);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<CreatedFolder>, Error> {
        let path = cx.carried::<String>().ok_or_else(Error::internal)?;
        let now = cx.now();
        cx.tx()
            .scope(async |tx| insert(&tx.framework(), &path, now).await)
            .await?;
        let event = FolderCreated {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            folder: path.clone(),
        };
        let audit = folder_audit(&path);
        let folder = FolderItem {
            name: name_of(&path),
            parent: parent_of(&path),
            path,
            asset_count: 0,
            folder_count: 0,
        };
        Ok(Outcome::changed(
            CreatedFolder { folder },
            audit,
            vec![Box::new(event)],
        ))
    }
}

impl Action for DeleteFolder {
    type Output = DeletedFolder;
    const META: ActionMeta = ActionMeta {
        name: "DeleteFolder",
        wire_name: "folder_delete",
        audit_code: "folder_deleted",
        event: "FolderDeleted",
        title: "Delete an asset folder",
        description: "Deletes an empty folder of the asset library; a folder that holds an asset \
                      or a subfolder is a conflict. Needs the capability assets.upload.",
        needs: &[Permission::Capability(Capability::AssetsUpload)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: true,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsUpload, None)
            .await
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if self.folder.is_empty() {
            return Err(root_refused());
        }
        let wanted = self.folder.clone();
        let found = cx
            .tx()
            .scope(async |tx| -> Result<Option<(String, bool)>, Error> {
                let exec = tx.framework();
                let Some(stored) = stored_path(&exec, &wanted).await? else {
                    return Ok(None);
                };
                let key = path_key(&stored);
                let holds_asset = !rows::library(&exec, Some(&key), None).await?.is_empty();
                let prefix = format!("{key}/");
                let holds_folder = all(&exec)
                    .await?
                    .iter()
                    .any(|folder| folder.path_key.starts_with(&prefix));
                Ok(Some((stored, holds_asset || holds_folder)))
            })
            .await?;
        match found {
            None => Err(Error::not_found("folder", self.folder.clone())),
            Some((stored, true)) => Err(Error::conflict(
                "folder_not_empty",
                json!({ "folder": stored }),
                format!("The folder {stored} holds assets or folders."),
            )),
            Some((stored, false)) => {
                cx.carry(stored);
                Ok(())
            }
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<DeletedFolder>, Error> {
        let path = cx.carried::<String>().ok_or_else(Error::internal)?;
        let now = cx.now();
        let key = path_key(&path);
        cx.tx()
            .scope(async |tx| -> Result<(), Error> {
                tx.framework()
                    .table(FOLDERS)
                    .map_err(Error::from)?
                    .filter(col("path_key").eq(key))
                    .delete()
                    .await
                    .map_err(query_error)?;
                Ok(())
            })
            .await?;
        let event = FolderDeleted {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            folder: path.clone(),
        };
        Ok(Outcome::changed(
            DeletedFolder {},
            folder_audit(&path),
            vec![Box::new(event)],
        ))
    }
}

/// The parent of a stored path; `""` for a folder in the root.
fn parent_of(path: &str) -> String {
    path.rsplit_once('/')
        .map_or("", |(parent, _)| parent)
        .to_owned()
}

/// The last segment of a stored path.
fn name_of(path: &str) -> String {
    path.rsplit_once('/')
        .map_or(path, |(_, name)| name)
        .to_owned()
}

/// The input of `folder_list`: no fields (`{}`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct FolderList {}

/// What `folder_list` returns: every folder, a depth-first walk of the folder tree with siblings
/// by name ascending without case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct FolderListing {
    /// The folders, in the order of the walk.
    pub items: Vec<FolderItem>,
}

/// One folder of [`FolderListing`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct FolderItem {
    /// The stored path: `images/team`.
    pub path: String,
    /// The last segment: `team`.
    pub name: String,
    /// The parent's path; `""` for a folder in the root.
    pub parent: String,
    /// The library assets directly in the folder.
    pub asset_count: u64,
    /// The direct subfolders.
    pub folder_count: u64,
}

/// `folder_list`: needs `assets.view`.
impl Read for FolderList {
    type Output = FolderListing;
    const META: ReadMeta = ReadMeta {
        name: "folder_list",
        struct_name: "FolderList",
        title: "List asset folders",
        description: "Lists every folder of the asset library depth first, siblings by name, each \
                      with the number of assets and subfolders directly in it. Needs the \
                      capability assets.view.",
        needs: &[Permission::Capability(Capability::AssetsView)],
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<FolderListing, Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsView, None)
            .await?;
        let exec = cx.reader().exec();
        let folders = all(&exec).await?;
        let counts = counts_by_folder(&exec).await?;
        Ok(FolderListing {
            items: listing(folders, |key| counts.get(key).copied().unwrap_or(0)),
        })
    }
}

/// The folders depth first, siblings by name without case, with their counts.
fn listing(mut folders: Vec<FolderRow>, assets_in: impl Fn(&str) -> u64) -> Vec<FolderItem> {
    folders.sort_by(|a, b| {
        let (a, b) = (a.path.split('/'), b.path.split('/'));
        a.map(str::to_ascii_lowercase)
            .cmp(b.map(str::to_ascii_lowercase))
    });
    let keys: Vec<String> = folders
        .iter()
        .map(|folder| folder.path_key.clone())
        .collect();
    folders
        .iter()
        .map(|folder| {
            let prefix = format!("{}/", folder.path_key);
            let folder_count = keys
                .iter()
                .filter(|key| {
                    key.strip_prefix(&prefix)
                        .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
                })
                .count() as u64;
            FolderItem {
                path: folder.path.clone(),
                name: name_of(&folder.path),
                parent: parent_of(&folder.path),
                asset_count: assets_in(&folder.path_key),
                folder_count,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str) -> FolderRow {
        FolderRow {
            path: path.to_owned(),
            path_key: path_key(path),
        }
    }

    #[test]
    fn a_path_has_valid_segments_and_at_most_eight_of_them() {
        assert!(validate_path("images/team_2026-a").is_ok());
        assert_eq!(
            validate_path("bad name").expect_err("refused").key,
            keys::FOLDER_INVALID_NAME
        );
        assert_eq!(
            validate_path("images/bad.name").expect_err("refused").key,
            keys::FOLDER_INVALID_NAME
        );
        assert_eq!(
            validate_path("a//b").expect_err("refused").key,
            keys::FOLDER_INVALID_NAME
        );
        let deep = validate_path("a/b/c/d/e/f/g/h/i").expect_err("refused");
        assert_eq!(deep.key, keys::FOLDER_TOO_DEEP);
        assert_eq!(deep.args["max"], 8);
        assert!(validate_path("a/b/c/d/e/f/g/h").is_ok());
    }

    #[test]
    fn the_listing_walks_depth_first_with_siblings_by_name_without_case() {
        let folders = vec![
            row("images/team"),
            row("Archive"),
            row("images"),
            row("documents"),
            row("images/press"),
        ];

        let items = listing(folders, |key| u64::from(key == "images"));

        let paths: Vec<&str> = items.iter().map(|item| item.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Archive",
                "documents",
                "images",
                "images/press",
                "images/team"
            ]
        );
        assert_eq!(items[2].folder_count, 2);
        assert_eq!(items[2].asset_count, 1);
        assert_eq!(items[4].parent, "images");
        assert_eq!(items[4].name, "team");
    }
}
