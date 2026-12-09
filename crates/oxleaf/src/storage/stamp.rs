//! The stamp of a write: who and when.

use laravel::time::Timestamp;
use uuid::Uuid;

use crate::action::{Actor, Error, ErrorData, ErrorKind};
use crate::audit::{ActorKind, ActorRef};
use crate::id::{TokenId, UserId};

/// Who wrote, from where, and when. Storage never reads a clock: the dispatcher fills `at` from
/// the app clock, and a seed supplies historic times.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    /// Who wrote.
    pub actor: StampActor,
    /// The channel the write came through.
    pub source: StampSource,
    /// Truncated to milliseconds when stored.
    pub at: Timestamp,
    /// Stored beside the actor, never interpreted by storage.
    pub names: StampNames,
}

/// What a record needs to name its actor later, when the token is revoked or the user renamed
/// (the members of [`ActorRef`]). All `None` for the system actor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StampNames {
    /// The user; for a token, its owner.
    pub user: Option<UserId>,
    /// That user's name at the time of the write.
    pub name: Option<String>,
    /// The token's name, for a token actor.
    pub token_name: Option<String>,
}

/// The actor of a write: stored as `user`, `token` or `system` plus the id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StampActor {
    /// `user`: a signed-in user.
    User(UserId),
    /// `token`: an API token.
    Token(TokenId),
    /// `system`: Oxleaf's own code where no user or token acts.
    System,
}

/// The source of a write: stored as `admin`, `cli`, `mcp`, `scheduler` or `extension`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StampSource {
    /// `admin`: the admin app.
    Admin,
    /// `cli`: the Oxleaf CLI.
    Cli,
    /// `mcp`: the built-in MCP server.
    Mcp,
    /// `scheduler`: a scheduled job, such as a scheduled publish.
    Scheduler,
    /// `extension`: the code of a registered extension where no person acts.
    Extension,
}

#[allow(dead_code, reason = "the storage primitives and reads use them")]
impl StampActor {
    /// The stored kind: `user`, `token` or `system`.
    pub(crate) const fn kind(self) -> &'static str {
        match self {
            StampActor::User(_) => "user",
            StampActor::Token(_) => "token",
            StampActor::System => "system",
        }
    }

    /// The stored id: the user's or the token's; `None` for the system actor.
    pub(crate) const fn id(self) -> Option<Uuid> {
        match self {
            StampActor::User(user) => Some(user.as_uuid()),
            StampActor::Token(token) => Some(token.as_uuid()),
            StampActor::System => None,
        }
    }

    /// The actor of a stored kind and id; `None` when they do not fit together.
    pub(crate) fn from_stored(kind: &str, id: Option<Uuid>) -> Option<StampActor> {
        match (kind, id) {
            ("user", Some(id)) => UserId::from_uuid(id).ok().map(StampActor::User),
            ("token", Some(id)) => TokenId::from_uuid(id).ok().map(StampActor::Token),
            ("system", None) => Some(StampActor::System),
            _ => None,
        }
    }
}

#[allow(dead_code, reason = "the storage primitives and reads use them")]
impl StampSource {
    /// The stored form: `admin`, `cli`, `mcp`, `scheduler` or `extension`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            StampSource::Admin => "admin",
            StampSource::Cli => "cli",
            StampSource::Mcp => "mcp",
            StampSource::Scheduler => "scheduler",
            StampSource::Extension => "extension",
        }
    }

    /// The source of a stored form.
    pub(crate) fn from_stored(text: &str) -> Option<StampSource> {
        [
            StampSource::Admin,
            StampSource::Cli,
            StampSource::Mcp,
            StampSource::Scheduler,
            StampSource::Extension,
        ]
        .into_iter()
        .find(|source| source.as_str() == text)
    }
}

/// The stored actor of a content write. An extension's own actor holds no leaf action, so it never
/// writes content; reaching here with it is a defect.
///
/// # Errors
///
/// `Internal` for an extension's own actor.
#[allow(
    clippy::result_large_err,
    reason = "the error of an action's step, as `Action` returns it"
)]
pub(crate) fn stamp_actor(actor: Actor) -> Result<StampActor, Error> {
    match actor {
        Actor::User { user } => Ok(StampActor::User(user)),
        Actor::Token { token, .. } => Ok(StampActor::Token(token)),
        Actor::System => Ok(StampActor::System),
        Actor::Extension { namespace } => Err(Error::new(
            ErrorKind::Internal,
            format!(
                "the extension {namespace} wrote content as its own actor, which holds no leaf \
                 action"
            ),
            ErrorData::None,
        )),
    }
}

/// The `ActorRef` of a stored actor with its stored names: for a user the user is the actor itself,
/// for a token its owner from the names.
pub(crate) fn actor_ref(actor: StampActor, names: &StampNames) -> ActorRef {
    match actor {
        StampActor::User(user) => ActorRef {
            namespace: None,
            kind: ActorKind::User,
            user: Some(user),
            name: names.name.clone(),
            token: None,
            token_name: None,
        },
        StampActor::Token(token) => ActorRef {
            namespace: None,
            kind: ActorKind::Token,
            user: names.user,
            name: names.name.clone(),
            token: Some(token),
            token_name: names.token_name.clone(),
        },
        StampActor::System => ActorRef {
            namespace: None,
            kind: ActorKind::System,
            user: None,
            name: None,
            token: None,
            token_name: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actors_and_sources_have_their_wire_forms() {
        let user = UserId::new();
        let token = TokenId::new();

        assert_eq!(StampActor::User(user).kind(), "user");
        assert_eq!(
            StampActor::from_stored("user", Some(user.as_uuid())),
            Some(StampActor::User(user))
        );
        assert_eq!(
            StampActor::from_stored("token", StampActor::Token(token).id()),
            Some(StampActor::Token(token))
        );
        assert_eq!(
            StampActor::from_stored("system", None),
            Some(StampActor::System)
        );
        assert_eq!(
            StampActor::from_stored("system", Some(user.as_uuid())),
            None
        );
        assert_eq!(StampActor::from_stored("robot", None), None);

        for source in [
            StampSource::Admin,
            StampSource::Cli,
            StampSource::Mcp,
            StampSource::Scheduler,
            StampSource::Extension,
        ] {
            assert_eq!(StampSource::from_stored(source.as_str()), Some(source));
        }
    }

    #[test]
    fn a_token_names_its_owner() {
        let owner = UserId::new();
        let token = TokenId::new();
        let names = StampNames {
            user: Some(owner),
            name: Some("Paula Publisher".to_owned()),
            token_name: Some("Content agent".to_owned()),
        };

        let actor = actor_ref(StampActor::Token(token), &names);

        assert_eq!(actor.kind, ActorKind::Token);
        assert_eq!(actor.user, Some(owner));
        assert_eq!(actor.token, Some(token));
        assert_eq!(actor.token_name.as_deref(), Some("Content agent"));
        assert_eq!(
            actor_ref(StampActor::System, &names),
            ActorRef {
                namespace: None,
                kind: ActorKind::System,
                user: None,
                name: None,
                token: None,
                token_name: None
            }
        );
    }
}
