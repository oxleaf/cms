//! `CreateLeaf`: a new leaf with one localization, on the site the input names.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::RevisionEvent;
use super::revision::{self, Pointers, Record};
use super::save::{self, LeafSaved};
use crate::action::events::LeafCreated;
use crate::action::{
    Action, ActionCx, ActionMeta, AuditDraft, Error, ErrorData, ErrorKind, EventMeta, Handle,
    Outcome, Permission,
};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::auth::LeafAction;
use crate::id::{LeafId, RevisionId};
use crate::schema::Applied;
use crate::site::tree::{self, NewLeafPlace, Placement, Position};
use crate::storage::{
    Document, NewLeaf, NewLocalization, ParentRef, StorageError, StorageRead as _,
};

/// Creates a leaf of a content type at a place in the tree of a site group, with a localization
/// on one site only: enabled, with a working draft at version 1, revision 1 (`created`) and no
/// live version. Every other site of the group has no document for it.
#[derive(Clone, Debug, PartialEq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateLeaf {
    /// The site of the new leaf's localization.
    pub site: Handle,
    /// The handle of the leaf's content type.
    pub content_type: Handle,
    /// The parent leaf. Left out or `null`: the root that fits the content type, the routable root
    /// for a routable type (the new leaf is then the home leaf at `/`) and `/_data` for a
    /// non-routable one.
    #[serde(default)]
    #[schemars(extend("x-oxleaf-nullable" = true))]
    pub parent: Option<LeafId>,
    /// The place among the siblings: `"first"`, `"last"` (the default), `{ "before": <leaf id> }`
    /// or `{ "after": <leaf id> }`.
    #[serde(default)]
    #[schemars(extend("default" = "last"))]
    pub position: Option<Position>,
    /// The slug on `site`, normalized before it is checked. Left out: derived from the title.
    #[serde(default)]
    pub slug: Option<String>,
    /// Field handle to stored value. The fields of each content type are in schema_describe.
    #[serde(default)]
    pub fields: Map<String, Value>,
}

impl Action for CreateLeaf {
    type Output = LeafSaved;
    const META: ActionMeta = ActionMeta {
        name: "CreateLeaf",
        wire_name: "leaf_create",
        audit_code: "created",
        event: "LeafCreated",
        title: "Create a leaf",
        description: "Creates a leaf of a content type under a parent leaf, or under the root \
                      that fits its type, on one site: a working draft at version 1 and nothing \
                      live. Without a slug the slug is derived from the title.",
        needs: &[Permission::Leaf(LeafAction::Edit)],
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// `edit` on `site` for the leaf at its new place. An unknown site, or a parent that does not
    /// exist, is `NotFound`. A parent of another site group is no place in this site's tree: the
    /// permission is evaluated as for the tree's root, and the placement then refuses the parent.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let Some(group) = cx
            .sites()
            .group_of(&self.site)
            .map(|group| group.handle().to_owned())
        else {
            return Err(Error::not_found("site", self.site.as_str()));
        };
        let parent = match self.parent {
            None => None,
            Some(parent) => match cx.tx().localizations(parent).await?.first() {
                None => return Err(Error::not_found("leaf", parent.to_string())),
                Some(row) if row.site_group == group => Some(parent),
                Some(_) => None,
            },
        };
        cx.access()
            .leaf_at(
                cx.principal(),
                LeafAction::Edit,
                parent,
                &self.content_type,
                &self.site,
            )
            .await
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let checked = self.checked(cx).await?;
        cx.carry(checked);
        Ok(())
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafSaved>, Error> {
        let (applied, placement, posters) =
            match cx.carried::<(Applied, Placement, crate::embed::Posters)>() {
                Some(checked) => checked,
                None => self.checked(cx).await?,
            };
        let shared = cx.tx().shared();
        let Some(site_group) = shared
            .sites
            .group_of(&self.site)
            .map(|group| group.handle().to_owned())
        else {
            return Err(Error::not_found("site", self.site.as_str()));
        };
        let title = shared
            .schema
            .title_of(&self.content_type, &applied.document);
        let stamp = save::stamp(cx).await?;
        let leaf = LeafId::new();
        let home = placement.parent_ref == ParentRef::SiteRoot;

        cx.tx()
            .create_leaf(NewLeaf {
                id: leaf,
                site_group: site_group.clone(),
                content_type: self.content_type.to_string(),
                parent: placement.parent_ref,
                index: Some(placement.index),
                stamp: stamp.clone(),
            })
            .await
            .map_err(|error| placed(error, home))?;
        let version = cx
            .tx()
            .create_localization(
                leaf,
                &self.site,
                NewLocalization {
                    document: Document {
                        slug: placement.slug.clone(),
                        fields: applied.document,
                    },
                    stamp: stamp.clone(),
                },
            )
            .await
            .map_err(|error| placed(error, home))?;
        let revision = revision::record(
            cx.tx(),
            leaf,
            &self.site,
            Record {
                id: RevisionId::new(),
                event: RevisionEvent::Created,
                detail: json!({}),
                stamp: &stamp,
                autosave_run: None,
                before: Pointers::default(),
            },
        )
        .await?
        .number;
        let status = cx
            .tx()
            .head(leaf, &self.site)
            .await?
            .map(|summary| summary.status)
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Internal,
                    format!("the new leaf {leaf} has no row on {}", self.site.as_str()),
                    ErrorData::None,
                )
            })?;

        posters.dispatch_after_commit(cx, leaf, &self.site).await?;
        let parent = self.parent;
        let site = self.site.into_string();
        let content_type = self.content_type.into_string();
        let event = LeafCreated {
            meta: EventMeta::new(Self::META.name, cx.principal(), cx.now()),
            leaf,
            site: site.clone(),
            content_type: content_type.clone(),
            parent,
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(leaf.as_uuid()),
                label: title,
            }),
            site: Some(site.clone()),
            site_group: Some(site_group),
            details: json!({ "content_type": content_type, "parent": parent, "revision": revision }),
        };
        let saved = LeafSaved {
            leaf,
            site,
            version,
            revision,
            status,
            slug: placement.slug,
            path: placement.path,
            synced_sites: Vec::new(),
            sync_skipped: Vec::new(),
        };
        Ok(Outcome::changed(saved, audit, vec![Box::new(event)]))
    }
}

