//! What every write of a working draft shares: its output ([`LeafSaved`]), the stamp of the
//! write, the save tier with the reference lookup, and the revision it appends.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::Status;
use super::refs::KnownTargets;
use crate::action::{ActionCx, Actor, Error};
use crate::id::{LeafId, RevisionId};
use crate::schema::{Applied, ApplyError, ContentTypeDef, Fields, Problem};
use crate::site::tree::unknown_content_type;
use crate::storage::{DocKind, NewRevision, Stamp, StampActor, StampNames, Tx, Version};

/// What a write of a working draft returns: the localization's state after the write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LeafSaved {
    pub leaf: LeafId,
    pub site: String,
    /// The working draft's version after the write.
    pub version: Version,
    /// The revision the write appended or updated.
    pub revision: u32,
    pub status: Status,
    /// The working draft's slug.
    pub slug: String,
    /// The localization's current path.
    pub path: String,
    /// The other sites whose working draft the write changed through a shared field.
    pub synced_sites: Vec<String>,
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
    let by = crate::action::actor_ref(cx.tx(), actor).await?;
    Ok(Stamp {
        actor: match actor {
            Actor::User { user } => StampActor::User(user),
            Actor::Token { token, .. } => StampActor::Token(token),
            Actor::System => StampActor::System,
        },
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
) -> Result<Result<Applied, Vec<Problem>>, Error> {
    let shared = tx.shared();
    let schema = &shared.schema;
    let Some(def) = schema.content_type(content_type) else {
        return Err(unknown_content_type(content_type));
    };
    let Some(group) = shared.sites.group_of(site) else {
        return Err(Error::not_found("site", site));
    };
    let references = schema
        .references(content_type, input)
        .map_err(|_| unknown_content_type(content_type))?;
    let known = KnownTargets::load(&*tx, site, &references).await?;
    let applied = schema.apply(content_type, stored, input, &known);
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

/// Appends a revision with the working draft's document to a localization: the event, its detail
/// (`{}` when there is none), the stamp and the autosave run. The working draft then points to it.
/// Returns its number.
///
/// # Errors
///
/// The storage errors of the write.
pub(crate) async fn record_revision(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    event: &str,
    detail: Value,
    stamp: &Stamp,
    autosave_run: Option<Uuid>,
) -> Result<u32, Error> {
    Ok(tx
        .append_revision(
            leaf,
            site,
            NewRevision {
                id: RevisionId::new(),
                event: event.to_owned(),
                from: DocKind::Draft,
                details: Some(detail),
                autosave_run,
                stamp: stamp.clone(),
            },
        )
        .await?)
}

/// Problems by the place of their top-level field in the content type: a key that is no field
/// first (as `apply` reports them), the document itself last. The sort is stable, so the problems
/// of one field keep their order.
fn in_document_order(def: &ContentTypeDef, mut problems: Vec<Problem>) -> Vec<Problem> {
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
