//! `TranslateLeaf`: copying content from one site's document of a leaf into another site's working
//! draft of the same leaf, with blocks and list items aligned by `_uid`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::RevisionEvent;
use super::publish::{head, target_of};
use super::revision::{self, Pointers, Record};
use super::save::{self, Draft};
use crate::action::events;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, Error, ErrorData, ErrorKind, EventMeta, Handle,
    Outcome, Permission,
};
use crate::auth::LeafAction;
use crate::id::{LeafId, RevisionId};
use crate::schema::Fields;
use crate::site::follow::{SkippedSite, SyncOutcome, sync_sites};
use crate::site::shared::WriteContext;
use crate::site::translate::{self, MergeCounts, TranslateMode};
use crate::site::tree::unknown_content_type;
use crate::storage::{Document, DraftWrite, LeafSummary, StorageRead as _, Variant, Version};

/// What `TranslateLeaf` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafTranslated {
    /// The translated leaf.
    pub leaf: LeafId,
    /// The target site.
    pub site: String,
    /// The site the content came from.
    pub source: String,
    /// How the source's content was merged into the target's working draft.
    pub mode: TranslateMode,
    /// The target's working draft was written; `false` when the merge changed nothing.
    pub changed: bool,
    /// The target's working draft's version: one higher after a write, else the version sent.
    pub version: Version,
    /// The value fields that took the source's value.
    pub fields_copied: u32,
    /// The blocks and list items copied from the source.
    pub blocks_added: u32,
    /// The blocks and list items of the target that were dropped (only in `replace`).
    pub blocks_removed: u32,
    /// The sites that follow the target whose working draft the write changed; left out when
    /// empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synced_sites: Vec<String>,
    /// The followers of the target that could not take the change; left out when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sync_skipped: Vec<SkippedSite>,
}

/// Copies content from the working draft of a leaf on `source` into its working draft on `site`,
/// aligning blocks and list items by `_uid`. `fill_empty` (the default) fills only the values that
/// are empty on `site` and adds the items it lacks, keeping its own block structure; `replace`
/// takes every translatable value of `source` and makes the item structure equal to the source's.
/// Shared fields, the slug, the live version and the schedule of `site` and everything on `source`
/// stay as they are, and nothing is translated: an agent writes the translated texts afterwards
/// with `UpdateLeaf`.
///
/// A copy grows the version of `site` by 1 and appends one revision `copied`; a copy that changes
/// nothing writes nothing and returns the version sent.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TranslateLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The target site, whose working draft is written.
    pub site: Handle,
    /// The site to copy from: another site of the leaf's group.
    pub source: Handle,
    /// `"fill_empty"` (the default): only fields that are empty on the target; `"replace"`: all
    /// translatable fields, replacing the target's content.
    #[serde(default)]
    pub mode: TranslateMode,
    /// The version of the target's working draft, as `leaf_get` returned it.
    pub base_version: Version,
}

impl Action for TranslateLeaf {
    type Output = LeafTranslated;
    const META: ActionMeta = ActionMeta {
        name: "TranslateLeaf",
        wire_name: "leaf_translate",
        audit_code: "translated",
        event: "LeafTranslated",
        title: "Copy a leaf's content from another site",
        description: "Copies content from the working draft of a leaf on the source site into its \
                      working draft on the target site, aligning blocks by _uid: fill_empty (the \
                      default) fills only empty fields and adds missing blocks, replace takes all \
                      translatable fields. It translates nothing: write the translated texts with \
                      leaf_update. Pass the target's version as base_version.",
        needs: &[
            Permission::Leaf(LeafAction::Edit),
            Permission::Leaf(LeafAction::Translate),
        ],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// A `source` equal to `site` or that is no registered site is `InvalidInput`. Then: an unknown
    /// site, an unknown leaf or a leaf outside the site's group is `NotFound`; the principal needs
    /// `edit` or `translate` on the leaf and target site, and `view` on the leaf on the source site
    /// when that site is in the leaf's group.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if self.source == self.site {
            return Err(Error::invalid_input(
                "/source",
                "same_site",
                "source must be another site than site.",
            ));
        }
        let Some(source_group) = cx
            .sites()
            .site(&self.source)
            .map(|site| site.site_group().to_owned())
        else {
            return Err(Error::invalid_input(
                "/source",
                "unknown_site",
                format!("There is no site {}.", self.source),
            ));
        };
        let target = save::locked_draft_of(cx, self.leaf, &self.site).await?;
        cx.access()
            .update(cx.principal(), self.leaf, &self.site, false)
            .await?;
        if source_group == target.summary.site_group {
            cx.access()
                .leaf(cx.principal(), LeafAction::View, self.leaf, &self.source)
                .await?;
        }
        cx.carry(target);
        Ok(())
    }

    /// In order: the source belongs to the leaf's group, the leaf is not in the trash, it is
    /// enabled on the target site, `base_version` is the target's version, and the leaf has a
    /// document on the source site, enabled or disabled. Then the merge, whose changed fields pass
    /// the save tier.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let target = match cx.carried::<Draft>() {
            Some(target) => target,
            None => save::draft_of(cx, self.leaf, &self.site).await?,
        };
        let checked = self.checked(cx, target).await?;
        cx.carry(checked);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafTranslated>, Error> {
        let checked = match cx.carried::<Checked>() {
            Some(checked) => checked,
            None => {
                let target = save::draft_of(cx, self.leaf, &self.site).await?;
                self.checked(cx, target).await?
            }
        };
        let leaf = self.leaf;
        let site = self.site.into_string();
        let source = self.source.into_string();
        let Some(fields) = checked.fields else {
            return Ok(Outcome::unchanged(LeafTranslated {
                leaf,
                site,
                source,
                mode: self.mode,
                changed: false,
                version: self.base_version,
                fields_copied: 0,
                blocks_added: 0,
                blocks_removed: 0,
                synced_sites: Vec::new(),
                sync_skipped: Vec::new(),
            }));
        };
        let Checked {
            summary,
            stored,
            counts,
            ..
        } = checked;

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
        revision::record(
            cx.tx(),
            leaf,
            &site,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Copied,
                detail: json!({ "from_site": source }),
                stamp: &stamp,
                autosave_run: None,
                before: Pointers::of(&summary),
            },
        )
        .await?;
        // The merge leaves every shared path as it was, so this writes only the sites that follow
        // the target.
        let principal = cx.principal().clone();
        let write = WriteContext {
            principal: &principal,
            autosave_run: None,
        };
        let SyncOutcome {
            synced_sites,
            skipped,
        } = sync_sites(cx.tx(), leaf, &site, &stored.fields, &fields, &write).await?;
        let after = head(cx.tx(), leaf, &site).await?;

        let output = LeafTranslated {
            leaf,
            site: site.clone(),
            source: source.clone(),
            mode: self.mode,
            changed: true,
            version,
            fields_copied: counts.fields_copied,
            blocks_added: counts.blocks_added,
            blocks_removed: counts.blocks_removed,
            synced_sites,
            sync_skipped: skipped,
        };
        let event = events::LeafTranslated {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            leaf,
            site: site.clone(),
            source: source.clone(),
            mode: output.mode,
            changed: true,
            version,
            fields_copied: output.fields_copied,
            blocks_added: output.blocks_added,
            blocks_removed: output.blocks_removed,
        };
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site),
            site_group: Some(after.site_group.clone()),
            details: details(&output),
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

