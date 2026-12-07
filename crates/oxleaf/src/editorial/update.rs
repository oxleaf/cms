//! `UpdateLeaf`: a save of the working draft of a leaf on one site.

use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::lifecycle;
use super::save::{self, LeafSaved};
use crate::action::events::LeafUpdated;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, Error, ErrorData, ErrorKind, EventMeta, Handle,
    Outcome, Permission,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::LeafAction;
use crate::id::LeafId;
use crate::schema::{Applied, Fields, SchemaDescription};
use crate::site::shared::{WriteContext, changed_shared_paths, sync_shared};
use crate::site::tree;
use crate::storage::{
    Document, DraftWrite, LeafSummary, StorageError, StorageRead as _, Variant, Version,
};

/// Saves the working draft of a leaf on one site: the fields that `fields` names replace their
/// values and every other field keeps its stored value; `slug` changes the draft slug. The save
/// grows the version by 1 and appends a revision `updated`, also when the values equal the stored
/// ones.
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
    /// The autosave run of the preview this save belongs to.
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
        let target = self.target(cx).await?;
        let changes_shared = self.changes_shared(cx.schema(), &target);
        cx.access()
            .update(cx.principal(), self.leaf, &self.site, changes_shared)
            .await?;
        cx.carry(target);
        Ok(())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = match cx.carried::<Target>() {
            Some(target) => target,
            None => self.target(cx).await?,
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
            slug,
        } = match cx.carried::<Checked>() {
            Some(checked) => checked,
            None => {
                let target = self.target(cx).await?;
                self.checked(cx, target).await?
            }
        };
        let leaf = self.leaf;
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
            .map_err(|error| refused(error, self.base_version))?;
        if !summary.has_live && summary.slug.as_deref() != Some(draft_slug.as_str()) {
            let now = cx.now();
            tree::apply_slug_at(cx.tx(), leaf, &site, &draft_slug, now).await?;
        }
        let revision = save::record_revision(
            cx.tx(),
            leaf,
            &site,
            "updated",
            json!({}),
            &stamp,
            self.autosave_run,
        )
        .await?;
        let synced_sites = match &applied {
            Some(applied) => {
                let principal = cx.principal().clone();
                let write = WriteContext {
                    principal: &principal,
                    autosave_run: self.autosave_run,
                };
                sync_shared(
                    cx.tx(),
                    leaf,
                    &site,
                    &stored.fields,
                    &applied.document,
                    &write,
                )
                .await?
            }
            None => Vec::new(),
        };
        let saved = cx.tx().head(leaf, &site).await?.ok_or_else(|| {
            Error::new(
                ErrorKind::Internal,
                format!("the saved leaf {leaf} has no row on {site}"),
                ErrorData::None,
            )
        })?;

        let event = LeafUpdated {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            leaf,
            site: site.clone(),
            version,
            revision,
            autosave: self.autosave_run.is_some(),
            synced_sites: synced_sites.clone(),
        };
        let changed_fields = applied.map(|applied| applied.changed).unwrap_or_default();
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(leaf.as_uuid()),
                label: saved.title.clone(),
            }),
            site: Some(site.clone()),
            site_group: Some(summary.site_group.clone()),
            details: json!({
                "changed_fields": changed_fields,
                "slug_changed": draft_slug != stored.slug,
                "revision": revision,
                "previous_revision": summary.draft_revision,
                "synced_sites": synced_sites,
            }),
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
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

/// The localization the save targets, as `authorize` read it.
struct Target {
    summary: LeafSummary,
    /// The working draft's document; `None` for a localization without one. For a leaf in the
    /// trash, the document of the revision its working draft points to, which holds the same
    /// content.
    document: Option<Document>,
}

/// What `validate` found valid, for `execute`.
struct Checked {
    summary: LeafSummary,
    /// The working draft before the save.
    stored: Document,
    /// The document with the named fields applied; `None` when the input names no fields.
    applied: Option<Applied>,
    /// The normalized slug; `None` when the input gives none.
    slug: Option<String>,
}

