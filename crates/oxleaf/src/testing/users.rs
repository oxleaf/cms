//! The users of the test kit (docs/spec/harness.md 4.2, 4.3): [`SeedUser`], the users an app
//! knows by name, and [`Acting`], what a test acts as.

use std::sync::Arc;

use chrono::{DateTime, Utc};

use super::TestApp;
use crate::action::{Actor, Principal, Source};
use crate::auth::provision::{self, ProvisionUser};
use crate::auth::{AssignmentInput, PanelLimit, Scope, UserStatus};
use crate::id::UserId;
use crate::site::SiteRegistry;
use crate::storage::Storage;

/// A user with role assignments, which the kit provisions through `oxleaf::auth::provision`:
/// `TestAppBuilder::user(SeedUser { … })` (active, with `FIXTURE_PASSWORD`), or the seed writer's
/// `user`.
///
/// A test acts as the user with `app.as_user(…)`, by the lower-case first word of `name` (`uma`
/// for "Uma Lab"), the lower-case whole name (`uma lab`), its kebab-case form (`uma-lab`) or the
/// email in any case. The user's identifier is `fixture_id("user.<first word>")`, so
/// `app.id("user.uma")` knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedUser {
    /// The user's name ("Uma Lab"); its first word, lower-cased, is the fixture name.
    pub name: &'static str,
    pub email: &'static str,
    /// `en` or `nl`.
    pub admin_language: &'static str,
    /// (role, site group or site handle, panels): `None` for all panels.
    pub assignments: Vec<(&'static str, &'static str, Option<Vec<&'static str>>)>,
}

impl SeedUser {
    /// The fixture name: the lower-case first word of the name (harness.md 4.2).
    #[must_use]
    pub fn fixture_name(&self) -> String {
        first_word(self.name)
    }

    /// The symbolic name of the user's identifier: `user.<fixture name>`.
    #[must_use]
    pub fn symbolic_name(&self) -> String {
        format!("user.{}", self.fixture_name())
    }

    /// The assignments as `provision` takes them: a handle that is a site group of the app is a
    /// group scope, any other handle a site scope.
    fn assignment_inputs(&self, sites: &SiteRegistry) -> Vec<AssignmentInput> {
        self.assignments
            .iter()
            .map(|(role, handle, panels)| AssignmentInput {
                role: (*role).to_owned(),
                scope: if sites.group(handle).is_some() {
                    Scope::SiteGroup((*handle).to_owned())
                } else {
                    Scope::Site((*handle).to_owned())
                },
                panels: match panels {
                    None => PanelLimit::All,
                    Some(panels) => {
                        PanelLimit::Only(panels.iter().map(|panel| (*panel).to_owned()).collect())
                    }
                },
            })
            .collect()
    }
}

fn first_word(name: &str) -> String {
    name.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// Creates a seed user in one committed transaction through `oxleaf::auth::provision::user`:
/// with the identifier given, the password given (none for an invited user), the status and the
/// time of the last sign-in; created now on the app clock.
///
/// # Panics
///
/// Panics with the provisioning error: a user that does not fit the app is a broken test.
pub(crate) async fn provision_user(
    storage: &Arc<dyn Storage>,
    sites: &SiteRegistry,
    id: UserId,
    user: &SeedUser,
    status: UserStatus,
    password: Option<&str>,
    last_sign_in_at: Option<DateTime<Utc>>,
) {
    let admin_language = user.admin_language.parse().unwrap_or_else(|_| {
        panic!(
            "seed user {:?}: unknown admin language {:?}",
            user.name, user.admin_language
        )
    });
    let mut tx = storage
        .begin()
        .await
        .unwrap_or_else(|error| panic!("seed user {:?}: no transaction: {error}", user.name));
    provision::user(
        &mut tx,
        ProvisionUser {
            id: Some(id),
            name: user.name.to_owned(),
            email: user.email.to_owned(),
            admin_language,
            password: password.map(str::to_owned),
            status,
            assignments: user.assignment_inputs(sites),
            last_sign_in_at,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("seed user {:?} cannot be provisioned: {error}", user.name));
    tx.commit()
        .await
        .unwrap_or_else(|error| panic!("seed user {:?}: committing: {error}", user.name));
}

/// A user an app knows by name: from its seed or from `TestAppBuilder::user`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KnownUser {
    pub(crate) id: uuid::Uuid,
    pub(crate) name: String,
    pub(crate) email: String,
}

impl KnownUser {
    /// Whether a test names this user: by the email in any case, or by the lower-case first word
    /// of the name, the lower-case whole name or its kebab-case form, in any case.
    fn is_named(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        if query.contains('@') {
            return self.email.to_lowercase() == query;
        }
        let whole = self.name.to_lowercase();
        let kebab = whole.split_whitespace().collect::<Vec<_>>().join("-");
        first_word(&self.name) == query || whole == query || kebab == query
    }
}

/// The one user of `users` a test names.
///
/// # Panics
///
/// Panics with `unknown user: <name>` when none is named, and when two are.
pub(crate) fn resolve_user(users: &[KnownUser], name: &str) -> UserId {
    let mut named = users.iter().filter(|user| user.is_named(name));
    match (named.next(), named.next()) {
        (Some(user), None) => UserId::from_uuid(user.id).expect("a fixture id is never nil"),
        (Some(_), Some(_)) => panic!("ambiguous user name: {name}"),
        (None, _) => panic!("unknown user: {name}"),
    }
}

/// What a test acts as: a principal on an app (docs/spec/harness.md 4.3). Get one with
/// [`TestApp::as_user`] or [`TestApp::as_principal`].
///
/// Dispatching actions and running reads arrive with the action layer.
#[derive(Clone)]
pub struct Acting<'a> {
    #[allow(dead_code, reason = "dispatch and reads of the action layer act on it")]
    app: &'a TestApp,
    principal: Principal,
}

