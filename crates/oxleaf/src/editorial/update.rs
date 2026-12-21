//! `UpdateLeaf`: a save of the working draft of a leaf on one site.

use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::RevisionEvent;
use super::publish::record_descendants;
use super::revision::{self, Pointers, Record};
use super::save::{self, Draft, LeafSaved};
use crate::action::events::LeafUpdated;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, ContentEvent, Error, ErrorData, ErrorKind, EventMeta,
    Handle, Outcome, Permission,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::LeafAction;
use crate::delivery::redirects::Recorded;
use crate::id::{LeafId, RevisionId};
use crate::schema::{Applied, Fields, SchemaDescription};
use crate::site::follow::{SyncOutcome, sync_sites};
use crate::site::shared::{WriteContext, changed_shared_paths};
use crate::site::tree;
use crate::storage::{Document, DraftWrite, LeafSummary, StorageRead as _, Version};

/// Saves the working draft of a leaf on one site: the fields that `fields` names replace their
/// values and every other field keeps its stored value; `slug` changes the draft slug. The save
/// grows the version by 1 and appends a revision `updated`, also when the values equal the stored
/// ones. A save of an autosave run updates the run's revision instead while the working draft
/// still points to it, the same actor wrote it and neither the live version nor the scheduled
/// snapshot holds it; such a save writes no audit entry.
///
/// A slug saved on a localization without a live version becomes the current slug at once; with a
/// live version it waits in the working draft until that draft goes live or the live version is
/// removed. A changed shared field is written into the working draft of every other site of the
/// group that has one.
#[derive(Clone, Debug, PartialEq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The site whose working draft is saved.
    pub site: Handle,
    /// The working draft's version the save is based on, as `leaf_get` returned it.
    pub base_version: Version,
    /// Field handle to stored value. The fields of each content type are in schema_describe.
    #[serde(default)]
    pub fields: Option<Map<String, Value>>,
    /// The slug on `site`, normalized before it is checked.
    #[serde(default)]
    pub slug: Option<String>,
    /// The autosave run of the preview this save belongs to: the saves of one run by one actor
    /// share one revision.
    #[serde(default)]
    pub autosave_run: Option<Uuid>,
}

impl Action for UpdateLeaf {
    type Output = LeafSaved;
    const META: ActionMeta = ActionMeta {
        name: "UpdateLeaf",
        wire_name: "leaf_update",
        audit_code: "updated",
        event: "LeafUpdated",
        title: "Update a leaf",
        description: "Saves the working draft of a leaf on one site: the fields it names replace \
                      their values and the others stay, and a slug may change. Pass the version \
                      that leaf_get returned as base_version; a stale version is refused.",
        needs: &[
            Permission::Leaf(LeafAction::Edit),
            Permission::Leaf(LeafAction::Translate),
        ],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// An input without `fields` and `slug` is `InvalidInput`. Then: an unknown site, an unknown
    /// leaf or a leaf outside the site's group is `NotFound`; the principal needs `edit` on the
    /// leaf and site, or `translate` when the save changes no shared value.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if self.fields.is_none() && self.slug.is_none() {
            return Err(nothing_to_save());
        }
        let target = save::locked_draft_of(cx, self.leaf, &self.site).await?;
        let changes_shared = self.changes_shared(cx.schema(), &target);
        cx.access()
            .update(cx.principal(), self.leaf, &self.site, changes_shared)
            .await?;
        cx.carry(target);
        Ok(())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = match cx.carried::<Draft>() {
            Some(target) => target,
            None => save::draft_of(cx, self.leaf, &self.site).await?,
        };
        let checked = self.checked(cx, target).await?;
        cx.carry(checked);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafSaved>, Error> {
        let Checked {
            summary,
            stored,
            applied,
            posters,
            slug,
        } = match cx.carried::<Checked>() {
            Some(checked) => checked,
            None => {
                let target = save::draft_of(cx, self.leaf, &self.site).await?;
                self.checked(cx, target).await?
            }
        };
        let leaf = self.leaf;
        posters.dispatch_after_commit(cx, leaf, &self.site).await?;
        let site = self.site.into_string();
        let stamp = save::stamp(cx).await?;
        let fields = applied
            .as_ref()
            .map_or_else(|| stored.fields.clone(), |applied| applied.document.clone());
        let draft_slug = slug.unwrap_or_else(|| stored.slug.clone());

        let version = cx
            .tx()
            .write_draft(
                leaf,
                &site,
                DraftWrite {
                    expected: Some(self.base_version),
                    document: Document {
                        slug: draft_slug.clone(),
                        fields,
                    },
                    stamp: stamp.clone(),
                },
            )
            .await
            .map_err(|error| save::refused(error, self.base_version))?;
        // A slug saved on a localization without a live version takes effect at once; the leaf
        // answers no path, so only its descendants' public paths become redirects.
        let redirects = if !summary.has_live && summary.slug.as_deref() != Some(draft_slug.as_str())
        {
            let now = cx.now();
            let changes = tree::apply_slug_at(cx.tx(), leaf, &site, &draft_slug, now).await?;
            record_descendants(cx, leaf, &changes).await?
        } else {
            Recorded::default()
        };
        let recorded = revision::record(
            cx.tx(),
            leaf,
            &site,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Updated,
                detail: json!({}),
                stamp: &stamp,
                autosave_run: self.autosave_run,
                before: Pointers::of(&summary),
            },
        )
        .await?;
        let revision = recorded.number;
        let SyncOutcome {
            synced_sites,
            skipped,
        } = match &applied {
            Some(applied) => {
                let principal = cx.principal().clone();
                let write = WriteContext {
                    principal: &principal,
                    autosave_run: self.autosave_run,
                };
                sync_sites(
                    cx.tx(),
                    leaf,
                    &site,
                    &stored.fields,
                    &applied.document,
                    &write,
                )
                .await?
            }
            None => SyncOutcome::default(),
        };
        let saved = cx.tx().head(leaf, &site).await?.ok_or_else(|| {
            Error::new(
                ErrorKind::Internal,
                format!("the saved leaf {leaf} has no row on {site}"),
                ErrorData::None,
            )
        })?;

