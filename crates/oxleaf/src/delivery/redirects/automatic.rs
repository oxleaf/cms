//! Automatic redirects: what an action records when a published path changes, and what a purge
//! removes with the leaves it deletes.
//!
//! An automatic redirect targets the leaf, not a path, so a later move never builds a chain: the
//! location is the leaf's path at the moment the redirect answers.

use laravel::db::col;
use laravel::time::Timestamp;

use super::store::{self, REDIRECTS};
use super::{Redirect, RedirectOrigin, RedirectStatus, RedirectTarget};
use crate::action::events::RedirectCreated;
use crate::action::{ContentEvent, Error, EventMeta};
use crate::id::{LeafId, RedirectId};
use crate::schema::SchemaDescription;
use crate::storage::{
    Exec, LeafSummary, LocalizationState, PathChange, StorageRead as _, Tx, database_error,
};

/// One path of a leaf on a site that an action changed: the path it answered until now and the one
/// it answers from now on. Not storage's `PathChange`, which lists every changed path, public or
/// not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedirectChange {
    /// The site handle.
    pub site: String,
    /// The leaf.
    pub leaf: LeafId,
    /// The path the leaf answered on the site until now; `None` when it answered none.
    pub old_path: Option<String>,
    /// The path it answers from now on.
    pub new_path: String,
}

/// What [`record_path_changes`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathChangeOutcome {
    /// The automatic redirects written from an old path, inserted or changed in place, in the
    /// order of the changes.
    pub created: Vec<RedirectId>,
    /// The redirects deleted because a leaf answers their `from` path now.
    pub removed: Vec<RedirectId>,
}

/// Records the redirects of changed paths inside the caller's transaction. For each change, in the
/// given order:
///
/// 1. every redirect of the site from `new_path` is deleted, because a leaf serves that path again;
///    their ids go to `removed`;
/// 2. when `old_path` is `Some` and differs from `new_path`, the redirect from `old_path` to the
///    leaf is written, 301 and automatic: a redirect the site already has from that path is changed
///    in place and keeps its id, otherwise one is inserted. Its id goes to `created`.
///
/// # Errors
///
/// The database errors of the statements.
pub async fn record_path_changes(
    tx: &mut Tx,
    changes: &[RedirectChange],
) -> Result<PathChangeOutcome, Error> {
    let now = tx.shared().clock.now();
    Ok(record_at(tx, changes, now).await?.outcome)
}

/// Deletes every redirect that targets one of `leaves`, inside the caller's transaction, and
/// returns how many it deleted.
///
/// # Errors
///
/// The database errors of the statement.
pub async fn remove_for_leaves(tx: &mut Tx, leaves: &[LeafId]) -> Result<u64, Error> {
    if leaves.is_empty() {
        return Ok(0);
    }
    let leaves: Vec<LeafId> = leaves.to_vec();
    tx.scope(async |tx| {
        tx.framework()
            .table(REDIRECTS)
            .map_err(Error::from)?
            .filter(col("target_leaf_id").is_in(leaves))
            .delete()
            .await
            .map_err(|error| Error::from(database_error(error)))
    })
    .await
}

/// An automatic redirect that [`record_at`] wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Created {
    pub(crate) id: RedirectId,
    pub(crate) site: String,
    pub(crate) from: String,
}

/// What [`record_at`] did: the outcome, and per created id its site and path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub(crate) outcome: PathChangeOutcome,
    pub(crate) created: Vec<Created>,
}

impl Recorded {
    /// The number of redirects created, as the actions report it.
    pub(crate) fn count(&self) -> u32 {
        u32::try_from(self.outcome.created.len()).unwrap_or(u32::MAX)
    }

    /// One `RedirectCreated` per created redirect, origin `automatic`, with the meta of the action
    /// that wrote it: the events that follow the action's own event.
    pub(crate) fn events(&self, meta: &EventMeta) -> Vec<Box<dyn ContentEvent>> {
        self.created
            .iter()
            .map(|created| {
                Box::new(RedirectCreated {
                    meta: meta.clone(),
                    redirect: created.id,
                    site: created.site.clone(),
                    from: created.from.clone(),
                    origin: RedirectOrigin::Automatic,
                }) as Box<dyn ContentEvent>
            })
            .collect()
    }
}