impl<'a> Acting<'a> {
    pub(crate) const fn new(app: &'a TestApp, principal: Principal) -> Acting<'a> {
        Acting { app, principal }
    }

    /// The same actor through another source: `app.as_user("ada").source(Source::Cli)`.
    ///
    /// # Panics
    ///
    /// Panics for a combination that no principal has (docs/spec/actions.md 2.1): a user
    /// through MCP, a token through the admin, the system actor other than through the CLI.
    #[must_use]
    pub fn source(self, source: Source) -> Self {
        let actor = *self.principal.actor();
        let principal = match (actor, source) {
            (Actor::User { user }, Source::Admin) => Principal::admin(user),
            (Actor::User { user }, Source::Cli) => Principal::cli_user(user),
            (Actor::Token { token, owner }, Source::Cli) => Principal::cli_token(token, owner),
            (Actor::Token { token, owner }, Source::Mcp) => Principal::mcp(token, owner),
            (Actor::User { .. } | Actor::Token { .. }, Source::Scheduler) => {
                Principal::scheduler(actor)
            }
            (Actor::System, Source::Cli) => Principal::system_cli(),
            (actor, source) => panic!("no principal is {actor:?} through {}", source.wire()),
        };
        Acting {
            app: self.app,
            principal,
        }
    }

    /// The principal: what `oxleaf::auth::Access` and the dispatcher take. An addition to the kit
    /// of docs/spec/harness.md 4.3.
    #[must_use]
    pub const fn principal(&self) -> &Principal {
        &self.principal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(name: &str, email: &str) -> KnownUser {
        KnownUser {
            id: crate::testing::fixture_id(&format!("user.{}", first_word(name))),
            name: name.to_owned(),
            email: email.to_owned(),
        }
    }

    #[test]
    fn a_user_is_named_by_fixture_name_whole_name_kebab_case_or_email() {
        let users = [
            known("Uma Lab", "uma@lab.test"),
            known("Lab Editor", "lab-editor@oxleaf.test"),
        ];
        let uma = UserId::from_uuid(crate::testing::fixture_id("user.uma")).expect("never nil");

        for name in [
            "uma",
            "Uma",
            "uma lab",
            "Uma Lab",
            "uma-lab",
            "UMA@Lab.Test",
            " uma ",
        ] {
            assert_eq!(resolve_user(&users, name), uma, "{name}");
        }
        assert_eq!(
            resolve_user(&users, "lab-editor").as_uuid(),
            crate::testing::fixture_id("user.lab")
        );
    }

    #[test]
    #[should_panic(expected = "unknown user: nobody")]
    fn an_unknown_name_panics() {
        let _ = resolve_user(&[known("Uma Lab", "uma@lab.test")], "nobody");
    }

    #[test]
    #[should_panic(expected = "ambiguous user name: lab")]
    fn a_name_two_users_share_panics() {
        let _ = resolve_user(
            &[
                known("Lab Editor", "editor@lab.test"),
                known("Lab Admin", "admin@lab.test"),
            ],
            "lab",
        );
    }

    #[test]
    fn the_fixture_name_is_the_lower_case_first_word() {
        let user = SeedUser {
            name: "Uma Lab",
            email: "uma@lab.test",
            admin_language: "en",
            assignments: vec![("all", "lab", None)],
        };

        assert_eq!(user.fixture_name(), "uma");
        assert_eq!(user.symbolic_name(), "user.uma");
    }
}