impl CreateLeaf {
    /// The checks of `validate`, in order: the content type, the save tier of `fields` (applied to
    /// the content type's defaults), then the placement. A slug that fails is reported together
    /// with the problems of the content, after them.
    async fn checked(
        &self,
        cx: &mut ActionCx<'_>,
    ) -> Result<(Applied, Placement, crate::embed::Posters), Error> {
        let schema = std::sync::Arc::clone(&cx.tx().shared().schema);
        if schema.content_type(&self.content_type).is_none() {
            return Err(tree::unknown_content_type(&self.content_type));
        }
        let mut posters = crate::embed::Posters::default();
        let content = save::save_tier(
            cx.tx(),
            &self.content_type,
            &self.site,
            None,
            &self.fields,
            Some(&mut posters),
        )
        .await?;
        let title = match &content {
            Ok(applied) => schema.title_of(&self.content_type, &applied.document),
            Err(_) => schema.title_of(&self.content_type, &self.fields),
        };
        let placed = tree::place_new(
            cx.tx(),
            NewLeafPlace {
                content_type: &self.content_type,
                site: &self.site,
                parent: self.parent.into(),
                position: self.position.unwrap_or_default(),
                slug: self.slug.as_deref(),
                title: &title,
            },
        )
        .await;
        match (content, placed) {
            (Ok(applied), Ok(placement)) => Ok((applied, placement, posters)),
            (Ok(_), Err(error)) => Err(error),
            (
                Err(mut problems),
                Err(Error {
                    data: ErrorData::ValidationFailed { problems: slug },
                    ..
                }),
            ) => {
                problems.extend(slug);
                Err(Error::validation_failed(problems))
            }
            (Err(problems), _) => Err(Error::validation_failed(problems)),
        }
    }
}

/// A storage error of writing the new leaf: a path that another leaf took after the checks (the
/// database's unique path is the backstop of the slug check) is the taken slug, or for the home
/// leaf the home that exists; any other error as storage reports it.
fn placed(error: StorageError, home: bool) -> Error {
    match error {
        StorageError::PathTaken { .. } if home => Error::not_allowed_here(
            "home_exists",
            json!({}),
            "The tree already has a home leaf; give a parent.",
        ),
        StorageError::PathTaken { .. } => tree::slug_taken(),
        error => Error::from(error),
    }
}
