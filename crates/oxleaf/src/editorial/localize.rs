//! `EnableLeaf` and `DisableLeaf`: switching a leaf on and off for one site. Both are structural
//! changes: immediate, part of no draft and without `base_version`. A first enable creates the
//! localization's working draft and its first revision; enabling a kept localization again and
//! disabling create none and change no document, version or schedule.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::RevisionEvent;
use super::publish::{PUBLISH, head, target_of};
use super::revision::{self, Pointers, Record};
use super::save;
use crate::action::events;
use crate::action::{Action, ActionCx, ActionMeta, AuditDraft, Error, EventMeta, Handle, Outcome};
use crate::auth::LeafAction;
use crate::id::{LeafId, RevisionId};
use crate::site::{self, Enabling, StartFrom, StartOptions};
use crate::storage::{LeafSummary, LocalizationState, StorageRead as _, Version};

/// What `EnableLeaf` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafEnabled {
    /// The enabled leaf.
    pub leaf: LeafId,
    /// The handle of the site the leaf was switched on for.
    pub site: String,
    /// A localization was created: the leaf had none on the site.
    pub created_document: bool,
    /// What a created localization started from; `null` when a kept one came back.
    pub start_from: Option<StartFrom>,
    /// The site a created localization was copied from; `null` for an empty start and when a
    /// kept one came back.
    pub source: Option<String>,
    /// The localization's current slug.
    pub slug: String,
    /// The localization's current path.
    pub path: String,
    /// The working draft's version: 1 for a created localization, else unchanged.
    pub version: Version,
    /// The descendants switched on again with the leaf, depth-first in sibling order.
    pub cascaded: Vec<LeafId>,
}

/// What `DisableLeaf` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafDisabled {
    /// The disabled leaf.
    pub leaf: LeafId,
    /// The handle of the site the leaf was switched off for.
    pub site: String,
    /// The descendants switched off with the leaf, depth-first in sibling order.
    pub cascaded: Vec<LeafId>,
}

/// Switches a leaf on for one site. Where the leaf has no localization yet, one is created: its
/// working draft starts as a copy of another site's working draft (`start_from` `"copy"`, the
/// default; `source` defaults to the first site of the group where the leaf has one) or as the
/// content type's default document with the group's shared values (`"empty"`), at version 1 with
/// nothing live, and with `slug` or a slug derived from the source's. Where the leaf was switched
/// off, its kept document comes back as it is, with the descendants its own disable switched off;
/// start options are then refused. The parent leaf must be enabled on the site.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnableLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The site to enable the leaf on.
    pub site: Handle,
    /// Only for a leaf without a localization on the site: `"copy"` (the default) or `"empty"`.
    #[serde(default)]
    pub start_from: Option<StartFrom>,
    /// Only for a copy: the site to copy from. Default: the first site of the group where the leaf
    /// has a localization.
    #[serde(default)]
    pub source: Option<Handle>,
    /// Only for a leaf without a localization on the site: its slug there, normalized before it is
    /// checked. Left out: derived from the source's slug.
    #[serde(default)]
    pub slug: Option<String>,
}

impl Action for EnableLeaf {
    type Output = LeafEnabled;
    const META: ActionMeta = ActionMeta {
        name: "EnableLeaf",
        wire_name: "leaf_enable",
        audit_code: "enabled_on_site",
        event: "LeafEnabled",
        title: "Enable a leaf on a site",
        description: "Switches a leaf on for one site. Without a document there, one is created \
                      as a copy of another site's working draft (the default) or empty; a leaf \
                      that was switched off comes back as it was, with the leaves below it that \
                      went off with it. The parent must be enabled on the site.",
        needs: PUBLISH,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// The input's own rules (`InvalidInput`: `source` with `start_from` `"empty"`, a `source` that
    /// is no registered site), then the site and the leaf (`NotFound`), then `publish` on the leaf
    /// and site and, when a copy is made, `view` on the leaf on the source site.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if self.source.is_some() && self.start_from == Some(StartFrom::Empty) {
            return Err(Error::invalid_input(
                "/source",
                "source_without_copy",
                "source applies only to start_from \"copy\".",
            ));
        }
        if let Some(source) = &self.source
            && cx.sites().site(source).is_none()
        {
            return Err(Error::invalid_input(
                "/source",
                "unknown_site",
                format!("There is no site {source}."),
            ));
        }
        let rows = rows_on(cx, self.leaf, &self.site).await?;
        cx.access()
            .leaf(cx.principal(), LeafAction::Publish, self.leaf, &self.site)
            .await?;
        let absent = rows
            .iter()
            .any(|row| row.site == self.site.as_str() && row.state == LocalizationState::Absent);
        if absent
            && self.start_from.unwrap_or_default() == StartFrom::Copy
            && let Some(reference) = site::reference_site(
                &rows,
                cx.sites().site(&self.site).and_then(site::Site::follows),
                self.source.as_deref(),
            )
            && rows.iter().any(|row| row.site == reference)
        {
            cx.access()
                .leaf(cx.principal(), LeafAction::View, self.leaf, reference)
                .await?;
        }
        Ok(())
    }

    /// The leaf is not in the trash and not enabled on the site, its parent is, and the start
    /// options fit the localization: none for a kept one; for a new one a source of the group
    /// with a document, and a free slug.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let enabling = self.planned(cx).await?;
        cx.carry(enabling);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafEnabled>, Error> {
        let enabling = match cx.carried::<Enabling>() {
            Some(enabling) => enabling,
            None => self.planned(cx).await?,
        };
        let leaf = self.leaf;
        let site = self.site.into_string();
        let stamp = save::stamp(cx).await?;
        let now = cx.now();
        let enabled = site::write_enable(cx.tx(), leaf, &site, enabling, stamp.clone()).await?;
        if enabled.created_document {
            let (event, detail) = match &enabled.source {
                Some(source) => (RevisionEvent::Copied, json!({ "from_site": source })),
                None => (RevisionEvent::Created, json!({})),
            };
            revision::record(
                cx.tx(),
                leaf,
                &site,
                Record {
                    id: RevisionId::new(),
                    event,
                    detail,
                    stamp: &stamp,
                    autosave_run: None,
                    before: Pointers::default(),
                },
            )
            .await?;
        }
        let after = head(cx.tx(), leaf, &site).await?;

        let output = LeafEnabled {
            leaf,
            site: site.clone(),
            created_document: enabled.created_document,
            start_from: enabled.start_from,
            source: enabled.source,
            slug: enabled.slug,
            path: enabled.path,
            version: enabled.version,
            cascaded: enabled.cascaded,
        };
        let event = events::LeafEnabled {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            leaf,
            site: site.clone(),
            created_document: output.created_document,
            start_from: output.start_from,
            source: output.source.clone(),
            slug: output.slug.clone(),
            path: output.path.clone(),
            version: output.version,
            cascaded: output.cascaded.clone(),
        };
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site),
            site_group: Some(after.site_group.clone()),
            details: json!({
                "start_from": output.start_from,
                "source": output.source,
                "created_document": output.created_document,
                "cascaded": output.cascaded,
            }),
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

