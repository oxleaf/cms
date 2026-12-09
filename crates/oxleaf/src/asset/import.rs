//! `import`: how seeds and fixtures create assets with fixed identifiers and times.

use std::collections::BTreeMap;

use laravel::storage::Bytes;
use laravel::time::Timestamp;

use super::derivatives::{self, RowState};
use super::plan::ImageFacts;
use super::rows::{self, NewAsset};
use super::validate::{RenderRequest, image_facts, validate_and_render};
use super::{
    Asset, AssetKind, AssetMeta, AssetSettings, AssetStore, FocalPoint, keys, normalize_filename,
    original_key, path_key, validate_path,
};
use crate::action::{Actor, Error};
use crate::id::AssetId;
use crate::schema::{FieldPath, Problem, Tier};
use crate::storage::{Tx, Version};

/// The most characters a credit has, after trimming.
pub(crate) const CREDIT_MAX: usize = 200;
/// The most characters an alt text has, after trimming.
pub(crate) const ALT_MAX: usize = 500;
/// The most characters a title has, after trimming.
pub(crate) const TITLE_MAX: usize = 200;

/// An asset for [`import`].
#[derive(Clone, Debug)]
pub struct ImportAsset {
    /// The fixed identifier the asset is created with.
    pub id: AssetId,
    /// Normalized on the way in; a taken name is an error, not a suffix.
    pub filename: String,
    /// Missing folders are created.
    pub folder: String,
    /// The contents of the file, validated as an upload is.
    pub bytes: Bytes,
    /// By site handle.
    pub meta: BTreeMap<String, AssetMeta>,
    /// The credit line of the asset, at most 200 characters after trimming; empty for none.
    pub credit: String,
    /// `None`: 50 / 50 for an image.
    pub focal_point: Option<FocalPoint>,
    /// Who uploaded the asset; it is also recorded as the last to update it.
    pub uploaded_by: Actor,
    /// When the asset was created; also its last update time.
    pub created_at: Timestamp,
    /// Whether an image's derivatives are generated before `import` returns.
    pub derivatives: ImportDerivatives,
    /// `Some`: the asset is created in the trash, its objects under the trash prefix.
    pub trashed: Option<ImportTrashed>,
}

/// Whether `import` generates an image's derivatives before it returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportDerivatives {
    /// Every planned derivative is generated before `import` returns.
    All,
    /// The planned derivatives are recorded as pending.
    Skip,
}

/// How an imported asset sits in the trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportTrashed {
    /// When the asset was moved to the trash.
    pub at: Timestamp,
    /// Who moved the asset to the trash.
    pub by: Actor,
    /// The token of the trash prefix the asset's objects are stored under:
    /// `_trash/{trash_token}/{asset id}/…`.
    pub trash_token: String,
}

