//! Revisions: the numbered copies of a localization's working draft, the one function that records
//! them, and the reads `revision_list` (every revision of a localization, without documents) and
//! `revision_get` (one revision with its document).
//!
//! Numbers run per leaf per site from 1 without gaps. A revision is never changed after it is
//! written, except the newest revision of an autosave run, which a later save of the same run
//! updates in place.

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::read::{VIEW, site_of};
use crate::action::{Error, ErrorData, ErrorKind, Handle, Read, ReadCx, ReadMeta, Source};
use crate::audit::{ActorKind, ActorRef};
use crate::auth::LeafAction;
use crate::id::{LeafId, RevisionId};
use crate::schema::Fields;
use crate::storage::{
    DocKind, LeafSummary as Stored, NewRevision, RevisionMeta, Stamp, StampActor, StampNames,
    StorageRead, Tx,
};

/// The event that created a revision. Its wire form is lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RevisionEvent {
    /// A new working draft: a created leaf, or a localization enabled with an empty document.
    Created,
    /// A save of the working draft, also the shared-field sync that a save on another site causes.
    Updated,
    /// The working draft went live.
    Published,
    /// The live version was taken offline.
    Unpublished,
    /// A scheduled publish took its snapshot.
    Scheduled,
    /// An earlier revision became the working draft again.
    Restored,
    /// A document copied from another site: a translation, or a localization enabled from a copy.
    Copied,
}

impl RevisionEvent {
    const ALL: [RevisionEvent; 7] = [
        RevisionEvent::Created,
        RevisionEvent::Updated,
        RevisionEvent::Published,
        RevisionEvent::Unpublished,
        RevisionEvent::Scheduled,
        RevisionEvent::Restored,
        RevisionEvent::Copied,
    ];

    /// The wire form: `created`, `updated`, `published`, `unpublished`, `scheduled`, `restored` or
    /// `copied`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            RevisionEvent::Created => "created",
            RevisionEvent::Updated => "updated",
            RevisionEvent::Published => "published",
            RevisionEvent::Unpublished => "unpublished",
            RevisionEvent::Scheduled => "scheduled",
            RevisionEvent::Restored => "restored",
            RevisionEvent::Copied => "copied",
        }
    }

    /// The event of a wire form, or `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<RevisionEvent> {
        Self::ALL.into_iter().find(|event| event.as_str() == text)
    }
}

/// Records a revision of the working draft of `leaf` on `site` inside the caller's transaction:
/// the event, its detail (`{}` when there is none), the actor with the names it has now, the
/// channel, and the app clock's now as its time. The working draft then points to the revision.
/// Returns the revision's number.
///
/// This is the one way to add a revision. A module that writes a working draft on behalf of the
/// editorial workflow calls it after the write, in the same transaction.
///
/// With an `autosave_run`, the save joins the newest revision instead of appending one when the
/// working draft points to it, neither the live version nor the scheduled snapshot does, and it
/// was written by the same run and the same actor; its number stays and its document and time
/// become the save's. The pointers are read when the function is called: a write of the working
/// draft clears the draft's pointer, so a save recorded after such a write appends.
///
/// # Errors
///
/// - `Internal` for an actor whose members do not fit its kind (a user without `user`, a token
///   without `token`).
/// - The storage errors of the write: `NotFound` for a leaf without a working draft on `site`.
#[allow(
    clippy::too_many_arguments,
    reason = "the caller decides every member of the revision"
)]
pub async fn record_revision(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    event: RevisionEvent,
    detail: Value,
    actor: &ActorRef,
    source: Source,
    autosave_run: Option<Uuid>,
) -> Result<u32, Error> {
    let stamp = Stamp {
        actor: stamp_actor(actor)?,
        source: source.into(),
        at: tx.shared().clock.now(),
        names: StampNames {
            user: actor.user,
            name: actor.name.clone(),
            token_name: actor.token_name.clone(),
        },
    };
    // Only a save of an autosave run can join an existing revision; the pointers are read for it.
    let before = match autosave_run {
        Some(_) => tx
            .head(leaf, site)
            .await?
            .map(|head| Pointers::of(&head))
            .unwrap_or_default(),
        None => Pointers::default(),
    };
    let recorded = record(
        tx,
        leaf,
        site,
        Record {
            id: RevisionId::new(),
            event,
            detail,
            stamp: &stamp,
            autosave_run,
            before,
        },
    )
    .await?;
    Ok(recorded.number)
}

