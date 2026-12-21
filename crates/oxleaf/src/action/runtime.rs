//! What the dispatcher and the read registry share: the app's services, built once at boot, and
//! the checks every dispatch and every read starts with.

use std::sync::Arc;

use super::{Actor, Error, ErrorData, ErrorKind, Principal, Source};
use crate::asset::AssetSettings;
use crate::audit::{ActorKind, ActorRef, AuditLog};
use crate::auth::token::TokenRecord;
use crate::auth::{Access, UserStatus};
use crate::clock::Clock;
use crate::delivery::Delivery;
use crate::editorial::presence::PresenceStore;
use crate::install::OxleafConfig;
use crate::schema::SchemaDescription;
use crate::site::SiteRegistry;
use crate::storage::{Reader, Storage, Tx};

/// The services an action or a read runs with: one per app, a singleton of its container.
pub(crate) struct Runtime {
    pub(crate) storage: Arc<dyn Storage>,
    pub(crate) access: Arc<Access>,
    pub(crate) audit: Arc<AuditLog>,
    pub(crate) schema: Arc<SchemaDescription>,
    pub(crate) sites: Arc<SiteRegistry>,
    pub(crate) delivery: Arc<Delivery>,
    pub(crate) clock: Arc<dyn Clock>,
    /// Reads on the default connection without a `Tx`: the actor's status.
    pub(crate) reader: Reader,
    /// Who has which leaf open: what `presence_poll` records and lists.
    pub(crate) presence: PresenceStore,
    /// The asset settings the app booted with.
    pub(crate) assets: Arc<AssetSettings>,
    /// The registered extensions.
    pub(crate) extensions: Arc<super::Extensions>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime").finish_non_exhaustive()
    }
}

/// What actions and reads run with: the app's storage, permission evaluation, audit log and clock,
/// a reader of its default connection, the presence store with the app's poll interval, and the
/// asset settings.
#[laravel::container::singleton]
#[allow(
    clippy::too_many_arguments,
    reason = "the container injects each service the runtime holds"
)]
async fn runtime(
    storage: Arc<dyn Storage>,
    access: Arc<Access>,
    audit: Arc<AuditLog>,
    schema: Arc<SchemaDescription>,
    sites: Arc<SiteRegistry>,
    delivery: Arc<Delivery>,
    clock: Arc<dyn Clock>,
    assets: Arc<AssetSettings>,
    extensions: Arc<super::Extensions>,
    container: laravel::container::Container,
) -> laravel::Result<Runtime> {
    let reader = crate::install::storage_reader(&container).await?;
    let poll_interval_ms = container
        .config()
        .section::<OxleafConfig>()
        .poll_interval_ms;
    let presence = PresenceStore::new(Arc::clone(&storage), poll_interval_ms);
    Ok(Runtime {
        storage,
        access,
        audit,
        schema,
        sites,
        delivery,
        clock,
        reader,
        presence,
        assets,
        extensions,
    })
}

impl Runtime {
    /// Whether the principal may run anything at all: a user actor, and the owner of a token actor,
    /// must be `active`, and a token actor's token must still exist and not be expired at the app
    /// clock's now. The `system` actor passes, and so does a principal with the source `scheduler`,
    /// which is not authorized again when its job runs. An extension's own actor is code, not a
    /// person: it passes, and what it may do is bounded by step 3 and `Access`.
    ///
    /// Returns the token row of a token actor, which the dispatch or read then runs with
    /// (`oxleaf::auth::with_loaded_token`), so the token is read once per dispatch.
    ///
    /// # Errors
    ///
    /// `Unauthenticated` for a user who is invited, deactivated or unknown, and for a token that
    /// is revoked, unknown or expired, always with the same message; the storage errors of the
    /// reads.
    pub(crate) async fn authenticate(
        &self,
        principal: &Principal,
    ) -> Result<Option<TokenRecord>, Error> {
        let (user, token) = match (*principal.actor(), principal.source()) {
            (Actor::System | Actor::Extension { .. }, _) | (_, Source::Scheduler) => {
                return Ok(None);
            }
            (Actor::User { user }, _) => (user, None),
            (Actor::Token { token, owner }, _) => (owner, Some(token)),
        };
        let mut exec = self.reader.exec();
        let record = match token {
            Some(token) => {
                let now = crate::clock::truncate_to_millis(self.clock.now());
                match crate::auth::token::get_in(&mut exec, token).await? {
                    Some(record) if record.owner == user && now < record.expires_at => Some(record),
                    _ => return Err(not_authenticated()),
                }
            }
            None => None,
        };
        match crate::auth::store::user_status_in(&mut exec, user).await? {
            Some(UserStatus::Active) => Ok(record),
            _ => Err(not_authenticated()),
        }
    }
}

