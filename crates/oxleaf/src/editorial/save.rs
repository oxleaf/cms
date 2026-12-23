//! What every write of a working draft shares: its output ([`LeafSaved`]), the localization it
//! targets and the state checks before it, the stamp of the write, the answer to a stale write,
//! and the save tier with the reference lookup.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::Status;
use super::lifecycle;
use super::refs::KnownTargets;
use crate::action::{ActionCx, Error, ErrorData, ErrorKind, Handle};
use crate::audit::ActorRef;
use crate::id::LeafId;
use crate::schema::{Applied, ApplyError, ContentTypeDef, Fields, Problem};
use crate::site::follow::SkippedSite;
use crate::site::tree::unknown_content_type;
use crate::storage::{
    Document, LeafSummary, Stamp, StampNames, StorageError, StorageRead as _, Tx, Variant, Version,
};

/// What a write of a working draft returns: the localization's state after the write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafSaved {
    /// The leaf whose working draft was written.
    pub leaf: LeafId,
    /// The handle of the site.
    pub site: String,
    /// The working draft's version after the write.
    pub version: Version,
    /// The revision the write appended or updated.
    pub revision: u32,
    /// The status of the leaf on the site after the write.
    pub status: Status,
    /// The working draft's slug.
    pub slug: String,
    /// The localization's current path.
    pub path: String,
    /// The other sites whose working draft the write changed: through a shared field, and the
    /// sites that follow this one for what following carries over.
    pub synced_sites: Vec<String>,
    /// The followers that could not take the change, each with the save-tier problems of its
    /// merged document; left out when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sync_skipped: Vec<SkippedSite>,
}

/// The localization a write of the working draft targets, in the tree or in the trash.
pub(super) struct Draft {
    pub(super) summary: LeafSummary,
    /// The working draft's document; `None` for a localization without one. For a leaf in the
    /// trash, the document of the revision its working draft points to, which holds the same
    /// content.
    pub(super) document: Option<Document>,
}

/// The localization of `leaf` on `site` that a write of its working draft targets.
///
/// # Errors
///
/// `NotFound` for an unknown site (`site`), and for a leaf that does not exist or is not in the
/// site's group (`leaf`); the storage errors of the reads.
pub(super) async fn draft_of(
    cx: &mut ActionCx<'_>,
    leaf: LeafId,
    site: &Handle,
) -> Result<Draft, Error> {
    if cx.sites().site(site).is_none() {
        return Err(Error::not_found("site", site.as_str()));
    }
    if let Some(stored) = cx.tx().load(leaf, site, Variant::Draft).await? {
        return Ok(Draft {
            summary: stored.summary,
            document: Some(stored.document),
        });
    }
    let Some(summary) = cx
        .tx()
        .localizations(leaf)
        .await?
        .into_iter()
        .find(|row| row.site == site.as_str())
    else {
        return Err(Error::not_found("leaf", leaf.to_string()));
    };
    let document = match (summary.trashed_in, summary.draft_revision) {
        (Some(_), Some(number)) => cx
            .tx()
            .revision(leaf, site, number)
            .await?
            .map(|revision| revision.document),
        _ => None,
    };
    Ok(Draft { summary, document })
}

/// [`draft_of`] for an action that writes the working draft: in a site group with a follower it
/// first takes the row locks of the leaf's localizations (`follow::lock_on`), so the draft it reads
/// is the draft that gets written.
///
/// # Errors
///
/// The errors of [`draft_of`]; the storage errors of the lock.
pub(super) async fn locked_draft_of(
    cx: &mut ActionCx<'_>,
    leaf: LeafId,
    site: &Handle,
) -> Result<Draft, Error> {
    if cx.sites().site(site).is_none() {
        return Err(Error::not_found("site", site.as_str()));
    }
    crate::site::follow::lock_on(cx.tx(), leaf, site).await?;
    draft_of(cx, leaf, site).await
}

/// The audit detail of the followers a sync skipped: their handles, or `None` when there are none.
pub(super) fn skipped_handles(skipped: &[SkippedSite]) -> Option<Vec<String>> {
    (!skipped.is_empty()).then(|| skipped.iter().map(|site| site.site.clone()).collect())
}

/// The checks of the target's state that every write of a working draft runs before it looks at
/// its input, in order: the leaf is not in the trash, it is enabled on the site, and `base` is the
/// working draft's version.
///
/// # Errors
///
/// `Trashed`, with who trashed the leaf and when; `Conflict` with reason `not_enabled` and details
/// `{ "site" }`; `StaleVersion` with
/// the current version, the last writer and the time of that write.
pub(super) async fn check_state(
    tx: &mut Tx,
    summary: &LeafSummary,
    leaf: LeafId,
    site: &str,
    base: Version,
) -> Result<(), Error> {
    if let Some(item) = summary.trashed_in {
        return Err(super::trash::trashed_leaf(tx, leaf, item).await);
    }
    if !lifecycle::enabled(summary) {
        return Err(Error::conflict(
            "not_enabled",
            json!({ "site": site }),
            format!("The leaf is not enabled on {site}."),
        ));
    }
    if summary.version != Some(base) {
        return Err(stale(summary, base));
    }
    Ok(())
}

