//! Principals: who an operation runs as, an actor plus a source.

use serde::{Deserialize, Serialize};

use crate::id::{TokenId, UserId};

/// The channel of a write. Wire form: `admin`, `cli`, `mcp`, `scheduler`, `extension`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// `admin`: the admin app.
    Admin,
    /// `cli`: the Oxleaf CLI.
    Cli,
    /// `mcp`: the built-in MCP server.
    Mcp,
    /// `scheduler`: a scheduled job, such as a scheduled publish.
    Scheduler,
    /// The code of a registered extension where no person acts: a webhook handler, a queued job,
    /// a scheduled task, a route or console command of its own.
    Extension,
}

impl Source {
    /// The wire form: `"admin"`, `"cli"`, `"mcp"`, `"scheduler"` or `"extension"`.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Source::Admin => "admin",
            Source::Cli => "cli",
            Source::Mcp => "mcp",
            Source::Scheduler => "scheduler",
            Source::Extension => "extension",
        }
    }

    /// The source of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<Source> {
        [
            Source::Admin,
            Source::Cli,
            Source::Mcp,
            Source::Scheduler,
            Source::Extension,
        ]
        .into_iter()
        .find(|source| source.wire() == text)
    }
}

impl From<Source> for crate::storage::StampSource {
    fn from(source: Source) -> Self {
        match source {
            Source::Admin => Self::Admin,
            Source::Cli => Self::Cli,
            Source::Mcp => Self::Mcp,
            Source::Scheduler => Self::Scheduler,
            Source::Extension => Self::Extension,
        }
    }
}

impl From<crate::storage::StampSource> for Source {
    fn from(source: crate::storage::StampSource) -> Self {
        use crate::storage::StampSource;
        match source {
            StampSource::Admin => Self::Admin,
            StampSource::Cli => Self::Cli,
            StampSource::Mcp => Self::Mcp,
            StampSource::Scheduler => Self::Scheduler,
            StampSource::Extension => Self::Extension,
        }
    }
}

/// Who acts: a user, an agent token with its owner, the `system` actor, or the code of an
/// extension.
///
/// The bare JSON form, which the write log and events use: `{ "kind": "user", "user": id }`, `{
/// "kind": "token", "token": id, "user": owner }`, `{ "kind": "system" }` or `{ "kind":
/// "extension", "namespace": "shop" }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Actor {
    /// A user acting in person.
    User {
        /// The user.
        user: UserId,
    },
    /// An agent token, acting for its owner.
    Token {
        /// The token.
        token: TokenId,
        /// The token's owner; `user` in the JSON form.
        #[serde(rename = "user")]
        owner: UserId,
    },
    /// The `system` actor: Oxleaf's own code where no user can act, such as `oxleaf:user`
    /// creating a user.
    System,
    /// An extension's own code: it holds exactly the capabilities the extension registered and
    /// runs only the actions and reads of its namespace.
    Extension {
        /// The extension's namespace: `"shop"`.
        namespace: &'static str,
    },
}

/// The JSON form of an [`Actor`] as it is read back: the namespace of an extension actor owns its
/// text until [`Actor::from`] keeps it.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum ActorForm {
    User {
        user: UserId,
    },
    Token {
        token: TokenId,
        #[serde(rename = "user")]
        owner: UserId,
    },
    System,
    Extension {
        namespace: String,
    },
}

impl<'de> Deserialize<'de> for Actor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Actor, D::Error> {
        ActorForm::deserialize(deserializer).map(Actor::from)
    }
}

impl From<ActorForm> for Actor {
    fn from(form: ActorForm) -> Actor {
        match form {
            ActorForm::User { user } => Actor::User { user },
            ActorForm::Token { token, owner } => Actor::Token { token, owner },
            ActorForm::System => Actor::System,
            ActorForm::Extension { namespace } => Actor::Extension {
                namespace: kept(namespace),
            },
        }
    }
}

impl Actor {
    /// The user behind the actor: the user, or a token's owner; `None` for the system actor and
    /// an extension.
    #[must_use]
    pub const fn user(&self) -> Option<UserId> {
        match self {
            Actor::User { user } | Actor::Token { owner: user, .. } => Some(*user),
            Actor::System | Actor::Extension { .. } => None,
        }
    }
}

/// The namespace of an extension actor read back from its JSON form (a queued listener's job
/// stores the event with its actor): each distinct text is kept once for the life of the process,
/// so reading the same namespace again allocates nothing.
fn kept(text: String) -> &'static str {
    static KNOWN: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(kept) = known.iter().find(|kept| **kept == text) {
        return kept;
    }
    let kept: &'static str = Box::leak(text.into_boxed_str());
    known.push(kept);
    kept
}

/// Who an operation runs as: an actor plus a source.
///
/// The fields are private and the constructors are the only way to build one, so only the valid
/// combinations exist: `admin` with a user, `mcp` with a token, `cli` with a user or a token,
/// `extension` with an extension's own actor, and, inside the crate, `cli` with the system actor
/// and `scheduler` with the actor of the write that caused the job. A principal holds identifiers only and carries no permissions:
/// `oxleaf::auth::Access` evaluates them at each authorization.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Principal {
    actor: Actor,
    source: Source,
}