/// The one answer to a principal that may not run anything; it never says why.
fn not_authenticated() -> Error {
    Error::new(
        ErrorKind::Unauthenticated,
        "The principal is not authenticated.",
        ErrorData::None,
    )
}

/// Step 3, before `Access` is asked: an operation marked user only is refused for every agent token
/// and every extension's own actor, on every source; and an extension's own actor runs only the
/// operations of its namespace (`namespace` is `None` for Oxleaf's own operations and the test
/// actions).
///
/// # Errors
///
/// `PermissionDenied` with `reason: "user_only"`, then with `reason: "extension_scope"`.
pub(crate) fn user_only(
    user_only: bool,
    operation: &str,
    namespace: Option<&str>,
    principal: &Principal,
) -> Result<(), Error> {
    let denied = |message: String, reason: &str| {
        Error::new(
            ErrorKind::PermissionDenied,
            message,
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: Some(reason.to_owned()),
            },
        )
    };
    match principal.actor() {
        Actor::Token { .. } if user_only => Err(denied(
            format!("{operation} is for users only; an agent token may not run it."),
            "user_only",
        )),
        Actor::Extension { namespace: own } if user_only => Err(denied(
            format!("{operation} is for users only; the extension {own} may not run it."),
            "user_only",
        )),
        Actor::Extension { namespace: own } if namespace != Some(*own) => Err(denied(
            format!(
                "{operation} is not an operation of the extension {own}; it runs only its own \
                 actions and reads."
            ),
            "extension_scope",
        )),
        _ => Ok(()),
    }
}

/// The error a client sees: an `internal` error carries the message `Internal error.` and no
/// payload, and its cause goes to the framework's log.
pub(crate) fn conceal(error: Error) -> Error {
    error.concealed()
}

/// The actor of a principal as a record names it: with the names it has now, read through `tx`, so
/// a change the action itself made to the actor's name is seen.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn actor_ref(tx: &mut Tx, actor: Actor) -> Result<ActorRef, Error> {
    Ok(match actor {
        Actor::User { user } => ActorRef {
            namespace: None,
            kind: ActorKind::User,
            user: Some(user),
            name: crate::auth::store::user_name(tx, user).await?,
            token: None,
            token_name: None,
        },
        // The token's name comes from the token store; a token that is gone has none left.
        Actor::Token { token, owner } => ActorRef {
            namespace: None,
            kind: ActorKind::Token,
            user: Some(owner),
            name: crate::auth::store::user_name(tx, owner).await?,
            token: Some(token),
            token_name: crate::auth::token::get(tx, token)
                .await?
                .map(|record| record.name),
        },
        Actor::System => ActorRef {
            namespace: None,
            kind: ActorKind::System,
            user: None,
            name: None,
            token: None,
            token_name: None,
        },
        Actor::Extension { namespace } => ActorRef {
            namespace: Some(namespace.to_owned()),
            kind: ActorKind::Extension,
            user: None,
            name: None,
            token: None,
            token_name: None,
        },
    })
}
