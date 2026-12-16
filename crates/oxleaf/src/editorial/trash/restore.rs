//! `RestoreLeaf`: a leaf's trash item back in its tree, as it was.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::delete::DELETE;
use crate::action::events;
use crate::action::{Action, ActionCx, ActionMeta, AuditDraft, Error, EventMeta, Outcome};
use crate::audit::{AuditTargetDraft, TargetKind};
use crate::editorial::Status;
use crate::editorial::lifecycle;
use crate::id::LeafId;
use crate::storage::{LocalizationState, StorageRead as _};

/// Brings a leaf that is a trash item back, with the leaves that went to the trash with it, on
/// every site of its group: at its previous parent and place, with the enabled flags, working
/// drafts, live versions and statuses it had. It adds no revision and grows no version. Schedules
/// cancelled by the delete do not come back. Deleting again is the undo.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreLeaf {
    /// The leaf of the trash item.
    pub leaf: LeafId,
}

/// What `RestoreLeaf` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LeafRestoredState {
    /// The restored leaf.
    pub leaf: LeafId,
    /// The other leaves that came back with it.
    pub child_count: u32,
    /// The leaf's status on every site where it has a document, in group order.
    pub sites: Vec<SiteStatus>,
}

/// The status of a leaf on one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct SiteStatus {
    /// The handle of the site.
    pub site: String,
    /// The leaf's status there.
    pub status: Status,
}

impl Action for RestoreLeaf {
    type Output = LeafRestoredState;
    const META: ActionMeta = ActionMeta {
        name: "RestoreLeaf",
        wire_name: "leaf_restore",
        audit_code: "restored_from_trash",
        event: "LeafRestored",
        title: "Restore a leaf from the trash",
        description: "Brings a leaf back from the trash with everything that went with it, on \
                      every site of its group, at its previous place and with the statuses it \
                      had. Its parent must not be in the trash, and no sibling may use its slug.",
        needs: DELETE,
        user_only: false,
        cli: true,
        mcp: true,
        destructive: false,
    };

    /// The leaf exists (`NotFound`), and the principal holds `delete` on every leaf of the trash
    /// item on every site where that leaf has a document.
    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        if crate::storage::place(&mut cx.tx().exec(), self.leaf)
            .await?
            .is_none()
        {
            return Err(Error::not_found("leaf", self.leaf.to_string()));
        }
        cx.access().subtree_delete(cx.principal(), self.leaf).await
    }

    /// The leaf is a trash item of its own: a leaf outside the trash is `Conflict` with the reason
    /// `not_in_trash`; a leaf that went to the trash as part of another item is `Conflict` with the
    /// reason `parent_trashed`, naming that item's leaf as `parent`.
    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let place = crate::storage::place(&mut cx.tx().exec(), self.leaf)
            .await?
            .ok_or_else(|| Error::not_found("leaf", self.leaf.to_string()))?;
        match place.trashed_in {
            None => Err(super::not_in_trash(&format!(
                "The leaf {} is not in the trash.",
                self.leaf
            ))),
            Some(item) if item != self.leaf => {
                let rows = cx.tx().localizations(item).await?;
                let (label, _) = super::labels(&rows);
                Err(Error::conflict(
                    "parent_trashed",
                    json!({ "parent": item, "label": label }),
                    format!("The leaf {} went to the trash with {item}.", self.leaf),
                ))
            }
            Some(_) => Ok(()),
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<LeafRestoredState>, Error> {
        let leaf = self.leaf;
        let now = cx.now();
        let restored = crate::site::tree::reattach_at(cx.tx(), leaf, now).await?;
        super::store::remove(cx.tx(), leaf.as_uuid()).await?;
        let rows = cx.tx().localizations(leaf).await?;
        let site_group = rows
            .first()
            .map(|row| row.site_group.clone())
            .unwrap_or_default();
        let (label, _) = super::labels(&rows);
        let sites = rows
            .iter()
            .filter(|row| row.state != LocalizationState::Absent)
            .map(|row| SiteStatus {
                site: row.site.clone(),
                status: if lifecycle::enabled(row) {
                    row.status
                } else {
                    Status::Disabled
                },
            })
            .collect();
        let child_count = u32::try_from(restored.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let event = events::LeafRestored {
            meta: EventMeta::new(Self::META.name, cx.principal(), now),
            leaf,
            site_group: site_group.clone(),
            child_count,
            descendants: restored
                .iter()
                .copied()
                .filter(|entry| *entry != leaf)
                .collect(),
        };
        let audit = AuditDraft {
            target: Some(AuditTargetDraft {
                kind: TargetKind::Leaf,
                id: Some(leaf.as_uuid()),
                label,
            }),
            site: None,
            site_group: Some(site_group),
            details: json!({ "child_count": child_count }),
        };
        Ok(Outcome::changed(
            LeafRestoredState {
                leaf,
                child_count,
                sites,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}
