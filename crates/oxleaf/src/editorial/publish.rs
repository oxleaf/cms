//! `PublishLeaf` and `UnpublishLeaf`: the working draft of a leaf on one site goes live, or its live
//! version is removed. What both share with a scheduled publish: the problems that block a
//! publish, and the place where a slug that takes effect records its changed paths.

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::revision::{self, Pointers, Record};
use super::save::{self, Draft};
use super::schedule::store::{self, Time};
use super::{KnownTargets, RevisionEvent, Status};
use crate::action::events::{LeafPublished, LeafUnpublished};
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, ContentEvent, Error, ErrorData, ErrorKind, EventMeta,
    Handle, Outcome, Permission,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::LeafAction;
use crate::delivery::redirects::{self, Recorded, RedirectChange};
use crate::id::{LeafId, RevisionId};
use crate::schema::{Fields, Problem, RefTarget};
use crate::site::tree;
use crate::site::tree::unknown_content_type;
use crate::storage::{
    DocKind, Document, LeafSummary, PathChange, PublishFrom, StorageRead as _, Tx, Version,
};

/// What `PublishLeaf` and `UnpublishLeaf` return: the localization's state after the action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafPublishState {
    /// The published or unpublished leaf.
    pub leaf: LeafId,
    /// The handle of the site.
    pub site: String,
    /// The working draft's version: publishing and unpublishing do not change it.
    pub version: Version,
    /// The revision the action appended.
    pub revision: u32,
    /// The status of the leaf on the site after the action.
    pub status: Status,
    /// The localization's current path.
    pub path: String,
    /// When the live version went live; `null` after an unpublish.
    #[serde(
        serialize_with = "crate::time::serialize_option",
        deserialize_with = "crate::time::deserialize_option"
    )]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub published_at: Option<Timestamp>,
    /// The automatic redirects the action created.
    pub redirects_created: u32,
}

/// Makes the working draft of a leaf on one site its live version, with the app clock's now as
/// `published_at`. The working draft must pass both validation tiers: required fields and minimum
/// counts block a publish, although they do not block a save. A slug that waits in the working
/// draft takes effect. The publish appends a revision `published` that the working draft and the
/// live version both point to; the version does not change. A pending scheduled publish is
/// removed with its snapshot, because the leaf is live now; a pending scheduled unpublish stays.
/// Publishing a leaf whose working draft equals its live version publishes it again.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PublishLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The site whose working draft goes live.
    pub site: Handle,
    /// The working draft's version the publish is based on, as `leaf_get` returned it.
    pub base_version: Version,
}

impl Action for PublishLeaf {
    type Output = LeafPublishState;
    const META: ActionMeta = ActionMeta {
        name: "PublishLeaf",
        wire_name: "leaf_publish",
        audit_code: "published",
        event: "LeafPublished",
        title: "Publish a leaf",
        description: "Makes the working draft of a leaf on one site its live version. Required \
                      fields and minimum counts must be filled; leaf_get lists the problems a \
                      publish would meet. Pass the version that leaf_get returned as \
                      base_version; a stale version is refused.",
        needs: PUBLISH,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// An unknown site, an unknown leaf or a leaf outside the site's group is `NotFound`; the
    /// principal needs `publish` on the leaf and site.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = authorized(cx, self.leaf, &self.site).await?;
        cx.carry(target);
        Ok(())
    }