/// [`record_path_changes`] with the time of the action that records them; no statement runs for
/// an empty list.
///
/// # Errors
///
/// The database errors of the statements.
pub(crate) async fn record_at(
    tx: &mut Tx,
    changes: &[RedirectChange],
    now: Timestamp,
) -> Result<Recorded, Error> {
    if changes.is_empty() {
        return Ok(Recorded::default());
    }
    let now = crate::clock::truncate_to_millis(now);
    tx.scope(async |tx| {
        let exec = tx.framework();
        let mut recorded = Recorded::default();
        for change in changes {
            recorded
                .outcome
                .removed
                .extend(remove_from(&exec, &change.site, &change.new_path).await?);
            let Some(old_path) = change.old_path.as_deref() else {
                continue;
            };
            if old_path == change.new_path {
                continue;
            }
            let id = write_from(&exec, change, old_path, now).await?;
            recorded.outcome.created.push(id);
            recorded.created.push(Created {
                id,
                site: change.site.clone(),
                from: old_path.to_owned(),
            });
        }
        Ok(recorded)
    })
    .await
}

/// Deletes the redirects of a site from a path and returns their ids; one indexed read when there
/// are none.
async fn remove_from(exec: &Exec<'_>, site: &str, path: &str) -> Result<Vec<RedirectId>, Error> {
    let ids = store::ids_from(exec, site, path).await?;
    for id in &ids {
        store::delete(exec, *id).await?;
    }
    Ok(ids)
}

/// Writes the automatic redirect of a change from `old_path` to its leaf: the stored redirect of
/// the site from that path changes in place, or a new one is inserted. Returns its id.
async fn write_from(
    exec: &Exec<'_>,
    change: &RedirectChange,
    old_path: &str,
    now: Timestamp,
) -> Result<RedirectId, Error> {
    let to = RedirectTarget::Leaf(change.leaf);
    if let Some(stored) = store::find_from(exec, &change.site, old_path).await? {
        let id = stored.id;
        store::update(
            exec,
            &Redirect {
                to,
                status: RedirectStatus::Permanent,
                origin: RedirectOrigin::Automatic,
                updated_at: now,
                ..stored
            },
        )
        .await?;
        return Ok(id);
    }
    let redirect = Redirect {
        id: RedirectId::new(),
        site: change.site.clone(),
        from: old_path.to_owned(),
        to,
        status: RedirectStatus::Permanent,
        origin: RedirectOrigin::Automatic,
        created_at: now,
        updated_at: now,
    };
    store::insert(exec, &redirect).await?;
    Ok(redirect.id)
}

/// Whether a localization answers its path on its site: in the tree, of a routable content type,
/// enabled and reachable there, with a path and a live version.
pub(crate) fn answers(schema: &SchemaDescription, summary: &LeafSummary) -> bool {
    summary.has_live && serves(schema, summary)
}

/// Whether a localization answers its path once it has a live version.
fn serves(schema: &SchemaDescription, summary: &LeafSummary) -> bool {
    summary.trashed_in.is_none()
        && summary.state == LocalizationState::Enabled
        && summary.reachable
        && summary.path.is_some()
        && schema
            .content_type(&summary.content_type)
            .is_some_and(|def| def.routable)
}

/// The redirect changes of the descendants of `leaf` among the path changes of a slug that took
/// effect: one per descendant that answers its path on its site, with its old and new path, in the
/// order of `changes`. The leaf itself is left out.
///
/// # Errors
///
/// The storage errors of the reads.
pub(crate) async fn descendants(
    tx: &mut Tx,
    leaf: LeafId,
    changes: &[PathChange],
) -> Result<Vec<RedirectChange>, Error> {
    let schema = std::sync::Arc::clone(&tx.shared().schema);
    let mut out = Vec::new();
    for change in changes.iter().filter(|change| change.leaf != leaf) {
        let Some(summary) = tx.head(change.leaf, &change.site).await? else {
            continue;
        };
        if answers(&schema, &summary) {
            out.push(RedirectChange {
                site: change.site.clone(),
                leaf: change.leaf,
                old_path: Some(change.old_path.clone()),
                new_path: change.new_path.clone(),
            });
        }
    }
    Ok(out)
}

/// The redirect change of a leaf that goes live on a site, as `PublishLeaf` and
/// `PublishScheduled` pass it: `before` is the localization before the action and `changes` the
/// path changes of a slug that took effect. `old_path` is the path the leaf answered before
/// (`None` without a live version), `new_path` the path it answers after. `None` when the leaf
/// answers no path after the publish (disabled there, or not routable).
pub(crate) fn published(
    schema: &SchemaDescription,
    before: &LeafSummary,
    changes: &[PathChange],
) -> Option<RedirectChange> {
    if !serves(schema, before) {
        return None;
    }
    let own = changes.iter().find(|change| change.leaf == before.id);
    let old = own
        .map(|change| change.old_path.clone())
        .or_else(|| before.path.clone())?;
    let new = own.map_or_else(|| old.clone(), |change| change.new_path.clone());
    Some(RedirectChange {
        site: before.site.clone(),
        leaf: before.id,
        old_path: answers(schema, before).then_some(old),
        new_path: new,
    })
}