        let meta = EventMeta::new(Self::META.name, cx.principal(), cx.now());
        let event = LeafUpdated {
            meta: meta.clone(),
            leaf,
            site: site.clone(),
            version,
            revision,
            autosave: self.autosave_run.is_some(),
            synced_sites: synced_sites.clone(),
        };
        let changed_fields = applied.map(|applied| applied.changed).unwrap_or_default();
        let mut details = json!({
            "changed_fields": changed_fields,
            "slug_changed": draft_slug != stored.slug,
            "revision": revision,
            "previous_revision": summary.draft_revision,
            "synced_sites": synced_sites,
        });
        if let Some(handles) = save::skipped_handles(&skipped) {
            details["sync_skipped"] = json!(handles);
        }
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(leaf.as_uuid()),
                label: saved.title.clone(),
            }),
            site: Some(site.clone()),
            site_group: Some(summary.site_group.clone()),
            details,
        };
        let output = LeafSaved {
            leaf,
            site,
            version,
            revision,
            status: saved.status,
            slug: draft_slug,
            path: saved.path.unwrap_or_default(),
            synced_sites,
            sync_skipped: skipped,
        };
        let mut events: Vec<Box<dyn ContentEvent>> = vec![Box::new(event)];
        events.extend(redirects.events(&meta));
        let mut outcome = Outcome::changed(output, audit, events);
        outcome.audit_entry = !recorded.coalesced;
        Ok(outcome)
    }
}

/// What `validate` found valid, for `execute`.
struct Checked {
    summary: LeafSummary,
    /// The working draft before the save.
    stored: Document,
    /// The document with the named fields applied; `None` when the input names no fields.
    applied: Option<Applied>,
    posters: crate::embed::Posters,
    /// The normalized slug; `None` when the input gives none.
    slug: Option<String>,
}

impl UpdateLeaf {
    /// Whether the save changes a shared value: a shared field named in `fields` whose value
    /// differs from the stored one. Without a stored document every named shared field counts.
    fn changes_shared(&self, schema: &SchemaDescription, target: &Draft) -> bool {
        let Some(input) = &self.fields else {
            return false;
        };
        let content_type = &target.summary.content_type;
        match &target.document {
            Some(document) => {
                let mut after: Fields = document.fields.clone();
                for (key, value) in input {
                    after.insert(key.clone(), value.clone());
                }
                !changed_shared_paths(schema, content_type, &document.fields, &after).is_empty()
            }
            None => schema.shared_keys(content_type).iter().any(|key| {
                key.key
                    .split('.')
                    .next()
                    .is_some_and(|top| input.contains_key(top))
            }),
        }
    }

    /// The checks of `validate`, in order: the leaf is not in the trash, it is enabled on the site,
    /// `base_version` is the working draft's version, the save tier of `fields` applied to the
    /// stored working draft, then the slug. A slug that fails is reported together with the
    /// problems of the content, after them.
    async fn checked(&self, cx: &mut ActionCx<'_>, target: Draft) -> Result<Checked, Error> {
        let Draft { summary, document } = target;
        save::check_state(cx.tx(), &summary, self.leaf, &self.site, self.base_version).await?;
        let Some(stored) = document else {
            return Err(Error::new(
                ErrorKind::Internal,
                format!(
                    "the enabled localization of {} on {} has no working draft",
                    self.leaf, self.site
                ),
                ErrorData::None,
            ));
        };

        let mut posters = crate::embed::Posters::default();
        let content = match &self.fields {
            Some(input) => Some(
                save::save_tier(
                    cx.tx(),
                    &summary.content_type,
                    &self.site,
                    Some(&stored.fields),
                    input,
                    Some(&mut posters),
                )
                .await?,
            ),
            None => None,
        };
        let slug = match &self.slug {
            Some(slug) => Some(tree::check_slug(cx.tx(), self.leaf, &self.site, slug).await),
            None => None,
        };
        let mut problems = Vec::new();
        let applied = match content {
            Some(Ok(applied)) => Some(applied),
            Some(Err(found)) => {
                problems = found;
                None
            }
            None => None,
        };
        let slug = match slug {
            Some(Ok(slug)) => Some(slug),
            Some(Err(Error {
                data: ErrorData::ValidationFailed { problems: found },
                ..
            })) => {
                problems.extend(found);
                None
            }
            Some(Err(error)) => return Err(error),
            None => None,
        };
        if !problems.is_empty() {
            return Err(Error::validation_failed(problems));
        }
        Ok(Checked {
            summary,
            stored,
            applied,
            posters,
            slug,
        })
    }
}

/// The answer to an input that names neither `fields` nor `slug`.
fn nothing_to_save() -> Error {
    let mut error = Error::invalid_input(
        "",
        "missing",
        "leaf_update needs the input field `fields` or `slug`.",
    );
    error.message = "Missing field in the input: give fields or slug.".to_owned();
    error
}
