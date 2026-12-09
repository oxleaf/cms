//! The users of the test kit: [`SeedUser`], the users an app knows by name, and [`Acting`], what a
//! test acts as.

use std::sync::Arc;

use laravel::time::Timestamp;

use super::{TestApp, TestRequest};
use crate::action::{Action, Actor, Dispatcher, Principal, ReadRegistry, Source};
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
    /// The user's email address, the sign-in name.
    pub email: &'static str,
    /// `en` or `nl`.
    pub admin_language: &'static str,
    /// (role, site group or site handle, panels): `None` for all panels.
    pub assignments: Vec<(&'static str, &'static str, Option<Vec<&'static str>>)>,
}

impl SeedUser {
    /// The fixture name: the lower-case first word of the name.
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
    last_sign_in_at: Option<Timestamp>,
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

/// What a test acts as: a principal on an app. Get one with [`TestApp::as_user`],
/// [`TestApp::as_token`], [`TestApp::as_system`] or [`TestApp::as_principal`], or act through an
/// admin session with [`TestApp::with_session`] and [`TestApp::with_session_cookie`].
///
/// `dispatch` and `dispatch_json` call the app's `Dispatcher` with the principal and bypass no
/// step; `read_json` runs a read of the app's `ReadRegistry`. Each call runs inside the app's
/// context, as a request handler or a console command runs, so the events reach the framework's
/// event bus.
#[derive(Clone)]
pub struct Acting<'a> {
    app: &'a TestApp,
    /// `None` only for a session cookie that names no session the test knows.
    principal: Option<Principal>,
    /// `Some`: every call is an admin request with this `Cookie` header (`None` inside: no
    /// header), authenticated first.
    session: Option<Option<String>>,
}

#[allow(
    clippy::result_large_err,
    reason = "the methods return oxleaf::Error, whose fields are part of the public API"
)]
impl<'a> Acting<'a> {
    pub(crate) const fn new(app: &'a TestApp, principal: Principal) -> Acting<'a> {
        Acting {
            app,
            principal: Some(principal),
            session: None,
        }
    }

    /// Acting through an admin request with this `Cookie` header, or none: each call first
    /// authenticates the request as Oxleaf's admin transport does, then runs as the session's
    /// user inside the session context.
    pub(crate) const fn through_session(
        app: &'a TestApp,
        principal: Option<Principal>,
        cookie: Option<String>,
    ) -> Acting<'a> {
        Acting {
            app,
            principal,
            session: Some(cookie),
        }
    }

    /// The same actor through another source: `app.as_user("ada").source(Source::Cli)`.
    ///
    /// # Panics
    ///
    /// Panics for a combination that no principal has: a user through MCP, a token through the
    /// admin, the system actor other than through the CLI. Panics for acting through a session,
    /// which is the admin's.
    #[must_use]
    pub fn source(self, source: Source) -> Self {
        assert!(
            self.session.is_none(),
            "a session acts through the admin only"
        );
        let actor = *self.principal().actor();
        let principal = match (actor, source) {
            (Actor::User { user }, Source::Admin) => Principal::admin(user),
            (Actor::User { user }, Source::Cli) => Principal::cli_user(user),
            (Actor::Token { token, owner }, Source::Cli) => Principal::cli_token(token, owner),
            (Actor::Token { token, owner }, Source::Mcp) => Principal::mcp(token, owner),
            (Actor::User { .. } | Actor::Token { .. }, Source::Scheduler) => {
                Principal::scheduler(actor)
            }
            (Actor::System, Source::Cli) => Principal::system_cli(),
            (Actor::Extension { .. }, Source::Extension) => self.principal().clone(),
            (actor, source) => panic!("no principal is {actor:?} through {}", source.wire()),
        };
        Acting::new(self.app, principal)
    }

    /// The principal: what `oxleaf::auth::Access` and the dispatcher take.
    ///
    /// # Panics
    ///
    /// Panics for acting through a session cookie that names no session the test started: its
    /// principal is known only once a call authenticates the cookie.
    #[must_use]
    pub fn principal(&self) -> &Principal {
        self.principal.as_ref().unwrap_or_else(|| {
            panic!("the principal of a session cookie is known only once a call authenticates it")
        })
    }