impl UpdateLeaf {
    /// The localization of the leaf on the site, in the tree or in the trash.
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown site (`site`), and for a leaf that does not exist or is not in the
    /// site's group (`leaf`); the storage errors of the reads.
    async fn target(&self, cx: &mut ActionCx<'_>) -> Result<Target, Error> {
        if cx.sites().site(&self.site).is_none() {
            return Err(Error::not_found("site", self.site.as_str()));
        }
        if let Some(stored) = cx.tx().load(self.leaf, &self.site, Variant::Draft).await? {
            return Ok(Target {
                summary: stored.summary,
                document: Some(stored.document),
            });
        }
        let Some(summary) = cx
            .tx()
            .localizations(self.leaf)
            .await?
            .into_iter()
            .find(|row| row.site == self.site.as_str())
        else {
            return Err(Error::not_found("leaf", self.leaf.to_string()));
        };
        let document = match (summary.trashed_in, summary.draft_revision) {
            (Some(_), Some(number)) => cx
                .tx()
                .revision(self.leaf, &self.site, number)
                .await?
                .map(|revision| revision.document),
            _ => None,
        };
        Ok(Target { summary, document })
    }

    /// Whether the save changes a shared value: a shared field named in `fields` whose value
    /// differs from the stored one. Without a stored document every named shared field counts.
    fn changes_shared(&self, schema: &SchemaDescription, target: &Target) -> bool {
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
    async fn checked(&self, cx: &mut ActionCx<'_>, target: Target) -> Result<Checked, Error> {
        let Target { summary, document } = target;
        if let Some(item) = summary.trashed_in {
            return Err(Error::from(StorageError::Trashed {
                leaf: self.leaf,
                item,
            }));
        }
        if !lifecycle::enabled(&summary) {
            return Err(Error::conflict(
                "not_enabled",
                json!({ "site": self.site.as_str() }),
                format!("The leaf is not enabled on {}.", self.site),
            ));
        }
        if summary.version != Some(self.base_version) {
            return Err(stale(&summary, self.base_version));
        }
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

        let content = match &self.fields {
            Some(input) => Some(
                save::save_tier(
                    cx.tx(),
                    &summary.content_type,
                    &self.site,
                    Some(&stored.fields),
                    input,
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

/// The `StaleVersion` error of a save based on `base`: the current version, the last writer and
/// the time of that write, with the message an agent reads to retry.
fn stale(summary: &LeafSummary, base: Version) -> Error {
    match (
        summary.version,
        summary.draft_actor,
        summary.draft_updated_at,
    ) {
        (Some(current), Some(actor), Some(at)) => stale_version(
            current,
            crate::storage::actor_ref(actor, &summary.draft_actor_names),
            at,
            base,
        ),
        _ => Error::new(
            ErrorKind::Internal,
            format!(
                "the working draft of {} on {} has no version or stamp",
                summary.id, summary.site
            ),
            ErrorData::None,
        ),
    }
}

fn stale_version(
    current: Version,
    actor: crate::audit::ActorRef,
    at: laravel::time::Timestamp,
    base: Version,
) -> Error {
    Error::new(
        ErrorKind::StaleVersion,
        format!(
            "The working draft is at version {current}, not {base}. Read the leaf again and \
             retry with base_version {current}."
        ),
        ErrorData::StaleVersion {
            current_version: current,
            actor,
            at,
        },
    )
}

/// A storage error of the checked write: another writer that came first is `StaleVersion` with the
/// message of a stale save; any other error as storage reports it.
fn refused(error: StorageError, base: Version) -> Error {
    match error {
        StorageError::Stale {
            current,
            actor,
            names,
            at,
        } => stale_version(current, crate::storage::actor_ref(actor, &names), at, base),
        error => Error::from(error),
    }
}
