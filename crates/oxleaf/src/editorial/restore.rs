//! `RestoreRevision`: the fields of an earlier revision become the working draft's again.

use serde::Deserialize;
use serde_json::json;

use super::RevisionEvent;
use super::revision::{self, Pointers, Record};
use super::save::{self, Draft, LeafSaved};
use crate::action::events::RevisionRestored;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, Error, ErrorData, ErrorKind, EventMeta, Handle,
    Outcome, Permission,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::LeafAction;
use crate::id::{LeafId, RevisionId};
use crate::schema::Fields;
use crate::site::follow::{SyncOutcome, sync_sites};
use crate::site::shared::WriteContext;
use crate::storage::{Document, DraftWrite, LeafSummary, Revision, StorageRead as _, Version};

/// Makes the working draft of a leaf on one site hold the fields of one of its revisions again.
/// The working draft keeps its slug, and nothing is published: the status follows from the stored
/// documents, so it is `published` again when the restored draft equals the live version.
///
/// The restore grows the version by 1 and appends a revision `restored` that names the revision it
/// came from, also when the working draft already holds that revision. A shared field whose value
/// the restore changes is written into the working draft of every other site of the group that has
/// one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreRevision {
    /// The leaf.
    pub leaf: LeafId,
    /// The site whose working draft is restored.
    pub site: Handle,
    /// The working draft's version the restore is based on, as `leaf_get` returned it.
    pub base_version: Version,
    /// The number of the revision whose fields the working draft takes, as `revision_list`
    /// returned it; from 1.
    #[schemars(range(min = 1))]
    pub revision: u32,
}