    /// An admin-origin request that carries a session cookie of this user: `send` starts a new
    /// session, as a successful sign-in starts one, and sends its cookie (a new session per call
    /// chain). A method other than `GET`, `HEAD` and `OPTIONS` also carries `Origin: <admin
    /// origin>`; a header the test sets itself replaces either.
    ///
    /// # Panics
    ///
    /// Panics for a principal that is not a user acting through the admin (`as_user` without
    /// another source), for acting through a session (`with_session`), and for a user the app does
    /// not know by name. `send` panics with `<name> cannot sign in` for a user who is not active
    /// (`ivy`, `dirk`).
    pub fn request(&self, method: &str, path: &str) -> TestRequest<'a> {
        assert!(
            self.session.is_none(),
            "acting through a session sends its cookie with each call; use app.request with it"
        );
        let principal = self.principal();
        let (Actor::User { user }, Source::Admin) = (*principal.actor(), principal.source()) else {
            panic!(
                "only a user acting through the admin has a session, not {:?} through {}",
                principal.actor(),
                principal.source().wire()
            );
        };
        let known = self
            .app
            .known_user(user)
            .unwrap_or_else(|| panic!("the app knows no user {user} by name"));
        let request = TestRequest::new(self.app, method, path).signed_in(&known.name, &known.email);
        if ["GET", "HEAD", "OPTIONS"]
            .iter()
            .any(|read| method.eq_ignore_ascii_case(read))
        {
            request
        } else {
            request.header("origin", self.app.sites().admin_origin())
        }
    }

    /// Dispatches an action through `Dispatcher::dispatch`: the typed path.
    ///
    /// # Errors
    ///
    /// The dispatch's error; through a session, first `Unauthenticated` for a session that is
    /// not valid.
    pub async fn dispatch<A: Action>(&self, input: A) -> Result<A::Output, crate::Error> {
        let dispatcher = self.app.resolve::<Dispatcher>();
        self.call(async move |principal| dispatcher.dispatch(&principal, input).await)
            .await
    }

    /// Dispatches the action with this wire name through `Dispatcher::dispatch_json`: the path of
    /// every adapter.
    ///
    /// # Errors
    ///
    /// As [`dispatch`](Self::dispatch).
    pub async fn dispatch_json(
        &self,
        action: &str,
        input: serde_json::Value,
    ) -> Result<serde_json::Value, crate::Error> {
        let dispatcher = self.app.resolve::<Dispatcher>();
        let action = action.to_owned();
        self.call(async move |principal| dispatcher.dispatch_json(&principal, &action, input).await)
            .await
    }

    /// Runs the read operation with this name through `ReadRegistry::run_json`.
    ///
    /// # Errors
    ///
    /// The read's error; through a session, first `Unauthenticated` for a session that is not
    /// valid.
    pub async fn read_json(
        &self,
        operation: &str,
        input: serde_json::Value,
    ) -> Result<serde_json::Value, crate::Error> {
        let reads = self.app.resolve::<ReadRegistry>();
        let operation = operation.to_owned();
        self.call(async move |principal| reads.run_json(&principal, &operation, input).await)
            .await
    }

    /// Runs `operation` inside the app as the principal, in the calling task; through a session,
    /// as the transport does: `oxleaf::auth::authenticate` for an admin request with the
    /// session's cookie (which refreshes the session's activity), then the operation as the
    /// session's user inside the session context.
    async fn call<T>(
        &self,
        operation: impl AsyncFnOnce(Principal) -> Result<T, crate::Error>,
    ) -> Result<T, crate::Error> {
        let Some(cookie) = &self.session else {
            let principal = self.principal().clone();
            return self.in_app(async move || operation(principal).await).await;
        };
        let request = admin_request(self.app.sites().admin_origin(), cookie.as_deref());
        self.in_app(async move || {
            let current = crate::auth::authenticate(&request).await?;
            crate::auth::session::as_signed_in(current, operation(Principal::admin(current.user)))
                .await
        })
        .await
    }

    /// Runs `f` in the app's context: in the caller's when it already runs inside an app, so that a
    /// dispatch joins a framework transaction the caller has open there (`Application::scope` would
    /// start a context without it), else in a new one of the app.
    async fn in_app<T>(&self, f: impl AsyncFnOnce() -> T) -> T {
        if laravel::context::Context::current().is_some() {
            f().await
        } else {
            self.app.scope(f).await
        }
    }
}

/// A `GET` request to the admin with this `Cookie` header, or none.
fn admin_request(admin_origin: &str, cookie: Option<&str>) -> laravel::http::Request {
    let mut request = laravel::axum::http::Request::builder()
        .uri(format!("{}/admin", admin_origin.trim_end_matches('/')));
    if let Some(cookie) = cookie {
        request = request.header("cookie", cookie);
    }
    laravel::http::Request::from_http(
        request
            .body(laravel::axum::body::Body::empty())
            .expect("an admin request"),
    )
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