/// Creates an asset below the dispatcher, inside the caller's transaction: no audit entry, no
/// event, no write-log entry. The file is validated as an upload is, the metadata against its
/// limits; missing folders on its path are created; the original is written to
/// `assets/{id}/{filename}`; a transformable image's planned derivatives are generated and written
/// next to it (`ImportDerivatives::All`) or recorded as pending (`Skip`); the rows are inserted (an image gets the focal point 50 / 50 unless one
/// is given, and a site gets a meta row only for a non-empty alt text or title); and the asset's
/// search fields go to the search index. An asset imported with `trashed` is then moved to the
/// trash as `DeleteAsset` would leave it, with the given token: its objects under the trash prefix,
/// its trash item recorded, no search entry, version 2.
///
/// # Errors
///
/// `ValidationFailed` for a file or metadata that breaks a rule, a filename whose type the app does
/// not allow and a name that is taken in the folder; `InvalidInput` for a site that is not defined;
/// `Unavailable` when the disk fails; the storage errors of the writes.
///
/// # Panics
///
/// Panics outside an app.
pub async fn import(tx: &mut Tx, asset: ImportAsset) -> Result<Asset, Error> {
    let settings = laravel::resolve::<AssetSettings>()
        .await
        .map_err(|error| Error::from(crate::storage::database_error(error)))?;
    let filename = normalize_filename(&asset.filename).full();
    let Some(file_type) = settings.type_of(&filename) else {
        return Err(Error::validation_failed(vec![Problem::new(
            FieldPath::root().child("filename"),
            keys::TYPE_NOT_ALLOWED,
            Tier::Save,
        )]));
    };
    if !asset.folder.is_empty() {
        validate_path(&asset.folder).map_err(|problem| Error::validation_failed(vec![problem]))?;
    }
    for site in asset.meta.keys() {
        if tx.shared().sites.site(site).is_none() {
            return Err(Error::invalid_input(
                &format!("/meta/{site}"),
                "enum",
                format!("There is no site {site}."),
            ));
        }
    }
    let credit = asset.credit.trim().to_owned();
    let meta: BTreeMap<String, AssetMeta> = asset
        .meta
        .iter()
        .map(|(site, meta)| {
            (
                site.clone(),
                AssetMeta {
                    alt: meta.alt.trim().to_owned(),
                    title: meta.title.trim().to_owned(),
                },
            )
        })
        .collect();
    let mut problems = metadata_problems(&credit, &meta);
    if file_type.kind != AssetKind::Image && asset.focal_point.is_some() {
        problems.push(Problem::new(
            FieldPath::root().child("focal_point"),
            keys::FOCAL_POINT_NOT_IMAGE,
            Tier::Save,
        ));
    }
    if let Some(point) = asset.focal_point {
        for (axis, value) in [("x", point.x), ("y", point.y)] {
            if value > 100 {
                problems.push(
                    Problem::new(
                        FieldPath::root().child("focal_point").child(axis),
                        crate::schema::messages::INT_RANGE,
                        Tier::Save,
                    )
                    .with("min", 0_u64)
                    .with("max", 100_u64),
                );
            }
        }
    }
    if !problems.is_empty() {
        return Err(Error::validation_failed(problems));
    }

    let size = asset.bytes.len() as u64;
    let focal_point = match file_type.kind {
        AssetKind::Image => Some(asset.focal_point.unwrap_or(FocalPoint::CENTER)),
        _ => None,
    };
    let render = (asset.derivatives == ImportDerivatives::All).then(|| RenderRequest {
        transforms: settings.transforms.clone(),
        focal_point: focal_point.unwrap_or(FocalPoint::CENTER),
    });
    let (facts, rendered) =
        validate_and_render(&settings, file_type, asset.bytes.clone(), size, render).await?;
    let taken = tx
        .scope(async |tx| {
            rows::name_taken(&tx.framework(), &path_key(&asset.folder), &filename).await
        })
        .await?;
    if taken {
        return Err(Error::validation_failed(vec![Problem::new(
            FieldPath::root().child("filename"),
            keys::FILENAME_EXISTS,
            Tier::Save,
        )]));
    }
    let folder = super::recreate_path(tx, &asset.folder, asset.created_at).await?;
    let store = AssetStore::current().await;
    store
        .put(&original_key(asset.id, &filename), asset.bytes.clone())
        .await?;
    let derivative_rows = match asset.derivatives {
        ImportDerivatives::All => {
            let (states, disk_error) =
                derivatives::store_rendered(&store, asset.id, rendered).await;
            if let Some(error) = disk_error {
                return Err(error);
            }
            states
        }
        ImportDerivatives::Skip => image_facts(&facts)
            .map(|image| {
                let image = ImageFacts {
                    focal_point: focal_point.unwrap_or(FocalPoint::CENTER),
                    ..image
                };
                super::plan::plan(&settings.transforms, &image)
                    .into_iter()
                    .map(|planned| (planned, RowState::Pending))
                    .collect()
            })
            .unwrap_or_default(),
    };
    let new = NewAsset {
        id: asset.id,
        filename: &filename,
        folder: &folder,
        file_type: file_type.handle,
        media_type: file_type.media_type,
        kind: file_type.kind,
        facts: &facts,
        focal_point,
        credit: &credit,
        storage_name: &filename,
        actor: asset.uploaded_by,
        at: asset.created_at,
    };
    tx.scope(async |tx| -> Result<(), Error> {
        let exec = tx.framework();
        rows::insert(&exec, &new).await?;
        derivatives::insert_rows(&exec, asset.id, &derivative_rows, asset.created_at).await?;
        for (site, meta) in &meta {
            if !meta.alt.is_empty() || !meta.title.is_empty() {
                rows::insert_meta(&exec, asset.id, site, meta).await?;
            }
        }
        Ok(())
    })
    .await?;
    super::hand_off_search(tx, asset.id).await?;
    let mut version = Version::FIRST;
    let mut updated_by = asset.uploaded_by;
    let mut updated_at = crate::clock::truncate_to_millis(asset.created_at);
    if let Some(trashed) = &asset.trashed {
        let by = crate::action::actor_ref(tx, trashed.by).await?;
        super::trash_below(
            tx,
            asset.id,
            &trashed.trash_token,
            trashed.by,
            &by,
            trashed.at,
        )
        .await?;
        version = Version::new(2).unwrap_or(Version::FIRST);
        updated_by = trashed.by;
        updated_at = crate::clock::truncate_to_millis(trashed.at);
    }

    let at = crate::clock::truncate_to_millis(asset.created_at);
    Ok(Asset {
        id: asset.id,
        version,
        filename,
        folder,
        kind: file_type.kind,
        file_type: file_type.handle.to_owned(),
        media_type: file_type.media_type.to_owned(),
        size: facts.size,
        width: facts.width,
        height: facts.height,
        transformable: facts.transformable,
        focal_point,
        credit,
        uploaded_by: asset.uploaded_by,
        created_at: at,
        updated_by,
        updated_at,
    })
}

