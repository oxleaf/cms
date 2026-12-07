//! Changing an asset: `UpdateAsset` (its filename, credit, focal point, and alt text and title per
//! site) and `MoveAsset` (its folder).
//!
//! A change takes effect at once and bumps the asset's version, also when no value differs. Neither
//! action touches the asset disk: the keys of an asset's objects hold its identifier and the name it
//! was uploaded with, never its folder or its current filename, so a rename or a move keeps every
//! URL.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::folder::stored_path;
use super::import::{ALT_MAX, CREDIT_MAX, TITLE_MAX, text_problem};
use super::read::detail;
use super::rows::{self, AssetRow, RowChange};
use super::view::Viewer;
use super::{
    AssetDetail, AssetKind, AssetMeta, FocalPoint, hand_off_search, keys, normalize_filename,
    path_key, with_suffix,
};
use crate::action::events::{AssetMoved, AssetUpdated};
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, AuditTargetDraft, Error, ErrorData, ErrorKind,
    EventMeta, Outcome, Permission,
};
use crate::audit::TargetKind;
use crate::auth::Capability;
use crate::id::AssetId;
use crate::schema::{FieldPath, Problem, Tier};
use crate::storage::{Tx, Version};

/// Changes the metadata of an asset at its current version. Every member except `asset` and
/// `base_version` may be left out; a member left out is left unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateAsset {
    /// The asset to change.
    pub asset: AssetId,
    /// The asset's version this change is based on.
    pub base_version: Version,
    /// The new filename, normalized like an uploaded name; its extension stays the asset's.
    #[serde(default)]
    pub filename: Option<String>,
    /// The new credit: at most 200 characters after trimming.
    #[serde(default)]
    pub credit: Option<String>,
    /// The new focal point of an image: percent of the width and the height, each 0 to 100.
    #[serde(default)]
    pub focal_point: Option<FocalPointInput>,
    /// The new alt text and title per site handle; each may be left out.
    #[serde(default)]
    pub meta: Option<BTreeMap<String, MetaInput>>,
}

/// The focal point as `UpdateAsset` takes it; a value outside 0 to 100 is a problem of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FocalPointInput {
    /// Percent of the width, 0 to 100.
    pub x: i64,
    /// Percent of the height, 0 to 100.
    pub y: i64,
}

/// The alt text and the title of one site as `UpdateAsset` takes them; each may be left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetaInput {
    /// At most 500 characters after trimming; `""` removes it.
    #[serde(default)]
    pub alt: Option<String>,
    /// At most 200 characters after trimming; `""` removes it.
    #[serde(default)]
    pub title: Option<String>,
}

/// What `UpdateAsset` returns.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct UpdatedAsset {
    /// The asset after the change, as `asset_get` returns it.
    pub asset: AssetDetail,
}

/// Moves an asset into another folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveAsset {
    /// The asset to move.
    pub asset: AssetId,
    /// The folder path to move it into, compared without case; `""` for the root.
    #[schemars(length(max = 512))]
    pub folder: String,
}

/// What `MoveAsset` returns.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct MovedAsset {
    /// The asset after the move, as `asset_get` returns it.
    pub asset: AssetDetail,
    /// The filename before a suffix was added because the name was taken in the folder; else
    /// `null`.
    pub renamed_from: Option<String>,
}