    /// In order: the leaf is not in the trash, it is enabled on the site, `base_version` is the
    /// working draft's version, and the working draft has no problem of either tier.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = carried_or_read(cx, self.leaf, &self.site).await?;
        let checked = checked(cx.tx(), target, self.leaf, &self.site, self.base_version).await?;
        let problems = publish_problems(
            cx.tx(),
            &checked.0.content_type,
            &self.site,
            &checked.1.fields,
        )
        .await?;
        if !problems.is_empty() {
            return Err(Error::validation_failed(problems));
        }
        cx.carry(checked);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafPublishState>, Error> {
        let (summary, draft) = match cx.carried::<(LeafSummary, Document)>() {
            Some(checked) => checked,
            None => {
                let target = save::draft_of(cx, self.leaf, &self.site).await?;
                checked(cx.tx(), target, self.leaf, &self.site, self.base_version).await?
            }
        };
        let leaf = self.leaf;
        let site = self.site.into_string();
        let stamp = save::stamp(cx).await?;
        let now = cx.now();
        cx.tx()
            .check_version(leaf, &site, self.base_version)
            .await
            .map_err(|error| save::refused(error, self.base_version))?;

        // A pending slug takes effect before the live version is written; a clash with a sibling
        // that took the slug first fails the publish.
        let changes = match summary.slug.as_deref() {
            Some(current) if current != draft.slug => {
                tree::apply_slug_at(cx.tx(), leaf, &site, &draft.slug, now).await?
            }
            _ => Vec::new(),
        };
        let recorded = record_publish(cx, &summary, &changes).await?;
        let redirects_created = recorded.count();
        cx.tx()
            .publish(leaf, &site, PublishFrom::Draft, stamp.clone())
            .await?;
        // The leaf is live now, so a pending scheduled publish goes with its snapshot; a pending
        // scheduled unpublish stays.
        let pending = store::read(cx.tx(), leaf, &site).await?;
        let superseded_schedule = pending
            .as_ref()
            .is_some_and(|schedule| schedule.publish_at.is_some());
        if superseded_schedule || summary.has_scheduled {
            cx.tx().clear_scheduled(leaf, &site).await?;
        }
        if superseded_schedule {
            store::clear(cx.tx(), leaf, &site, Time::Publish).await?;
        }
        let revision = revision::record(
            cx.tx(),
            leaf,
            &site,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Published,
                detail: json!({}),
                stamp: &stamp,
                autosave_run: None,
                before: Pointers::default(),
            },
        )
        .await?
        .number;
        cx.tx()
            .set_revision_pointer(leaf, &site, DocKind::Live, Some(revision))
            .await?;
        let after = head(cx.tx(), leaf, &site).await?;

        let meta = EventMeta::new(Self::META.name, cx.principal(), now);
        let mut events: Vec<Box<dyn ContentEvent>> = vec![Box::new(LeafPublished {
            meta: meta.clone(),
            leaf,
            site: site.clone(),
            revision,
            redirects_created,
            scheduled: false,
            scheduled_for: None,
        })];
        events.extend(recorded.events(&meta));
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site.clone()),
            site_group: Some(summary.site_group.clone()),
            details: json!({
                "revision": revision,
                "previous_live_revision": summary.has_live.then_some(summary.live_revision).flatten(),
                "redirects_created": redirects_created,
                "superseded_schedule": superseded_schedule,
            }),
        };
        let output = LeafPublishState {
            leaf,
            site,
            version: self.base_version,
            revision,
            status: after.status,
            path: after.path.unwrap_or_default(),
            published_at: Some(now),
            redirects_created,
        };
        Ok(Outcome::changed(output, audit, events))
    }
}

/// Removes the live version of a leaf on one site; the working draft stays as it is. A slug that
/// waits in the working draft takes effect. The unpublish appends a revision `unpublished` that the
/// working draft points to; the version does not change. A pending scheduled unpublish is removed;
/// a pending scheduled publish stays. The leaf's descendants keep their live versions.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnpublishLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The site whose live version is removed.
    pub site: Handle,
    /// The working draft's version the unpublish is based on, as `leaf_get` returned it.
    pub base_version: Version,
}

impl Action for UnpublishLeaf {
    type Output = LeafPublishState;
    const META: ActionMeta = ActionMeta {
        name: "UnpublishLeaf",
        wire_name: "leaf_unpublish",
        audit_code: "unpublished",
        event: "LeafUnpublished",
        title: "Unpublish a leaf",
        description: "Removes the live version of a leaf on one site, so the site no longer \
                      shows it; the working draft stays. Pass the version that leaf_get returned \
                      as base_version; a stale version is refused.",
        needs: PUBLISH,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: true,
    };