/// The revision pointers of a localization as they were before its working draft was written:
/// the numbers its working draft, live version and scheduled snapshot pointed to, and its newest
/// revision's number (0 without one). A write of the working draft clears the draft's pointer,
/// so whether a save joins the newest revision is decided on these. The default holds no
/// pointer: a save on it never joins a revision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pointers {
    pub(crate) draft: Option<u32>,
    pub(crate) live: Option<u32>,
    pub(crate) scheduled: Option<u32>,
    pub(crate) newest: u32,
}

impl Pointers {
    /// The pointers of a localization as storage returned it.
    pub(crate) fn of(summary: &Stored) -> Pointers {
        Pointers {
            draft: summary.draft_revision,
            live: summary.live_revision,
            scheduled: summary.scheduled_revision,
            newest: summary.last_revision,
        }
    }
}

/// A revision for [`record`] to record.
#[derive(Debug)]
pub(crate) struct Record<'a> {
    /// The new revision's identifier: random, or a seed's fixed one.
    pub(crate) id: RevisionId,
    pub(crate) event: RevisionEvent,
    /// `{}` when the event has none.
    pub(crate) detail: Value,
    /// Who wrote, through which channel, and the time of the write.
    pub(crate) stamp: &'a Stamp,
    pub(crate) autosave_run: Option<Uuid>,
    /// The localization's pointers before its working draft was written.
    pub(crate) before: Pointers,
}

/// What [`record`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Recorded {
    /// The number of the revision the working draft now points to.
    pub(crate) number: u32,
    /// The save joined the newest revision of its autosave run instead of appending one.
    pub(crate) coalesced: bool,
}

/// Records a revision of the working draft of `leaf` on `site`: the core behind
/// [`record_revision`], for the crate's own writers, which also choose the revision's identifier
/// and the time of the write and need to know whether the save joined an existing revision.
///
/// A save of an autosave run joins the run's revision when, on the pointers of `record.before`,
/// the working draft pointed to the newest revision, neither the live version nor the scheduled
/// snapshot points to it, and that revision was written by the same run and by the same actor
/// (kind, user and token). The joined revision keeps its number, identifier, event, detail and
/// actor; its document becomes the working draft as it is in `tx` and its time the stamp's, and
/// the working draft points to it again. Every other save appends a revision that copies the
/// working draft, with the event, detail, stamp and autosave run of `record`; the working draft
/// then points to it. Only a save of a run reads the newest revision.
///
/// # Errors
///
/// The storage errors of the reads and writes.
pub(crate) async fn record(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    record: Record<'_>,
) -> Result<Recorded, Error> {
    if let Some(run) = record.autosave_run
        && let Some(joined) = run_revision(tx, leaf, site, run, record.stamp, record.before).await?
    {
        tx.replace_revision(joined.id, DocKind::Draft, record.stamp.clone())
            .await?;
        tx.set_revision_pointer(leaf, site, DocKind::Draft, Some(joined.number))
            .await?;
        return Ok(Recorded {
            number: joined.number,
            coalesced: true,
        });
    }

    let number = tx
        .append_revision(
            leaf,
            site,
            NewRevision {
                id: record.id,
                event: record.event.as_str().to_owned(),
                from: DocKind::Draft,
                details: Some(record.detail),
                autosave_run: record.autosave_run,
                stamp: record.stamp.clone(),
            },
        )
        .await?;
    Ok(Recorded {
        number,
        coalesced: false,
    })
}

/// The revision a save of the autosave run `run` by the actor of `stamp` joins, or `None` when it
/// appends: the newest revision, when the working draft pointed to it before the write, neither
/// the live version nor the scheduled snapshot points to it, and it holds the same run and actor.
/// The pointers decide first, so the revision is read only when they allow joining it; the read
/// also confirms that no revision was added since the pointers were read.
///
/// # Errors
///
/// The storage errors of the read.
async fn run_revision(
    tx: &mut Tx,
    leaf: LeafId,
    site: &str,
    run: Uuid,
    stamp: &Stamp,
    before: Pointers,
) -> Result<Option<RevisionMeta>, Error> {
    let newest = before.newest;
    let draft_is_newest = newest > 0 && before.draft == Some(newest);
    let copied = before.live == Some(newest) || before.scheduled == Some(newest);
    if !draft_is_newest || copied {
        return Ok(None);
    }
    let Some(meta) = tx.newest_revision(leaf, site).await? else {
        return Ok(None);
    };
    let still_newest = meta.number == newest;
    let same_run = meta.autosave_run == Some(run);
    let same_actor = meta.actor == stamp.actor && meta.actor_names.user == stamp.names.user;
    Ok((still_newest && same_run && same_actor).then_some(meta))
}