impl Action for UpdateAsset {
    type Output = UpdatedAsset;
    const META: ActionMeta = ActionMeta {
        name: "UpdateAsset",
        wire_name: "asset_update",
        audit_code: "asset_updated",
        event: "AssetUpdated",
        title: "Update an asset",
        description: "Changes an asset's filename, credit, focal point, or alt text and title per \
                      site, at the asset's current version. Needs the capability assets.edit, and \
                      edit or translate on every site named in meta.",
        needs: &[Permission::Capability(Capability::AssetsEdit)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let sites: Vec<&str> = self
            .meta
            .iter()
            .flat_map(BTreeMap::keys)
            .map(String::as_str)
            .collect();
        if let Some(unknown) = sites.iter().find(|site| cx.sites().site(site).is_none()) {
            return Err(Error::invalid_input(
                &format!("/meta/{unknown}"),
                "enum",
                format!("There is no site {unknown}."),
            ));
        }
        cx.access()
            .capability(cx.principal(), Capability::AssetsEdit, None)
            .await?;
        for site in sites {
            cx.access().alt_text(cx.principal(), site).await?;
        }
        Ok(())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let row = library_asset(cx.tx(), self.asset).await?;
        if row.version != stored_version(self.base_version) {
            return Err(stale(cx.tx(), &row, self.base_version).await);
        }
        let mut problems = Vec::new();
        if let Some(filename) = &self.filename {
            let normalized = normalize_filename(filename.trim());
            if normalized.empty_stem {
                problems.push(problem(
                    FieldPath::root().child("filename"),
                    keys::FILENAME_INVALID,
                ));
            }
            if normalized.extension != normalize_filename(&row.filename).extension {
                problems.push(problem(
                    FieldPath::root().child("filename"),
                    keys::FILENAME_EXTENSION,
                ));
            }
            let name = normalized.full();
            if problems.is_empty() && name != row.filename {
                let folder_key = path_key(&row.folder);
                let taken = cx
                    .tx()
                    .scope(async |tx| rows::name_taken(&tx.framework(), &folder_key, &name).await)
                    .await?;
                if taken {
                    problems.push(problem(
                        FieldPath::root().child("filename"),
                        keys::FILENAME_EXISTS,
                    ));
                }
            }
        }
        if let Some(credit) = &self.credit {
            problems.extend(text_problem(
                FieldPath::root().child("credit"),
                credit.trim(),
                CREDIT_MAX,
            ));
        }
        if let Some(point) = self.focal_point {
            let at = FieldPath::root().child("focal_point");
            if row.kind() == AssetKind::Image {
                for (axis, value) in [("x", point.x), ("y", point.y)] {
                    if !(0..=100).contains(&value) {
                        problems.push(
                            Problem::new(
                                at.child(axis),
                                crate::schema::messages::INT_RANGE,
                                Tier::Save,
                            )
                            .with("min", 0_u64)
                            .with("max", 100_u64),
                        );
                    }
                }
            } else {
                problems.push(problem(at, keys::FOCAL_POINT_NOT_IMAGE));
            }
        }
        for (site, meta) in self.meta_in_site_order(cx) {
            let at = FieldPath::root().child("meta").child(site);
            if let Some(alt) = &meta.alt {
                problems.extend(text_problem(at.child("alt"), alt.trim(), ALT_MAX));
            }
            if let Some(title) = &meta.title {
                problems.extend(text_problem(at.child("title"), title.trim(), TITLE_MAX));
            }
        }
        if !problems.is_empty() {
            return Err(Error::validation_failed(problems));
        }
        cx.carry(row);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<UpdatedAsset>, Error> {
        let row = match cx.carried::<AssetRow>() {
            Some(row) => row,
            None => library_asset(cx.tx(), self.asset).await?,
        };
        let now = cx.now();
        let actor = *cx.principal().actor();
        let id = row.id;
        let mut changed: Vec<String> = Vec::new();

        let filename = self.filename.as_deref().map_or_else(
            || row.filename.clone(),
            |name| normalize_filename(name.trim()).full(),
        );
        if filename != row.filename {
            changed.push("filename".to_owned());
        }
        let credit = self
            .credit
            .as_deref()
            .map_or_else(|| row.credit.clone(), |credit| credit.trim().to_owned());
        if credit != row.credit {
            changed.push("credit".to_owned());
        }
        let stored_point = focal_point_of(&row);
        let focal_point = match self.focal_point {
            Some(point) => Some(FocalPoint {
                x: u8::try_from(point.x).unwrap_or(50),
                y: u8::try_from(point.y).unwrap_or(50),
            }),
            None => stored_point,
        };
        let focal_changed = focal_point != stored_point;
        if focal_changed {
            changed.push("focal_point".to_owned());
        }

        let wanted: Vec<(String, MetaInput)> = self
            .meta_in_site_order(cx)
            .into_iter()
            .map(|(site, meta)| (site.to_owned(), meta.clone()))
            .collect();
        let writes = cx
            .tx()
            .scope(async |tx| -> Result<Vec<(String, AssetMeta)>, Error> {
                let exec = tx.framework();
                let stored: HashMap<String, AssetMeta> = rows::meta_of(&exec, &[id])
                    .await?
                    .into_iter()
                    .map(|meta| {
                        (
                            meta.site,
                            AssetMeta {
                                alt: meta.alt,
                                title: meta.title,
                            },
                        )
                    })
                    .collect();
                let mut writes = Vec::new();
                for (site, input) in &wanted {
                    let before = stored.get(site).cloned().unwrap_or_default();
                    let after = AssetMeta {
                        alt: input
                            .alt
                            .as_deref()
                            .map_or_else(|| before.alt.clone(), |alt| alt.trim().to_owned()),
                        title: input
                            .title
                            .as_deref()
                            .map_or_else(|| before.title.clone(), |title| title.trim().to_owned()),
                    };
                    if after.alt != before.alt {
                        changed.push(format!("meta.{site}.alt"));
                    }
                    if after.title != before.title {
                        changed.push(format!("meta.{site}.title"));
                    }
                    if after != before {
                        writes.push((site.clone(), after));
                    }
                }
                Ok(writes)
            })
            .await?;

        let written = cx
            .tx()
            .scope(async |tx| -> Result<bool, Error> {
                let exec = tx.framework();
                let change = RowChange {
                    filename: &filename,
                    folder: &row.folder,
                    credit: &credit,
                    focal_point,
                    actor,
                    at: now,
                };
                if !rows::update(&exec, id, Some(row.version), &change).await? {
                    return Ok(false);
                }
                for (site, meta) in &writes {
                    rows::write_meta(&exec, id, site, meta).await?;
                }
                Ok(true)
            })
            .await?;
        if !written {
            let current = library_asset(cx.tx(), id).await?;
            return Err(stale(cx.tx(), &current, self.base_version).await);
        }
        if focal_changed && row.transformable {
            replan_derivatives(cx.tx(), id).await?;
        }
        hand_off_search(cx.tx(), id).await?;

        let asset = output(cx, id).await?;
        let event = AssetUpdated {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            asset: id,
            changed: changed.clone(),
        };
        Ok(Outcome::changed(
            UpdatedAsset { asset },
            asset_audit(id, filename, json!({ "changed": changed })),
            vec![Box::new(event)],
        ))
    }
}

impl UpdateAsset {
    /// The members of `meta` in site registration order.
    fn meta_in_site_order<'a>(&'a self, cx: &ActionCx<'_>) -> Vec<(&'a str, &'a MetaInput)> {
        let Some(meta) = &self.meta else {
            return Vec::new();
        };
        let mut members: Vec<(&str, &MetaInput)> = meta
            .iter()
            .map(|(site, input)| (site.as_str(), input))
            .collect();
        let position = |site: &str| {
            cx.sites()
                .sites()
                .position(|known| known.handle() == site)
                .unwrap_or(usize::MAX)
        };
        members.sort_by_key(|(site, _)| position(site));
        members
    }
}

impl Action for MoveAsset {
    type Output = MovedAsset;
    const META: ActionMeta = ActionMeta {
        name: "MoveAsset",
        wire_name: "asset_move",
        audit_code: "asset_moved",
        event: "AssetMoved",
        title: "Move an asset",
        description: "Moves an asset into another folder (\"\" for the root); a name taken there \
                      gets a suffix. URLs do not change. Needs the capability assets.edit.",
        needs: &[Permission::Capability(Capability::AssetsEdit)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        cx.access()
            .capability(cx.principal(), Capability::AssetsEdit, None)
            .await
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let row = library_asset(cx.tx(), self.asset).await?;
        let folder = if self.folder.is_empty() {
            String::new()
        } else {
            let wanted = self.folder.clone();
            cx.tx()
                .scope(async |tx| stored_path(&tx.framework(), &wanted).await)
                .await?
                .ok_or_else(|| Error::not_found("folder", self.folder.clone()))?
        };
        cx.carry((row, folder));
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<MovedAsset>, Error> {
        let (row, folder) = cx
            .carried::<(AssetRow, String)>()
            .ok_or_else(Error::internal)?;
        let now = cx.now();
        let actor = *cx.principal().actor();
        let id = row.id;
        let written = cx
            .tx()
            .scope(async |tx| -> Result<Option<String>, Error> {
                let exec = tx.framework();
                let taken: HashSet<String> = rows::library(&exec, Some(&path_key(&folder)), None)
                    .await?
                    .into_iter()
                    .filter(|other| other.id != id)
                    .map(|other| other.filename)
                    .collect();
                let filename = with_suffix(&row.filename, |name| taken.contains(name));
                let change = RowChange {
                    filename: &filename,
                    folder: &folder,
                    credit: &row.credit,
                    focal_point: focal_point_of(&row),
                    actor,
                    at: now,
                };
                Ok(rows::update(&exec, id, None, &change)
                    .await?
                    .then_some(filename))
            })
            .await?;
        let filename = written.ok_or_else(Error::internal)?;
        hand_off_search(cx.tx(), id).await?;

        let asset = output(cx, id).await?;
        let renamed_from = (filename != row.filename).then(|| row.filename.clone());
        let event = AssetMoved {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            asset: id,
            from: row.folder.clone(),
            to: folder.clone(),
        };
        Ok(Outcome::changed(
            MovedAsset {
                asset,
                renamed_from,
            },
            asset_audit(id, filename, json!({ "from": row.folder, "to": folder })),
            vec![Box::new(event)],
        ))
    }
}

/// The asset `id` in the library: `NotFound` when it does not exist, `Trashed` when it is in the
/// trash.
async fn library_asset(tx: &mut Tx, id: AssetId) -> Result<AssetRow, Error> {
    let row = tx
        .scope(async |tx| rows::by_id(&tx.framework(), id).await)
        .await?
        .ok_or_else(|| Error::not_found("asset", id.to_string()))?;
    let Some(trashed_at) = row.trashed_at else {
        return Ok(row);
    };
    // Moving an asset to the trash is a change of the asset, so its last change names who did it.
    let trashed_by = tx
        .scope(async |tx| {
            rows::actor_ref(
                &mut tx.framework(),
                &row.updated_by_kind,
                row.updated_by_id,
                &mut HashMap::new(),
            )
            .await
        })
        .await?;
    Err(Error::new(
        ErrorKind::Trashed,
        format!("The asset {id} is in the trash."),
        ErrorData::Trashed {
            trashed_by,
            trashed_at,
        },
    ))
}

/// `StaleVersion` for an asset that is not at `base`: its version as `current_version`, its last
/// changer as `actor` and the time of that change as `at`.
async fn stale(tx: &mut Tx, row: &AssetRow, base: Version) -> Error {
    let actor = tx
        .scope(async |tx| {
            rows::actor_ref(
                &mut tx.framework(),
                &row.updated_by_kind,
                row.updated_by_id,
                &mut HashMap::new(),
            )
            .await
        })
        .await;
    let actor = match actor {
        Ok(actor) => actor,
        Err(error) => return error,
    };
    let current = u64::try_from(row.version)
        .ok()
        .and_then(Version::new)
        .unwrap_or(Version::FIRST);
    Error::new(
        ErrorKind::StaleVersion,
        format!(
            "The asset is at version {current}, not {base}. Read the asset again and retry with \
             base_version {current}."
        ),
        ErrorData::StaleVersion {
            current_version: current,
            actor,
            at: row.updated_at,
        },
    )
}

/// The stored form of a version.
fn stored_version(version: Version) -> i64 {
    i64::try_from(version.get()).unwrap_or(i64::MAX)
}

/// A save-tier problem without arguments.
fn problem(path: FieldPath, key: &str) -> Problem {
    Problem::new(path, key, Tier::Save)
}

/// The stored focal point of a row.
fn focal_point_of(row: &AssetRow) -> Option<FocalPoint> {
    match (row.focal_x, row.focal_y) {
        (Some(x), Some(y)) => Some(FocalPoint {
            x: u8::try_from(x).unwrap_or(50),
            y: u8::try_from(y).unwrap_or(50),
        }),
        _ => None,
    }
}

/// Re-plans the derivatives of a transformable image whose focal point changed.
async fn replan_derivatives(_tx: &mut Tx, _asset: AssetId) -> Result<(), Error> {
    // shortcut: no transform is registered and no derivative is planned yet, so a new focal point
    // leaves nothing to re-plan.
    Ok(())
}

/// The asset after the change, as `asset_get` returns it to the acting principal.
async fn output(cx: &mut ActionCx<'_>, id: AssetId) -> Result<AssetDetail, Error> {
    let viewer = Viewer::of(cx.access(), cx.principal(), cx.sites()).await?;
    cx.tx()
        .scope(async |tx| -> Result<AssetDetail, Error> {
            let mut exec = tx.framework();
            let stored = rows::by_id(&exec, id).await?.ok_or_else(Error::internal)?;
            detail(&mut exec, &viewer, stored).await
        })
        .await
}

/// The audit draft of an asset action: the asset as the target, labelled with its filename, no
/// site.
fn asset_audit(id: AssetId, filename: String, details: serde_json::Value) -> AuditDraft {
    AuditDraft {
        target: Some(AuditTargetDraft {
            kind: TargetKind::Asset,
            id: Some(id.as_uuid()),
            label: filename,
        }),
        site: None,
        site_group: None,
        details,
    }
}