    /// An unknown site, an unknown leaf or a leaf outside the site's group is `NotFound`; the
    /// principal needs `publish` on the leaf and site.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = authorized(cx, self.leaf, &self.site).await?;
        cx.carry(target);
        Ok(())
    }

    /// In order: the leaf is not in the trash, it is enabled on the site, `base_version` is the
    /// working draft's version, and the localization has a live version.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = carried_or_read(cx, self.leaf, &self.site).await?;
        let checked = checked(cx.tx(), target, self.leaf, &self.site, self.base_version).await?;
        if !checked.0.has_live {
            return Err(Error::conflict(
                "not_published",
                json!({}),
                format!("The leaf has no live version on {}.", self.site),
            ));
        }
        cx.carry(checked);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafPublishState>, Error> {
        let (summary, draft) = match cx.carried::<(LeafSummary, Document)>() {
            Some(checked) => checked,
            None => {
                let target = save::draft_of(cx, self.leaf, &self.site).await?;
                checked(cx.tx(), target, self.leaf, &self.site, self.base_version).await?
            }
        };
        let leaf = self.leaf;
        let site = self.site.into_string();
        let stamp = save::stamp(cx).await?;
        let now = cx.now();
        cx.tx()
            .check_version(leaf, &site, self.base_version)
            .await
            .map_err(|error| save::refused(error, self.base_version))?;

        cx.tx().unpublish(leaf, &site, stamp.clone()).await?;
        // A pending slug takes effect once the live version is gone; the leaf itself answers no
        // path any more, so only its descendants' paths count.
        let changes = match summary.slug.as_deref() {
            Some(current) if current != draft.slug => {
                tree::apply_slug_at(cx.tx(), leaf, &site, &draft.slug, now).await?
            }
            _ => Vec::new(),
        };
        let recorded = record_descendants(cx, leaf, &changes).await?;
        let redirects_created = recorded.count();
        store::clear(cx.tx(), leaf, &site, Time::Unpublish).await?;
        let revision = revision::record(
            cx.tx(),
            leaf,
            &site,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Unpublished,
                detail: json!({}),
                stamp: &stamp,
                autosave_run: None,
                before: Pointers::default(),
            },
        )
        .await?
        .number;
        let after = head(cx.tx(), leaf, &site).await?;

        let meta = EventMeta::new(Self::META.name, cx.principal(), now);
        let mut events: Vec<Box<dyn ContentEvent>> = vec![Box::new(LeafUnpublished {
            meta: meta.clone(),
            leaf,
            site: site.clone(),
            revision,
            scheduled: false,
            scheduled_for: None,
        })];
        events.extend(recorded.events(&meta));
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site.clone()),
            site_group: Some(summary.site_group.clone()),
            details: json!({
                "revision": revision,
                "redirects_created": redirects_created,
            }),
        };
        let output = LeafPublishState {
            leaf,
            site,
            version: self.base_version,
            revision,
            status: after.status,
            path: after.path.unwrap_or_default(),
            published_at: None,
            redirects_created,
        };
        Ok(Outcome::changed(output, audit, events))
    }
}

/// What the four publishing actions need to be listed: `publish` somewhere.
pub(super) const PUBLISH: &[Permission] = &[Permission::Leaf(LeafAction::Publish)];

/// The localization a publishing action targets, after the principal's `publish` on it is
/// checked.
///
/// # Errors
///
/// `NotFound` for an unknown site, leaf or a leaf outside the site's group; `PermissionDenied`
/// with the permission `publish` and the site.
pub(super) async fn authorized(
    cx: &mut ActionCx<'_>,
    leaf: LeafId,
    site: &Handle,
) -> Result<Draft, Error> {
    let target = save::draft_of(cx, leaf, site).await?;
    cx.access()
        .leaf(cx.principal(), LeafAction::Publish, leaf, site)
        .await?;
    Ok(target)
}

/// The target that `authorize` carried, or read again.
pub(super) async fn carried_or_read(
    cx: &mut ActionCx<'_>,
    leaf: LeafId,
    site: &Handle,
) -> Result<Draft, Error> {
    match cx.carried::<Draft>() {
        Some(target) => Ok(target),
        None => save::draft_of(cx, leaf, site).await,
    }
}

/// The state checks of a publishing action, in order: not in the trash, enabled on the site, and
/// `base` is the working draft's version. Returns the localization and its working draft.
///
/// # Errors
///
/// `Trashed`, `Conflict` with reason `not_enabled`, `StaleVersion`; `Internal` for an enabled
/// localization without a working draft.
pub(super) async fn checked(
    tx: &mut Tx,
    target: Draft,
    leaf: LeafId,
    site: &str,
    base: Version,
) -> Result<(LeafSummary, Document), Error> {
    let Draft { summary, document } = target;
    save::check_state(tx, &summary, leaf, site, base).await?;
    let Some(document) = document else {
        return Err(Error::new(
            ErrorKind::Internal,
            format!("the enabled localization of {leaf} on {site} has no working draft"),
            ErrorData::None,
        ));
    };
    Ok((summary, document))
}

