//! References across site groups.
//!
//! A reference to a leaf stores the target's `LeafId` and nothing else, so one value is valid on
//! every site of the group. A reference into the tree of another group is never stored: it is a
//! save-blocking problem of every write of a working draft.

#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose fields are part of the public API"
)]

use std::collections::HashMap;

use crate::action::Error;
use crate::id::LeafId;
use crate::schema::{Problem, RefTarget, Reference, Tier};
use crate::storage::Tx;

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
    Ok(references
        .iter()
        .filter(|reference| match reference.target {
            RefTarget::Leaf(leaf) => groups.get(&leaf).is_some_and(|group| group != site_group),
            RefTarget::Asset(_) => false,
        })
        .map(|reference| Problem::new(reference.field.clone(), OTHER_GROUP, Tier::Save))
        .collect())
}