impl Principal {
    /// A user in the admin: (User, Admin).
    #[must_use]
    pub const fn admin(user: UserId) -> Principal {
        Principal {
            actor: Actor::User { user },
            source: Source::Admin,
        }
    }

    /// A user through the CLI (`--as <email>`): (User, Cli).
    #[must_use]
    pub const fn cli_user(user: UserId) -> Principal {
        Principal {
            actor: Actor::User { user },
            source: Source::Cli,
        }
    }

    /// An agent token through the CLI (`OXLEAF_TOKEN`): (Token, Cli).
    #[must_use]
    pub const fn cli_token(token: TokenId, owner: UserId) -> Principal {
        Principal {
            actor: Actor::Token { token, owner },
            source: Source::Cli,
        }
    }

    /// An agent token through MCP: (Token, Mcp).
    #[must_use]
    pub const fn mcp(token: TokenId, owner: UserId) -> Principal {
        Principal {
            actor: Actor::Token { token, owner },
            source: Source::Mcp,
        }
    }

    /// The code of the extension `E` where no person acts (a webhook handler, a queued job, a
    /// scheduled task, a route or console command of its own): (Extension, Extension). It holds
    /// exactly the capabilities `E` registered and may run only the actions and reads of `E`'s
    /// namespace; what bounds it is what it may do, not who builds it.
    #[must_use]
    pub const fn extension<E: super::Extension>() -> Principal {
        Principal {
            actor: Actor::Extension {
                namespace: E::NAMESPACE,
            },
            source: Source::Extension,
        }
    }

    /// The actor.
    #[must_use]
    pub const fn actor(&self) -> &Actor {
        &self.actor
    }

    /// The source.
    #[must_use]
    pub const fn source(&self) -> Source {
        self.source
    }

    /// The system actor through the CLI: (System, Cli). Only Oxleaf's own code where no user can
    /// exist (`oxleaf:user` creating a user, content migrations) builds it; no flag or variable
    /// selects it. The test kit's `as_system` builds it too.
    #[cfg_attr(
        not(feature = "testing"),
        allow(dead_code, reason = "`oxleaf:user` and content migrations build it")
    )]
    pub(crate) const fn system_cli() -> Principal {
        Principal {
            actor: Actor::System,
            source: Source::Cli,
        }
    }

    /// The scheduler running a job for the actor of the write that caused it: (actor, Scheduler).
    pub(crate) const fn scheduler(actor: Actor) -> Principal {
        Principal {
            actor,
            source: Source::Scheduler,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn user() -> UserId {
        "0b7c0000-0000-4000-8000-000000000001"
            .parse()
            .expect("an id")
    }

    fn token() -> TokenId {
        "5e1a0000-0000-4000-8000-000000000002"
            .parse()
            .expect("an id")
    }

    #[test]
    fn each_constructor_pairs_its_actor_with_its_source() {
        let cases = [
            (
                Principal::admin(user()),
                Actor::User { user: user() },
                Source::Admin,
            ),
            (
                Principal::cli_user(user()),
                Actor::User { user: user() },
                Source::Cli,
            ),
            (
                Principal::cli_token(token(), user()),
                Actor::Token {
                    token: token(),
                    owner: user(),
                },
                Source::Cli,
            ),
            (
                Principal::mcp(token(), user()),
                Actor::Token {
                    token: token(),
                    owner: user(),
                },
                Source::Mcp,
            ),
            (Principal::system_cli(), Actor::System, Source::Cli),
            (
                Principal::scheduler(Actor::User { user: user() }),
                Actor::User { user: user() },
                Source::Scheduler,
            ),
        ];

        for (principal, actor, source) in cases {
            assert_eq!(principal.actor(), &actor);
            assert_eq!(principal.source(), source);
        }
    }

    #[test]
    fn an_actor_has_the_bare_json_form() {
        let forms = [
            (
                Actor::User { user: user() },
                json!({ "kind": "user", "user": user().to_string() }),
            ),
            (
                Actor::Token {
                    token: token(),
                    owner: user(),
                },
                json!({ "kind": "token", "token": token().to_string(), "user": user().to_string() }),
            ),
            (Actor::System, json!({ "kind": "system" })),
            (
                Actor::Extension { namespace: "shop" },
                json!({ "kind": "extension", "namespace": "shop" }),
            ),
        ];

        for (actor, form) in forms {
            assert_eq!(serde_json::to_value(actor).expect("serializes"), form);
            assert_eq!(serde_json::from_value::<Actor>(form).expect("reads"), actor);
        }
        assert_eq!(Actor::System.user(), None);
        assert_eq!(Actor::Extension { namespace: "shop" }.user(), None);
        assert_eq!(Source::from_wire("extension"), Some(Source::Extension));
        assert_eq!(Source::Extension.wire(), "extension");
        assert_eq!(
            Actor::Token {
                token: token(),
                owner: user()
            }
            .user(),
            Some(user())
        );
    }
}