/// The problems that block a publish of a stored document of a leaf on `site`: every problem of
/// both validation tiers in document order, with the document's references looked up inside the
/// transaction, followed by its missing items.
///
/// # Errors
///
/// `InvalidInput` (`unknown_content_type`) for a content type the schema description does not
/// know; the storage errors of the reads.
pub(crate) async fn publish_problems(
    tx: &mut Tx,
    content_type: &str,
    site: &str,
    fields: &Fields,
) -> Result<Vec<Problem>, Error> {
    let shared = tx.shared();
    let schema = &shared.schema;
    let references = schema
        .references(content_type, fields)
        .map_err(|_| unknown_content_type(content_type))?;
    let known = KnownTargets::load(&*tx, site, &references).await?;
    let known = tx
        .scope(async |tx| known.with_assets(&tx.framework(), &references).await)
        .await?;
    let mut problems = schema
        .problems(content_type, fields, &known)
        .map_err(|_| unknown_content_type(content_type))?;
    problems.extend(missing_items(tx, &references).await?);
    Ok(problems)
}

/// The missing items of a document's references, in the order of the references: a target leaf
/// that does not exist or is in the trash, or a target asset that does not exist or is in the
/// trash, is a problem of the publish tier with the reference's field path and the key
/// `validation.missingItem`. The lookups are batched.
///
/// # Errors
///
/// The storage errors of the reads.
async fn missing_items(
    tx: &mut Tx,
    references: &[crate::schema::Reference],
) -> Result<Vec<Problem>, Error> {
    let mut leaves: Vec<LeafId> = Vec::new();
    let mut assets: Vec<crate::id::AssetId> = Vec::new();
    for reference in references {
        match reference.target {
            RefTarget::Leaf(leaf) if !leaves.contains(&leaf) => leaves.push(leaf),
            RefTarget::Asset(asset) if !assets.contains(&asset) => assets.push(asset),
            _ => {}
        }
    }
    let in_tree: std::collections::HashSet<LeafId> =
        crate::storage::tree_groups(&mut tx.exec(), &leaves)
            .await?
            .into_iter()
            .map(|(leaf, _)| leaf)
            .collect();
    let in_library: std::collections::HashSet<crate::id::AssetId> = tx
        .scope(async |tx| crate::asset::states_in(&tx.framework(), &assets).await)
        .await?
        .into_iter()
        .filter(|(_, state)| !state.in_trash)
        .map(|(asset, _)| asset)
        .collect();
    Ok(references
        .iter()
        .filter(|reference| match reference.target {
            RefTarget::Leaf(leaf) => !in_tree.contains(&leaf),
            RefTarget::Asset(asset) => !in_library.contains(&asset),
        })
        .map(|reference| {
            Problem::new(
                reference.field.clone(),
                "validation.missingItem",
                crate::schema::Tier::Publish,
            )
        })
        .collect())
}

/// Records the automatic redirects of a publish of a leaf on its site: one change for the leaf,
/// from the path it answered before (none without a live version) to the path it answers now, and
/// one per descendant that answers its path when a slug took effect. `before` is the localization
/// before the action, `changes` the path changes of the slug.
///
/// # Errors
///
/// The storage and database errors of the reads and writes.
pub(crate) async fn record_publish(
    cx: &mut ActionCx<'_>,
    before: &LeafSummary,
    changes: &[PathChange],
) -> Result<Recorded, Error> {
    let mut list: Vec<RedirectChange> = redirects::published(cx.schema(), before, changes)
        .into_iter()
        .collect();
    list.extend(redirects::descendants(cx.tx(), before.id, changes).await?);
    let now = cx.now();
    redirects::record_at(cx.tx(), &list, now).await
}

/// Records the automatic redirects of a slug of `leaf` that took effect while the leaf itself
/// answers no path: one per descendant that answers its path on the site.
///
/// # Errors
///
/// The storage and database errors of the reads and writes.
pub(crate) async fn record_descendants(
    cx: &mut ActionCx<'_>,
    leaf: LeafId,
    changes: &[PathChange],
) -> Result<Recorded, Error> {
    let list = redirects::descendants(cx.tx(), leaf, changes).await?;
    let now = cx.now();
    redirects::record_at(cx.tx(), &list, now).await
}

/// The localization of `leaf` on `site` as the transaction sees it now.
///
/// # Errors
///
/// `Internal` when the localization has no row; the storage errors of the read.
pub(super) async fn head(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<LeafSummary, Error> {
    tx.head(leaf, site).await?.ok_or_else(|| {
        Error::new(
            ErrorKind::Internal,
            format!("the leaf {leaf} has no row on {site}"),
            ErrorData::None,
        )
    })
}

/// The audit target of a leaf: its working draft's title on the site.
pub(super) fn target_of(leaf: LeafId, summary: &LeafSummary) -> AuditTargetDraft {
    AuditTargetDraft {
        kind: TargetKind::Leaf,
        id: Some(leaf.as_uuid()),
        label: summary.title.clone(),
    }
}