impl EnableLeaf {
    /// The checked enable of the input.
    async fn planned(&self, cx: &mut ActionCx<'_>) -> Result<Enabling, Error> {
        site::plan_enable(
            cx.tx(),
            self.leaf,
            &self.site,
            StartOptions {
                start_from: self.start_from,
                source: self.source.as_deref(),
                slug: self.slug.as_deref(),
            },
        )
        .await
    }
}

/// Switches a leaf off for one site, with every leaf below it that is enabled there; those
/// remember that they went off with it, and come back when it is enabled again. Documents, live
/// versions, revisions, schedules, slugs, paths and versions stay as they are, on that site and
/// every other. The leaf answers no URL on the site while it is off.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisableLeaf {
    /// The leaf.
    pub leaf: LeafId,
    /// The site to disable the leaf on.
    pub site: Handle,
}

impl Action for DisableLeaf {
    type Output = LeafDisabled;
    const META: ActionMeta = ActionMeta {
        name: "DisableLeaf",
        wire_name: "leaf_disable",
        audit_code: "disabled_on_site",
        event: "LeafDisabled",
        title: "Disable a leaf on a site",
        description: "Switches a leaf off for one site, with every leaf below it that is \
                      enabled there, so the site no longer shows them. Documents, live versions \
                      and schedules are kept; enabling the leaf again brings them back.",
        needs: PUBLISH,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: true,
    };

    /// The site and the leaf (`NotFound`), then `publish` on the leaf and site.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        rows_on(cx, self.leaf, &self.site).await?;
        cx.access()
            .leaf(cx.principal(), LeafAction::Publish, self.leaf, &self.site)
            .await
    }

    /// The leaf is not in the trash and is enabled on the site.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        site::check_disable(cx.tx(), self.leaf, &self.site).await
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafDisabled>, Error> {
        let leaf = self.leaf;
        let site = self.site.into_string();
        let stamp = save::stamp(cx).await?;
        let now = cx.now();
        let cascaded = site::write_disable(cx.tx(), leaf, &site, stamp).await?;
        let after = head(cx.tx(), leaf, &site).await?;

        let event = events::LeafDisabled {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            leaf,
            site: site.clone(),
            cascaded: cascaded.clone(),
        };
        let audit = AuditDraft {
            target: Some(target_of(leaf, &after)),
            site: Some(site.clone()),
            site_group: Some(after.site_group.clone()),
            details: json!({ "cascaded": cascaded }),
        };
        let output = LeafDisabled {
            leaf,
            site,
            cascaded,
        };
        Ok(Outcome::changed(output, audit, vec![Box::new(event)]))
    }
}

/// The rows of a leaf on every site of its group, after checking that the site is registered and
/// that the leaf has a row on it: in the tree or in the trash, and in the site's group.
///
/// # Errors
///
/// `NotFound` for an unknown site (`site`), and for a leaf that does not exist or is not in the
/// site's group (`leaf`); the storage errors of the read.
async fn rows_on(
    cx: &mut ActionCx<'_>,
    leaf: LeafId,
    site: &Handle,
) -> Result<Vec<LeafSummary>, Error> {
    if cx.sites().site(site).is_none() {
        return Err(Error::not_found("site", site.as_str()));
    }
    let rows = cx.tx().localizations(leaf).await?;
    if rows.iter().any(|row| row.site == site.as_str()) {
        Ok(rows)
    } else {
        Err(Error::not_found("leaf", leaf.to_string()))
    }
}