/// The problems of the shared and per-site texts: too long after trimming, or holding a control
/// character.
fn metadata_problems(credit: &str, meta: &BTreeMap<String, AssetMeta>) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut check = |path: FieldPath, text: &str, max: usize| {
        problems.extend(text_problem(path, text, max));
    };
    check(FieldPath::root().child("credit"), credit, CREDIT_MAX);
    for (site, meta) in meta {
        let at = FieldPath::root().child("meta").child(site);
        check(at.child("alt"), &meta.alt, ALT_MAX);
        check(at.child("title"), &meta.title, TITLE_MAX);
    }
    problems
}

/// The problem of a trimmed credit, alt text or title at `path`: a control character (U+0000 to
/// U+001F, U+007F), else more than `max` characters.
pub(crate) fn text_problem(path: FieldPath, text: &str, max: usize) -> Option<Problem> {
    if text
        .chars()
        .any(|c| c.is_control() && (c <= '\u{1F}' || c == '\u{7F}'))
    {
        Some(Problem::new(path, keys::CONTROL_CHARACTER, Tier::Save))
    } else if text.chars().count() > max {
        Some(Problem::new(path, crate::schema::messages::MAX_LENGTH, Tier::Save).with("max", max))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_checked_for_length_and_control_characters() {
        let mut meta = BTreeMap::new();
        meta.insert(
            "demo-en".to_owned(),
            AssetMeta {
                alt: "a".repeat(501),
                title: "line\nbreak".to_owned(),
            },
        );

        let problems = metadata_problems(&"c".repeat(200), &meta);

        let found: Vec<(&str, &str)> = problems
            .iter()
            .map(|problem| (problem.path.as_str(), problem.key.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("meta.demo-en.alt", "validation.maxLength"),
                ("meta.demo-en.title", keys::CONTROL_CHARACTER)
            ]
        );
    }
}
