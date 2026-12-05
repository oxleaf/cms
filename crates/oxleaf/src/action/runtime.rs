//! What the dispatcher and the read registry share: the app's services, built once at boot, and
//! the checks every dispatch and every read starts with.

use std::sync::Arc;

use super::error::INTERNAL_MESSAGE;
use super::{Actor, Error, ErrorData, ErrorKind, Principal, Source};
use crate::audit::{ActorKind, ActorRef, AuditLog};
use crate::auth::{Access, UserStatus};
use crate::clock::Clock;
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;
use crate::storage::{Reader, Storage, Tx};

/// The services an action or a read runs with. `OxleafServiceProvider` builds one per app.
pub(crate) struct Runtime {
    pub(crate) storage: Arc<dyn Storage>,
    pub(crate) access: Arc<Access>,
    pub(crate) audit: Arc<AuditLog>,
    pub(crate) schema: Arc<SchemaDescription>,
    pub(crate) sites: Arc<SiteRegistry>,
    pub(crate) clock: Arc<dyn Clock>,
    /// Committed state, outside any transaction: the actor's status.
    pub(crate) reader: Reader,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime").finish_non_exhaustive()
    }
}

impl Runtime {
    /// Whether the principal may run anything at all (docs/spec/architecture.md 5.10,
    /// harness.md AC-HARN-35): a user actor, and the owner of a token actor, must be `active`.
    /// The `system` actor passes, and so does a principal with the source `scheduler`, which is
    /// not authorized again when its job runs (actions.md 2.3 rule 4).
    ///
    /// # Errors
    ///
    /// `Unauthenticated` for a user who is invited, deactivated or unknown; the storage errors of
    /// the read.
    pub(crate) async fn authenticate(&self, principal: &Principal) -> Result<(), Error> {
        let user = match (*principal.actor(), principal.source()) {
            (Actor::System, _) | (_, Source::Scheduler) => return Ok(()),
            (Actor::User { user } | Actor::Token { owner: user, .. }, _) => user,
        };
        match crate::auth::store::user_status_in(&mut self.reader.exec(), user).await? {
            Some(UserStatus::Active) => Ok(()),
            _ => Err(Error::new(
                ErrorKind::Unauthenticated,
                "The principal is not authenticated.",
                ErrorData::None,
            )),
        }
    }
}

/// The user-only check (actions.md 2.3 rule 2, 3.4 step 3): an operation marked user only is
/// refused for every agent token, on every source, before `Access` is asked.
///
/// # Errors
///
/// `PermissionDenied` with `reason: "user_only"`.
pub(crate) fn user_only(
    user_only: bool,
    operation: &str,
    principal: &Principal,
) -> Result<(), Error> {
    if user_only && matches!(principal.actor(), Actor::Token { .. }) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            format!("{operation} is for users only; an agent token may not run it."),
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: Some("user_only".to_owned()),
            },
        ));
    }
    Ok(())
}

/// The error a client sees: an `internal` error carries the message `Internal error.` and no
/// payload, and its cause goes to the framework's log (actions.md 4.2).
pub(crate) fn conceal(error: Error) -> Error {
    if error.kind != ErrorKind::Internal {
        return error;
    }
    if error.message != INTERNAL_MESSAGE {
        laravel::report(laravel::Error::msg(format!(
            "oxleaf: internal error: {}",
            error.message
        )));
    }
    Error::internal()
}

/// The actor of a principal as a record names it: with the names it has now, read through `tx`,
/// so a change the action itself made to the actor's name is seen (editorial-access.md 2.4,
/// AC-AUDLOG-15).
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn actor_ref(tx: &mut Tx, actor: Actor) -> Result<ActorRef, Error> {
    Ok(match actor {
        Actor::User { user } => ActorRef {
            kind: ActorKind::User,
            user: Some(user),
            name: crate::auth::store::user_name(tx, user).await?,
            token: None,
            token_name: None,
        },
        // The token's own name comes from the token store, which the agent token slice (S-09)
        // builds; until then a token actor is named by its owner only.
        Actor::Token { token, owner } => ActorRef {
            kind: ActorKind::Token,
            user: Some(owner),
            name: crate::auth::store::user_name(tx, owner).await?,
            token: Some(token),
            token_name: None,
        },
        Actor::System => ActorRef {
            kind: ActorKind::System,
            user: None,
            name: None,
            token: None,
            token_name: None,
        },
    })
}