/// A storage error of a checked write of the working draft: another writer that came first is
/// `StaleVersion` with the message of a stale write; any other error as storage reports it.
pub(super) fn refused(error: StorageError, base: Version) -> Error {
    match error {
        StorageError::Stale {
            current,
            actor,
            names,
            at,
        } => stale_version(current, crate::storage::actor_ref(actor, &names), at, base),
        error => Error::from(error),
    }
}

/// The `StaleVersion` error of a write based on `base`: the current version, the last writer and
/// the time of that write, with the message an agent reads to retry.
fn stale(summary: &LeafSummary, base: Version) -> Error {
    match (
        summary.version,
        summary.draft_actor,
        summary.draft_updated_at,
    ) {
        (Some(current), Some(actor), Some(at)) => stale_version(
            current,
            crate::storage::actor_ref(actor, &summary.draft_actor_names),
            at,
            base,
        ),
        _ => Error::new(
            ErrorKind::Internal,
            format!(
                "the working draft of {} on {} has no version or stamp",
                summary.id, summary.site
            ),
            ErrorData::None,
        ),
    }
}

fn stale_version(
    current: Version,
    actor: ActorRef,
    at: laravel::time::Timestamp,
    base: Version,
) -> Error {
    Error::new(
        ErrorKind::StaleVersion,
        format!(
            "The working draft is at version {current}, not {base}. Read the leaf again and \
             retry with base_version {current}."
        ),
        ErrorData::StaleVersion {
            current_version: current,
            actor,
            at,
        },
    )
}

/// The stamp of the action's writes: its actor with the names it has now, its source and the
/// dispatch's now.
///
/// # Errors
///
/// The storage errors of the reads of the names.
pub(crate) async fn stamp(cx: &mut ActionCx<'_>) -> Result<Stamp, Error> {
    let actor = *cx.principal().actor();
    let source = cx.principal().source().into();
    let at = cx.now();
    let stamped = crate::storage::stamp_actor(actor)?;
    let by = crate::action::actor_ref(cx.tx(), actor).await?;
    Ok(Stamp {
        actor: stamped,
        source,
        at,
        names: StampNames {
            user: by.user,
            name: by.name,
            token_name: by.token_name,
        },
    })
}

/// The save tier of a write's `fields`, run inside the transaction: `apply` of `input` over
/// `stored` (`None` for a new document) with the reference lookup of `site`, and the references
/// in `input` into another site group (`check_reference_groups`). The lookups are batched.
///
/// Returns the document to store, or every save-tier problem in document order: for one
/// top-level field the problems of `apply` before the reference into another group.
///
/// # Errors
///
/// `InvalidInput` (`unknown_content_type`) for a content type the schema description does not
/// know; `NotFound` for an unknown site; the storage errors of the reads.
pub(crate) async fn save_tier(
    tx: &mut Tx,
    content_type: &str,
    site: &str,
    stored: Option<&Fields>,
    input: &Fields,
    posters: Option<&mut crate::embed::Posters>,
) -> Result<Result<Applied, Vec<Problem>>, Error> {
    let shared = tx.shared();
    let schema = &shared.schema;
    let Some(def) = schema.content_type(content_type) else {
        return Err(unknown_content_type(content_type));
    };
    let Some(group) = shared.sites.group_of(site) else {
        return Err(Error::not_found("site", site));
    };
    let (mut input, references, embeds) = schema.prepare_input(def, input);
    // Restoring and translating take their metadata from a stored document.
    if let Some(posters) = posters
        && !embeds.is_empty()
    {
        let before = stored.map(|stored| schema.embed_fields(def, stored));
        posters
            .prepare(
                input.to_mut(),
                &embeds,
                stored,
                before.as_deref().unwrap_or_default(),
            )
            .await?;
    }
    let known = KnownTargets::load(&*tx, site, &references).await?;
    let known = tx
        .scope(async |tx| known.with_assets(&tx.framework(), &references).await)
        .await?;
    let applied = schema.apply(content_type, stored, &input, &known);
    let other_group = crate::site::check_reference_groups(tx, group.handle(), &references).await?;
    match applied {
        Ok(applied) if other_group.is_empty() => Ok(Ok(applied)),
        Ok(_) => Ok(Err(other_group)),
        Err(ApplyError::Invalid(mut problems)) => {
            problems.extend(other_group);
            Ok(Err(in_document_order(def, problems)))
        }
        Err(ApplyError::Schema(_)) => Err(unknown_content_type(content_type)),
    }
}

/// Problems by the place of their top-level field in the content type: a key that is no field
/// first (as `apply` reports them), the document itself last. The sort is stable, so the problems
/// of one field keep their order.
pub(super) fn in_document_order(def: &ContentTypeDef, mut problems: Vec<Problem>) -> Vec<Problem> {
    problems.sort_by_key(|problem| match problem.path.segments().next() {
        None => usize::MAX,
        Some(first) => def
            .fields
            .iter()
            .position(|field| field.handle == first)
            .map_or(0, |index| index + 1),
    });
    problems
}
