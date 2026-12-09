//! The UI state of an admin user: the last used site, the sidebar state and the recently opened
//! leaves, stored in `oxleaf_ui_state` and written with [`ui_state_set`]. `session_get` reads it
//! back.

use serde::{Deserialize, Serialize};

use super::access::user_holder;
use super::session::{CurrentUser, storage};
use super::store::{self, UiStateRecord};
use crate::action::{Error, ErrorData, ErrorKind};
use crate::id::LeafId;

/// How many recently opened leaves are kept.
const RECENT_LEAVES: usize = 5;

/// What [`ui_state_set`] changes; a member left `None` stays as stored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiStateSet {
    /// The last used site: a site the user may access.
    pub last_site: Option<String>,
    /// Whether the admin sidebar is collapsed.
    pub sidebar_collapsed: Option<bool>,
    /// A leaf the user opened: it goes first in the recently opened leaves.
    pub recent_leaf: Option<RecentLeaf>,
}

/// A recently opened leaf: `{ "leaf": …, "site": … }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RecentLeaf {
    /// The leaf's identifier.
    pub leaf: LeafId,
    /// The handle of the site the leaf was opened on.
    pub site: String,
}

/// Stores the UI state of the signed-in user. `last_site` must be a site the user may access;
/// `recent_leaf` is put first in the recently opened leaves, an equal entry further down is
/// removed, and the list is cut to 5. Not an action: no write-log entry, no audit entry. A user
/// without stored UI state gets the defaults first: no last used site, the sidebar open, no recent
/// leaf.
///
/// # Errors
///
/// `PermissionDenied` with the site when the user may not access `last_site`; nothing is
/// stored then. `Internal` when the database fails.
///
/// # Panics
///
/// As `oxleaf::auth::sign_in`: it resolves the app's storage from the app context.
pub async fn ui_state_set(user: &CurrentUser, input: UiStateSet) -> Result<(), Error> {
    if input == UiStateSet::default() {
        return Ok(());
    }
    let storage = storage().await?;
    let mut tx = storage.begin().await?;
    if let Some(site) = &input.last_site {
        let shared = tx.shared();
        let holder = tx
            .scope(async |tx| user_holder(&mut tx.framework(), &shared.roles, user.user).await)
            .await?;
        if !holder.may_access(site, &shared.sites) {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                format!("The user may not access the site {site}."),
                ErrorData::PermissionDenied {
                    permission: None,
                    site: Some(site.clone()),
                    reason: None,
                },
            ));
        }
    }
    store::ensure_ui_state(&mut tx, user.user).await?;
    let mut state = store::ui_state_for_update(&mut tx, user.user)
        .await?
        .unwrap_or(UiStateRecord {
            last_site: None,
            sidebar_collapsed: false,
            recent_leaves: Vec::new(),
        });
    apply(&mut state, input);
    store::put_ui_state(&mut tx, user.user, &state).await?;
    tx.commit().await?;
    Ok(())
}

/// The UI state after the change.
fn apply(state: &mut UiStateRecord, input: UiStateSet) {
    if let Some(site) = input.last_site {
        state.last_site = Some(site);
    }
    if let Some(collapsed) = input.sidebar_collapsed {
        state.sidebar_collapsed = collapsed;
    }
    if let Some(recent) = input.recent_leaf {
        state.recent_leaves.retain(|entry| *entry != recent);
        state.recent_leaves.insert(0, recent);
        state.recent_leaves.truncate(RECENT_LEAVES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recent(leaf: LeafId, site: &str) -> RecentLeaf {
        RecentLeaf {
            leaf,
            site: site.to_owned(),
        }
    }

    #[test]
    fn a_recent_leaf_goes_first_once_and_the_list_keeps_five() {
        let leaves: Vec<LeafId> = (0..5).map(|_| LeafId::new()).collect();
        let mut state = UiStateRecord {
            last_site: Some("demo-en".to_owned()),
            sidebar_collapsed: false,
            recent_leaves: Vec::new(),
        };
        for leaf in &leaves {
            apply(
                &mut state,
                UiStateSet {
                    recent_leaf: Some(recent(*leaf, "demo-en")),
                    ..UiStateSet::default()
                },
            );
        }
        // The second leaf again: it moves to the front, the list keeps one entry for it.
        apply(
            &mut state,
            UiStateSet {
                recent_leaf: Some(recent(leaves[1], "demo-en")),
                ..UiStateSet::default()
            },
        );
        assert_eq!(
            state.recent_leaves,
            [1, 4, 3, 2, 0].map(|i| recent(leaves[i], "demo-en"))
        );
        // The same leaf on another site is another entry; the sixth entry falls off.
        apply(
            &mut state,
            UiStateSet {
                recent_leaf: Some(recent(leaves[1], "demo-nl")),
                ..UiStateSet::default()
            },
        );
        assert_eq!(
            state.recent_leaves,
            vec![
                recent(leaves[1], "demo-nl"),
                recent(leaves[1], "demo-en"),
                recent(leaves[4], "demo-en"),
                recent(leaves[3], "demo-en"),
                recent(leaves[2], "demo-en"),
            ]
        );
        // Members left out stay as stored.
        assert_eq!(state.last_site.as_deref(), Some("demo-en"));
        assert!(!state.sidebar_collapsed);
        apply(
            &mut state,
            UiStateSet {
                last_site: Some("demo-nl".to_owned()),
                sidebar_collapsed: Some(true),
                recent_leaf: None,
            },
        );
        assert_eq!(state.last_site.as_deref(), Some("demo-nl"));
        assert!(state.sidebar_collapsed);
        assert_eq!(state.recent_leaves.len(), 5);
    }
}