/// The stored actor of an `ActorRef`.
fn stamp_actor(actor: &ActorRef) -> Result<StampActor, Error> {
    match (actor.kind, actor.user, actor.token) {
        (ActorKind::User, Some(user), _) => Ok(StampActor::User(user)),
        (ActorKind::Token, _, Some(token)) => Ok(StampActor::Token(token)),
        (ActorKind::System, _, _) => Ok(StampActor::System),
        (kind, _, _) => Err(Error::new(
            ErrorKind::Internal,
            format!("an actor of kind {kind:?} without its identifier cannot write a revision"),
            ErrorData::None,
        )),
    }
}

/// The input of `revision_list`: one leaf on one site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionList {
    /// The leaf whose revisions to list.
    pub leaf: LeafId,
    /// The handle of the site of the localization.
    pub site: Handle,
}

/// The input of `revision_get`: one revision of a leaf on a site, by its number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionGet {
    /// The leaf whose revision to read.
    pub leaf: LeafId,
    /// The handle of the site of the localization.
    pub site: Handle,
    /// The revision's number, from 1.
    #[schemars(range(min = 1))]
    pub revision: u32,
}

/// What `revision_list` returns: every revision of the localization, the highest number first.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct RevisionItems {
    /// The revisions, the highest number first.
    pub items: Vec<RevisionRow>,
}

/// One revision of a localization, without its document.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct RevisionRow {
    /// The revision's identifier.
    pub id: RevisionId,
    /// From 1, per leaf per site, without gaps.
    pub number: u32,
    /// The event that created the revision.
    pub event: RevisionEvent,
    /// The event's data; `{}` when it has none.
    pub detail: Value,
    /// When the revision was written; for an autosave run, its latest save.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub at: Timestamp,
    /// The actor with the names it had when the revision was written.
    pub actor: ActorRef,
    /// The channel the revision's write came through.
    pub source: Source,
    /// The working draft holds this revision's content.
    pub is_draft: bool,
    /// The live version holds this revision's content.
    pub is_live: bool,
    /// The scheduled snapshot holds this revision's content.
    pub is_scheduled: bool,
}

/// What `revision_get` returns: the row of `revision_list` and the revision's document.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct RevisionDetail {
    /// The revision's identifier.
    pub id: RevisionId,
    /// From 1, per leaf per site, without gaps.
    pub number: u32,
    /// The event that created the revision.
    pub event: RevisionEvent,
    /// The event's data; `{}` when it has none.
    pub detail: Value,
    /// When the revision was written; for an autosave run, its latest save.
    #[serde(serialize_with = "crate::time::serialize")]
    #[schemars(with = "crate::time::WireTime")]
    pub at: Timestamp,
    /// The actor with the names it had when the revision was written.
    pub actor: ActorRef,
    /// The channel the revision's write came through.
    pub source: Source,
    /// The working draft holds this revision's content.
    pub is_draft: bool,
    /// The live version holds this revision's content.
    pub is_live: bool,
    /// The scheduled snapshot holds this revision's content.
    pub is_scheduled: bool,
    /// The read form of the revision's document, as `leaf_get` returns a working draft: exactly
    /// the fields of the content type, defaults filled.
    pub fields: Fields,
    /// The revision's slug.
    pub slug: String,
}

