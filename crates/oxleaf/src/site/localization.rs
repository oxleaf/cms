//! A leaf's localization per site, as clients see it.
//!
//! Storage keeps, per localization, the leaf's own switch (`absent`, `enabled` or `disabled`) and
//! derives `reachable`: the own switch is on and no ancestor's is off on that site. The state a
//! client sees is derived from those two facts:
//!
//! | State | Storage |
//! |---|---|
//! | `absent` | own state `absent` (a placeholder) |
//! | `enabled` | own state `enabled` and reachable |
//! | `disabled`, `disabled_via` null | own state `disabled` |
//! | `disabled`, `disabled_via` A | own state `enabled` and not reachable; A is the nearest ancestor whose own state on the site is `disabled` |

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

use serde::{Deserialize, Serialize};

use super::SiteRegistry;
use crate::action::Error;
use crate::id::LeafId;
use crate::schema::SchemaDescription;
use crate::storage::{self, LeafSummary, StorageRead, Tx};

/// A leaf's state on one site of its group. Its wire form is lowercase.
///
/// - `Absent`: the leaf was never enabled on the site: no localization, no document, no slug, no
///   path.
/// - `Enabled`: the localization exists and is switched on, and so is every ancestor's.
/// - `Disabled`: the localization exists and is switched off, by itself or through an ancestor.
///   Its documents, revisions, slug and path are kept.
///
/// The status `disabled` covers both `Absent` and `Disabled`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LocalizationState {
    /// `absent`: the leaf was never enabled on the site.
    Absent,
    /// `enabled`: the localization and every ancestor's are switched on.
    Enabled,
    /// `disabled`: the localization is switched off, by itself or through an ancestor.
    Disabled,
}

impl LocalizationState {
    /// The wire form: `absent`, `enabled` or `disabled`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            LocalizationState::Absent => "absent",
            LocalizationState::Enabled => "enabled",
            LocalizationState::Disabled => "disabled",
        }
    }
}

/// A leaf on one site of its group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct LocalizationInfo {
    /// The handle of the site.
    pub site: String,
    /// The leaf's state on the site.
    pub state: LocalizationState,
    /// The current slug; `None` when absent.
    pub slug: Option<String>,
    /// `None` when absent.
    pub path: Option<String>,
    /// The absolute URL of the path; `None` when absent or for a non-routable leaf.
    pub url: Option<String>,
    /// On a localization disabled through an ancestor: that ancestor.
    pub disabled_via: Option<LeafId>,
}

/// One entry per site of the leaf's group, in group order; empty for an unknown or purged leaf.
/// A leaf in the trash keeps its localizations as they were.
///
/// # Errors
///
/// The storage errors of the reads (`Unavailable`, `Internal`).
pub async fn localizations(tx: &mut Tx, leaf: LeafId) -> Result<Vec<LocalizationInfo>, Error> {
    let shared = tx.shared();
    let stored = StorageRead::localizations(&*tx, leaf).await?;
    derive(&*tx, &shared.sites, &shared.schema, &stored).await
}

/// The localizations of a leaf from storage's rows of it on every site of its group, in their
/// order: the derived state, and for a localization disabled through an ancestor that ancestor,
/// read through `read`.
pub(crate) async fn derive(
    read: &dyn StorageRead,
    sites: &SiteRegistry,
    schema: &SchemaDescription,
    stored: &[LeafSummary],
) -> Result<Vec<LocalizationInfo>, Error> {
    let mut infos = Vec::with_capacity(stored.len());
    for summary in stored {
        let disabled_via =
            if summary.state == storage::LocalizationState::Enabled && !summary.reachable {
                read.ancestors(summary.id, &summary.site)
                    .await?
                    .iter()
                    .rev()
                    .find(|ancestor| ancestor.state == storage::LocalizationState::Disabled)
                    .map(|ancestor| ancestor.id)
            } else {
                None
            };
        infos.push(info(sites, schema, summary, disabled_via));
    }
    Ok(infos)
}

/// The derived state of a stored localization row.
fn state_of(summary: &LeafSummary) -> LocalizationState {
    match summary.state {
        storage::LocalizationState::Absent => LocalizationState::Absent,
        storage::LocalizationState::Enabled if summary.reachable => LocalizationState::Enabled,
        storage::LocalizationState::Enabled | storage::LocalizationState::Disabled => {
            LocalizationState::Disabled
        }
    }
}

/// The entry of one stored row, with the ancestor it is disabled through.
fn info(
    sites: &SiteRegistry,
    schema: &SchemaDescription,
    summary: &LeafSummary,
    disabled_via: Option<LeafId>,
) -> LocalizationInfo {
    let state = state_of(summary);
    let (slug, path) = if state == LocalizationState::Absent {
        (None, None)
    } else {
        (summary.slug.clone(), summary.path.clone())
    };
    let routable = schema
        .content_type(&summary.content_type)
        .is_some_and(|def| def.routable);
    let url = match (sites.site(&summary.site), path.as_deref()) {
        (Some(site), Some(path)) => super::tree::url_of(site, routable, path),
        _ => None,
    };
    LocalizationInfo {
        site: summary.site.clone(),
        state,
        slug,
        path,
        url,
        disabled_via,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_forms_of_the_states_are_lowercase() {
        for state in [
            LocalizationState::Absent,
            LocalizationState::Enabled,
            LocalizationState::Disabled,
        ] {
            assert_eq!(
                serde_json::to_value(state).expect("serializes"),
                serde_json::Value::from(state.as_str())
            );
        }
    }
}
