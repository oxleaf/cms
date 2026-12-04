//! The stamp of a write (docs/spec/storage.md 5.3): who and when.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::audit::{ActorKind, ActorRef};
use crate::id::{TokenId, UserId};

/// Who wrote, from where, and when. Storage never reads a clock: the dispatcher fills `at` from
/// the app clock, and a seed supplies historic times.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    pub actor: StampActor,
    pub source: StampSource,
    /// Truncated to milliseconds when stored.
    pub at: DateTime<Utc>,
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
    User(UserId),
    Token(TokenId),
    System,
}

/// The source of a write: stored as `admin`, `cli`, `mcp` or `scheduler`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StampSource {
    Admin,
    Cli,
    Mcp,
    Scheduler,
}

#[allow(
    dead_code,
    reason = "the primitives and reads of the storage slice use them"
)]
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

#[allow(
    dead_code,
    reason = "the primitives and reads of the storage slice use them"
)]
impl StampSource {
    /// The stored form: `admin`, `cli`, `mcp` or `scheduler`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            StampSource::Admin => "admin",
            StampSource::Cli => "cli",
            StampSource::Mcp => "mcp",
            StampSource::Scheduler => "scheduler",
        }
    }

    /// The source of a stored form.
    pub(crate) fn from_stored(text: &str) -> Option<StampSource> {
        [
            StampSource::Admin,
            StampSource::Cli,
            StampSource::Mcp,
            StampSource::Scheduler,
        ]
        .into_iter()
        .find(|source| source.as_str() == text)
    }
}

/// The `ActorRef` of a stored actor with its stored names (docs/spec/storage.md 5.3): for a user
/// the user is the actor itself, for a token its owner from the names.
pub(crate) fn actor_ref(actor: StampActor, names: &StampNames) -> ActorRef {
    match actor {
        StampActor::User(user) => ActorRef {
            kind: ActorKind::User,
            user: Some(user),
            name: names.name.clone(),
            token: None,
            token_name: None,
        },
        StampActor::Token(token) => ActorRef {
            kind: ActorKind::Token,
            user: names.user,
            name: names.name.clone(),
            token: Some(token),
            token_name: names.token_name.clone(),
        },
        StampActor::System => ActorRef {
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
                kind: ActorKind::System,
                user: None,
                name: None,
                token: None,
                token_name: None
            }
        );
    }
}