/// `revision_list`: `view` on the leaf on the site.
impl Read for RevisionList {
    type Output = RevisionItems;
    const META: ReadMeta = ReadMeta {
        name: "revision_list",
        struct_name: "RevisionList",
        title: "List the revisions of a leaf",
        description: "Lists every revision of a leaf on one site, the highest number first: its \
                      number, event and detail, when and by whom it was written and through \
                      which channel, and whether the working draft, the live version or the \
                      scheduled snapshot holds it.",
        needs: VIEW,
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<RevisionItems, Error> {
        let head = localization(cx, self.leaf, &self.site).await?;
        let items = cx
            .storage()
            .revisions(self.leaf, &head.site)
            .await?
            .iter()
            .map(|meta| row_of(&head, meta))
            .collect::<Result<_, _>>()?;
        Ok(RevisionItems { items })
    }
}

/// `revision_get`: `view` on the leaf on the site.
impl Read for RevisionGet {
    type Output = RevisionDetail;
    const META: ReadMeta = ReadMeta {
        name: "revision_get",
        struct_name: "RevisionGet",
        title: "Get a revision",
        description: "Returns one revision of a leaf on one site by its number: the members of \
                      revision_list with the revision's fields and slug.",
        needs: VIEW,
        user_only: false,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<RevisionDetail, Error> {
        if self.revision == 0 {
            return Err(Error::invalid_input(
                "/revision",
                "range",
                "Revisions are numbered from 1.",
            ));
        }
        let head = localization(cx, self.leaf, &self.site).await?;
        let revision = cx
            .storage()
            .revision(self.leaf, &head.site, self.revision)
            .await?
            .ok_or_else(|| Error::not_found("revision", self.revision.to_string()))?;
        let row = row_of(&head, &revision.meta)?;
        let stored = revision.document.fields;
        let fields = cx
            .schema()
            .read(&head.content_type, &stored)
            .unwrap_or(stored);
        Ok(RevisionDetail {
            id: row.id,
            number: row.number,
            event: row.event,
            detail: row.detail,
            at: row.at,
            actor: row.actor,
            source: row.source,
            is_draft: row.is_draft,
            is_live: row.is_live,
            is_scheduled: row.is_scheduled,
            fields,
            slug: revision.document.slug,
        })
    }
}

/// The localization whose revisions a read returns, after the checks every read of one leaf on one
/// site runs: the site exists, the leaf exists outside the trash and in the site's group, and the
/// principal may view it there.
///
/// # Errors
///
/// `NotFound` for an unknown site (`site`), and for a leaf that does not exist, is in the trash or
/// is not in the site's group (`leaf`); `PermissionDenied` without `view`; the storage errors of
/// the read.
async fn localization(cx: &ReadCx<'_>, leaf: LeafId, site: &Handle) -> Result<Stored, Error> {
    let site = site_of(cx, site)?;
    let head = cx
        .storage()
        .head(leaf, site.handle())
        .await?
        .filter(|head| head.trashed_in.is_none())
        .ok_or_else(|| Error::not_found("leaf", leaf.to_string()))?;
    cx.access()
        .leaf(cx.principal(), LeafAction::View, leaf, site.handle())
        .await?;
    Ok(head)
}

/// The row of a stored revision of the localization `head`.
fn row_of(head: &Stored, meta: &RevisionMeta) -> Result<RevisionRow, Error> {
    let event = RevisionEvent::from_wire(&meta.event).ok_or_else(|| {
        Error::new(
            ErrorKind::Internal,
            format!(
                "revision {} of {} on {} has the unknown event {:?}",
                meta.number, head.id, head.site, meta.event
            ),
            ErrorData::None,
        )
    })?;
    let detail = match &meta.details {
        Some(Value::Null) | None => json!({}),
        Some(detail) => detail.clone(),
    };
    Ok(RevisionRow {
        id: meta.id,
        number: meta.number,
        event,
        detail,
        at: meta.created_at,
        actor: crate::storage::actor_ref(meta.actor, &meta.actor_names),
        source: meta.source.into(),
        is_draft: head.draft_revision == Some(meta.number),
        is_live: head.live_revision == Some(meta.number),
        is_scheduled: head.scheduled_revision == Some(meta.number),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_form_is_lowercase() {
        for event in RevisionEvent::ALL {
            let json = serde_json::to_value(event).expect("serializes");
            assert_eq!(json, Value::from(event.as_str()));
            assert_eq!(RevisionEvent::from_wire(event.as_str()), Some(event));
        }
        assert_eq!(
            RevisionEvent::ALL.map(RevisionEvent::as_str),
            [
                "created",
                "updated",
                "published",
                "unpublished",
                "scheduled",
                "restored",
                "copied"
            ]
        );
        assert_eq!(RevisionEvent::from_wire("Created"), None);
    }

    #[test]
    fn an_actor_without_its_identifier_writes_no_revision() {
        let user = ActorRef {
            namespace: None,
            kind: ActorKind::User,
            user: None,
            name: Some("Nobody".to_owned()),
            token: None,
            token_name: None,
        };
        let token = ActorRef {
            namespace: None,
            kind: ActorKind::Token,
            ..user.clone()
        };
        for actor in [user, token] {
            let error = stamp_actor(&actor).expect_err("no identifier");
            assert_eq!(error.kind, ErrorKind::Internal);
        }
        let system = ActorRef {
            namespace: None,
            kind: ActorKind::System,
            user: None,
            name: None,
            token: None,
            token_name: None,
        };
        assert_eq!(stamp_actor(&system).expect("system"), StampActor::System);
    }
}