impl Action for RestoreRevision {
    type Output = LeafSaved;
    const META: ActionMeta = ActionMeta {
        name: "RestoreRevision",
        wire_name: "revision_restore",
        audit_code: "restored",
        event: "RevisionRestored",
        title: "Restore a revision",
        description: "Makes the fields of an earlier revision of a leaf on one site the working \
                      draft's again; the slug stays and nothing is published. Pass the version \
                      that leaf_get returned as base_version; a stale version is refused.",
        needs: &[Permission::Leaf(LeafAction::Edit)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// Revision number 0 is `InvalidInput`. Then: an unknown site, an unknown leaf or a leaf
    /// outside the site's group is `NotFound`; the principal needs `edit` on the leaf and site
    /// (`translate` is not enough: a restore also restores shared fields); and a revision number
    /// the localization does not have is `NotFound`.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if self.revision == 0 {
            return Err(Error::invalid_input(
                "/revision",
                "range",
                "Revisions are numbered from 1.",
            ));
        }
        let target = save::locked_draft_of(cx, self.leaf, &self.site).await?;
        cx.access()
            .leaf(cx.principal(), LeafAction::Edit, self.leaf, &self.site)
            .await?;
        let revision = self.revision_of(cx).await?;
        cx.carry(Found { target, revision });
        Ok(())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let found = match cx.carried::<Found>() {
            Some(found) => found,
            None => self.found(cx).await?,
        };
        let checked = self.checked(cx, found).await?;
        cx.carry(checked);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafSaved>, Error> {
        let Checked {
            summary,
            stored,
            fields,
        } = match cx.carried::<Checked>() {
            Some(checked) => checked,
            None => {
                let found = self.found(cx).await?;
                self.checked(cx, found).await?
            }
        };
        let leaf = self.leaf;
        let site = self.site.into_string();
        let stamp = save::stamp(cx).await?;

        let version = cx
            .tx()
            .write_draft(
                leaf,
                &site,
                DraftWrite {
                    expected: Some(self.base_version),
                    document: Document {
                        slug: stored.slug.clone(),
                        fields: fields.clone(),
                    },
                    stamp: stamp.clone(),
                },
            )
            .await
            .map_err(|error| save::refused(error, self.base_version))?;
        let revision = revision::record(
            cx.tx(),
            leaf,
            &site,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Restored,
                detail: json!({ "from_revision": self.revision }),
                stamp: &stamp,
                autosave_run: None,
                before: Pointers::of(&summary),
            },
        )
        .await?
        .number;
        let principal = cx.principal().clone();
        let write = WriteContext {
            principal: &principal,
            autosave_run: None,
        };
        let SyncOutcome {
            synced_sites,
            skipped,
        } = sync_sites(cx.tx(), leaf, &site, &stored.fields, &fields, &write).await?;
        let saved = cx.tx().head(leaf, &site).await?.ok_or_else(|| {
            Error::new(
                ErrorKind::Internal,
                format!("the restored leaf {leaf} has no row on {site}"),
                ErrorData::None,
            )
        })?;

        let event = RevisionRestored {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            leaf,
            site: site.clone(),
            from_revision: self.revision,
            revision,
            synced_sites: synced_sites.clone(),
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(leaf.as_uuid()),
                label: saved.title.clone(),
            }),
            site: Some(site.clone()),
            site_group: Some(summary.site_group.clone()),
            details: {
                let mut details = json!({
                    "from_revision": self.revision,
                    "revision": revision,
                    "previous_revision": summary.draft_revision,
                    "synced_sites": synced_sites,
                });
                if let Some(handles) = save::skipped_handles(&skipped) {
                    details["sync_skipped"] = json!(handles);
                }
                details
            },
        };
        let output = LeafSaved {
            leaf,
            site,
            version,
            revision,
            status: saved.status,
            slug: stored.slug,
            path: saved.path.unwrap_or_default(),
            synced_sites,
            sync_skipped: skipped,
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

/// The localization and the revision that `authorize` found.
struct Found {
    target: Draft,
    revision: Revision,
}

/// What `validate` found valid, for `execute`.
struct Checked {
    summary: LeafSummary,
    /// The working draft before the restore.
    stored: Document,
    /// The revision's fields: the working draft's fields after the restore.
    fields: Fields,
}

impl RestoreRevision {
    /// The localization and the revision, as `authorize` reads them, without the permission.
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown site, leaf or revision number; the storage errors of the reads.
    async fn found(&self, cx: &mut ActionCx<'_>) -> Result<Found, Error> {
        let target = save::draft_of(cx, self.leaf, &self.site).await?;
        let revision = self.revision_of(cx).await?;
        Ok(Found { target, revision })
    }

    /// The revision the input names, with its document.
    ///
    /// # Errors
    ///
    /// `NotFound` with the resource `revision` for a number the localization does not have; the
    /// storage errors of the read.
    async fn revision_of(&self, cx: &mut ActionCx<'_>) -> Result<Revision, Error> {
        cx.tx()
            .revision(self.leaf, &self.site, self.revision)
            .await?
            .ok_or_else(|| Error::not_found("revision", self.revision.to_string()))
    }

    /// The checks of `validate`, in order: the leaf is not in the trash, it is enabled on the site,
    /// `base_version` is the working draft's version, and the revision's fields pass the save tier
    /// as the document that is written.
    ///
    /// The save tier runs over the revision's own document with its fields of the content type as
    /// input, so a stored key that the schema no longer knows stays and is not refused, and a field
    /// the revision lacks is not a problem. What is written is the revision's fields as stored, so
    /// the restored working draft is equal to the revision's document.
    async fn checked(&self, cx: &mut ActionCx<'_>, found: Found) -> Result<Checked, Error> {
        let Found { target, revision } = found;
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

        let fields = revision.document.fields;
        let known: Fields = match cx.schema().content_type(&summary.content_type) {
            Some(def) => fields
                .iter()
                .filter(|(key, _)| def.fields.iter().any(|field| field.handle == **key))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            None => Fields::new(),
        };
        let content = save::save_tier(
            cx.tx(),
            &summary.content_type,
            &self.site,
            Some(&fields),
            &known,
        )
        .await?;
        if let Err(problems) = content {
            return Err(Error::validation_failed(problems));
        }
        Ok(Checked {
            summary,
            stored,
            fields,
        })
    }
}