/// The audit details of a translation; `synced_sites` and `sync_skipped` (the handles) only when
/// not empty.
fn details(output: &LeafTranslated) -> Value {
    let mut details = json!({
        "source": output.source,
        "mode": output.mode,
        "changed": output.changed,
        "fields_copied": output.fields_copied,
        "blocks_added": output.blocks_added,
        "blocks_removed": output.blocks_removed,
    });
    if !output.synced_sites.is_empty() {
        details["synced_sites"] = json!(output.synced_sites);
    }
    if let Some(handles) = save::skipped_handles(&output.sync_skipped) {
        details["sync_skipped"] = json!(handles);
    }
    details
}

/// What `validate` found, for `execute`.
struct Checked {
    summary: LeafSummary,
    /// The target's working draft before the write.
    stored: Document,
    /// The fields to write, as the save tier stores them; `None` when the merge changed nothing.
    fields: Option<Fields>,
    counts: MergeCounts,
}

impl TranslateLeaf {
    /// The checks of `validate` and the merge.
    async fn checked(&self, cx: &mut ActionCx<'_>, target: Draft) -> Result<Checked, Error> {
        let Draft { summary, document } = target;
        let in_group = cx
            .sites()
            .site(&self.source)
            .is_some_and(|source| source.site_group() == summary.site_group);
        if !in_group {
            return Err(Error::not_allowed_here(
                "other_site_group",
                json!({ "source": self.source.as_str() }),
                format!(
                    "The site {} belongs to another site group than {}.",
                    self.source, self.site
                ),
            ));
        }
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
        let Some(source) = cx
            .tx()
            .load(self.leaf, &self.source, Variant::Draft)
            .await?
        else {
            return Err(Error::conflict(
                "no_source_document",
                json!({ "source": self.source.as_str() }),
                format!("The leaf has no document on {} to copy.", self.source),
            ));
        };

        let content_type = summary.content_type.clone();
        // Merge and compare the same read form. The save below carries the target's unknown
        // keys from storage, without submitting them as editor input.
        let target = cx
            .schema()
            .read(&content_type, &stored.fields)
            .map_err(|_| unknown_content_type(&content_type))?;
        let merged = translate::merge(
            cx.schema(),
            &content_type,
            &source.document.fields,
            &target,
            self.mode,
        )
        .map_err(|_| unknown_content_type(&content_type))?;
        let changed = merged.changed_keys(&target);
        if changed.is_empty() {
            return Ok(Checked {
                summary,
                stored,
                fields: None,
                counts: MergeCounts::default(),
            });
        }
        let input: Fields = changed
            .into_iter()
            .filter_map(|key| merged.fields.get(&key).map(|value| (key, value.clone())))
            .collect();
        let applied = save::save_tier(
            cx.tx(),
            &content_type,
            &self.site,
            Some(&stored.fields),
            &input,
            None,
        )
        .await?
        .map_err(Error::validation_failed)?;
        Ok(Checked {
            summary,
            stored,
            fields: Some(applied.document),
            counts: merged.counts,
        })
    }
}
