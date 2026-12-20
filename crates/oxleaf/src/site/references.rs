//! References across sites and site groups.
//!
//! A reference to a leaf stores the target's `LeafId` and nothing else, so one value is valid on
//! every site of the group. [`resolve_leaf`] says what such a reference is on one site. A reference
//! into the tree of another group is never stored: it is a save-blocking problem of every write of
//! a working draft.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

use std::collections::HashMap;

use crate::action::Error;
use crate::id::LeafId;
use crate::schema::{Problem, RefTarget, Reference, Tier};
use crate::storage::{LocalizationState, StorageRead as _, Tx};

/// What a reference to a leaf is on one site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeafOnSite {
    /// In the site's group, in the tree, and enabled on the site.
    Enabled {
        /// The leaf's current path on the site.
        path: String,
        /// The leaf's URL on the site; `None` for a non-routable leaf.
        url: Option<String>,
    },
    /// In the site's group and in the tree, but disabled or absent on the site.
    NotEnabled,
    /// A leaf of another site group.
    OtherGroup,
    /// Not in any tree: in the trash, purged, or never existed.
    Gone,
}

/// What a reference to `leaf` is on `site`, read inside `tx`.
///
/// # Errors
///
/// `NotFound` for a site that is not registered; the storage errors of the reads.
pub async fn resolve_leaf(tx: &mut Tx, leaf: LeafId, site: &str) -> Result<LeafOnSite, Error> {
    let shared = tx.shared();
    let Some(registered) = shared.sites.site(site) else {
        return Err(Error::not_found("site", site));
    };
    let Some(place) = crate::storage::place(&mut tx.exec(), leaf).await? else {
        return Ok(LeafOnSite::Gone);
    };
    if place.trashed_in.is_some() {
        return Ok(LeafOnSite::Gone);
    }
    if place.site_group != registered.site_group() {
        return Ok(LeafOnSite::OtherGroup);
    }
    let rows = tx.localizations(leaf).await?;
    let Some(row) = rows
        .iter()
        .find(|row| row.site == site && row.state == LocalizationState::Enabled && row.reachable)
    else {
        return Ok(LeafOnSite::NotEnabled);
    };
    let Some(path) = row.path.clone() else {
        return Ok(LeafOnSite::NotEnabled);
    };
    let routable = !place.under_data
        && shared
            .schema
            .content_type(&place.content_type)
            .is_some_and(|content_type| content_type.routable);
    let url = routable.then(|| registered.url(&path));
    Ok(LeafOnSite::Enabled { path, url })
}

/// The message key of a reference into another site group.
const OTHER_GROUP: &str = "validation.reference.otherGroup";

/// One problem (key `validation.reference.otherGroup`, tier `save`, at the reference's field path)
/// per reference whose target leaf is in the tree of a site group other than `site_group`, in the
/// order of `references`. A target that is unknown, purged or in the trash is no problem here;
/// assets belong to no site group. The lookups are batched.
///
/// # Errors
///
/// The storage errors of the read.
pub async fn check_reference_groups(
    tx: &mut Tx,
    site_group: &str,
    references: &[Reference],
) -> Result<Vec<Problem>, Error> {
    let mut leaves: Vec<LeafId> = Vec::new();
    for reference in references {
        if let RefTarget::Leaf(leaf) = reference.target
            && !leaves.contains(&leaf)
        {
            leaves.push(leaf);
        }
    }
    let groups: HashMap<LeafId, String> = crate::storage::tree_groups(&mut tx.exec(), &leaves)
        .await?
        .into_iter()
        .collect();
    Ok(other_group_problems(site_group, references, &groups))
}

/// The same check when the caller has already looked up the groups to find missing leaves.
pub(crate) fn other_group_problems(
    site_group: &str,
    references: &[Reference],
    groups: &HashMap<LeafId, String>,
) -> Vec<Problem> {
    references
        .iter()
        .filter(|reference| match reference.target {
            RefTarget::Leaf(leaf) => groups.get(&leaf).is_some_and(|group| group != site_group),
            RefTarget::Asset(_) => false,
        })
        .map(|reference| Problem::new(reference.field.clone(), OTHER_GROUP, Tier::Save))
        .collect()
}
