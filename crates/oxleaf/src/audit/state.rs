//! `target.state`, looked up when an entry is read: `trashed` for a leaf or asset in the trash,
//! `gone` for one that no longer exists (purged, revoked, deleted), else `exists`.
//!
//! Each kind of target has its lookup. The module that builds the table behind a kind registers its
//! lookup in [`lookup`]; until then the kind's targets read as `exists`, and nothing queries a
//! table that does not exist yet.

use std::collections::HashMap;

use uuid::Uuid;

use super::store::{self, StoredEntry};
use super::{TargetKind, TargetState};
use crate::action::Error;
use crate::id::LeafId;
use crate::storage::Exec;

/// How the state of one kind of target is found.
enum Lookup {
    /// Leaves: storage's existence and trash mark.
    Leaves,
    /// Users are never deleted, so a user target always exists.
    AlwaysExists,
    /// Agent tokens: `exists` while the token's row exists, `gone` once it is revoked.
    Tokens,
    /// Assets: `trashed` in the trash, `gone` once purged.
    Assets,
    /// Redirects: `exists` while the redirect's row exists, `gone` once it is deleted.
    Redirects,
    /// A folder target has no identifier, so it always reads as `exists`.
    Unregistered,
}

/// The registered lookup of a kind. An extension registers no lookup: its targets always exist.
fn lookup(kind: &TargetKind) -> Lookup {
    match kind {
        TargetKind::Leaf => Lookup::Leaves,
        TargetKind::User | TargetKind::Extension(_) => Lookup::AlwaysExists,
        TargetKind::Token => Lookup::Tokens,
        TargetKind::Asset => Lookup::Assets,
        TargetKind::Redirect => Lookup::Redirects,
        TargetKind::Folder => Lookup::Unregistered,
    }
}

/// The states of the targets of `entries`, by kind and identifier. A target without an
/// identifier (a folder) and a kind without a lookup are not in the map: they read as `exists`.
pub(super) async fn states(
    exec: &mut Exec<'_>,
    entries: &[StoredEntry],
) -> Result<HashMap<(TargetKind, Uuid), TargetState>, Error> {
    let mut states = HashMap::new();
    for kind in TargetKind::ALL {
        let ids = store::target_ids(entries, &kind);
        if ids.is_empty() {
            continue;
        }
        match lookup(&kind) {
            Lookup::Leaves => {
                let leaves: Vec<LeafId> = ids
                    .iter()
                    .filter_map(|id| LeafId::from_uuid(*id).ok())
                    .collect();
                let marks: HashMap<Uuid, Option<LeafId>> =
                    crate::storage::trash_marks(exec, &leaves)
                        .await
                        .map_err(Error::from)?
                        .into_iter()
                        .map(|(leaf, mark)| (leaf.as_uuid(), mark))
                        .collect();
                for id in ids {
                    let state = match marks.get(&id) {
                        None => TargetState::Gone,
                        Some(Some(_)) => TargetState::Trashed,
                        Some(None) => TargetState::Exists,
                    };
                    states.insert((kind.clone(), id), state);
                }
            }
            Lookup::Tokens => {
                let existing = crate::auth::token::existing_in(exec, &ids).await?;
                for id in ids {
                    let state = if existing.contains(&id) {
                        TargetState::Exists
                    } else {
                        TargetState::Gone
                    };
                    states.insert((kind.clone(), id), state);
                }
            }
            Lookup::Assets => {
                for (id, state) in crate::asset::target_states(exec, &ids).await? {
                    states.insert((kind.clone(), id), state);
                }
            }
            Lookup::Redirects => {
                let existing = crate::delivery::redirects::store::existing_in(exec, &ids).await?;
                for id in ids {
                    let state = if existing.contains(&id) {
                        TargetState::Exists
                    } else {
                        TargetState::Gone
                    };
                    states.insert((kind.clone(), id), state);
                }
            }
            Lookup::AlwaysExists | Lookup::Unregistered => {}
        }
    }
    Ok(states)
}
