//! Sessions, sign-in, sign-out and the session cookie (docs/spec/editorial-access.md 11.2 to
//! 11.4).
//!
//! A session is a row of `oxleaf_sessions`. Its secret is the value of the cookie
//! `oxleaf_session`: 32 random bytes handed out once as 43 characters of base64url, stored only
//! as their SHA-256. A session is valid while its last request is less than 8 hours ago, its
//! start less than 7 days ago (both on the app clock), and its user `active`.
//!
//! `sign_in`, `session_reauth` and `sign_out` are not actions (docs/spec/architecture.md 5.4):
//! they write no write-log entry and no audit entry. Like `oxleaf::clock::now()`, they get the
//! app's storage from the app context: call them inside a request handler, a console command, a
//! job or `Application::scope`.
//!
//! The cookie is a `Set-Cookie` value of Oxleaf's own, without a `Domain` attribute, so it stays
//! host-only (11.2 rule 5). Oxleaf does not exempt it from the app's cookie encryption: where
//! `EncryptCookies` runs, the value is encrypted on the wire and reads back unchanged.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use laravel::auth::{Authenticatable, RequestGuard};
use laravel::hash::{Password, PasswordHash};
use laravel::http::{Method, Request};
use laravel::time::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::store::{self, SessionRecord, UserRecord};
use super::throttle::{self, Attempt, SIGN_IN};
use super::{UserStatus, password, secret};
use crate::action::{Error, ErrorData, ErrorKind};
use crate::id::{IdError, UserId, identifier, parse_uuid};
use crate::storage::{Storage, Tx};

identifier! {
    /// The identifier of an admin session: a row of `oxleaf_sessions`. It is not the secret: an
    /// identifier never signs anybody in.
    SessionId
}

/// The name of the session cookie (11.2 rule 5).
pub(crate) const COOKIE: &str = "oxleaf_session";

/// The path the session cookie is sent on.
const COOKIE_PATH: &str = "/admin";

/// A session ends after 8 hours without a request (TC-EDITORIAL-09).
pub(crate) const IDLE_TIMEOUT: SignedDuration = SignedDuration::from_hours(8);

/// A session ends at the latest 7 days after sign-in (TC-EDITORIAL-09); the cookie's `Max-Age`.
pub(crate) const ABSOLUTE_LIFETIME: SignedDuration = SignedDuration::from_hours(7 * 24);

/// An authenticated request stores its time when the stored one is older than this (11.3).
const ACTIVITY_GRANULARITY: SignedDuration = SignedDuration::from_secs(60);

/// The signed-in Oxleaf user of a request (11.2): the user and the session it came through.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CurrentUser {
    pub user: UserId,
    pub session: SessionId,
}

/// The user of [`AdminSessions`]. Oxleaf checks passwords itself and has no "remember me"
/// (11.3), so the framework gets neither a password hash nor a remember token.
impl Authenticatable for CurrentUser {
    type Id = UserId;

    fn auth_id(&self) -> UserId {
        self.user
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// The admin's request guard (11.2 rule 1): resolves a request to its [`CurrentUser`] through
/// the cookie `oxleaf_session`, as [`authenticate`] does (rule 2). `OxleafServiceProvider`
/// registers it; a route protects itself with `Authenticate::via::<AdminSessions>()`.
#[derive(Debug)]
pub struct AdminSessions {
    _private: (),
}

impl AdminSessions {
    pub(crate) const fn new() -> AdminSessions {
        AdminSessions { _private: () }
    }
}

impl RequestGuard for AdminSessions {
    type User = CurrentUser;

    /// `None` for every request [`authenticate`] answers with `Unauthenticated`; an error only
    /// when the lookup itself fails, as the framework's contract for request guards has it.
    async fn user(&self, request: &Request) -> laravel::Result<Option<CurrentUser>> {
        match authenticate(request).await {
            Ok(current) => Ok(Some(current)),
            Err(error) if error.kind == ErrorKind::Unauthenticated => Ok(None),
            Err(error) => Err(error.into_http()),
        }
    }
}

/// What [`sign_in`] and [`session_reauth`] take (11.4). The password's `Debug` form is redacted
/// (11.5).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignIn {
    /// Compared trimmed and without case.
    pub email: String,
    /// Never trimmed.
    pub password: Password,
}

/// A started session (11.4).
#[derive(Clone, PartialEq, Eq)]
pub struct SessionStarted {
    pub user: UserId,
    pub session: SessionId,
    /// The `Set-Cookie` value that hands the session's secret to the browser:
    /// `oxleaf_session=<secret>; Path=/admin; Max-Age=604800; HttpOnly; SameSite=Lax`, with
    /// `Secure` before `SameSite` when the admin origin is `https`.
    pub cookie: String,
}

/// The `Debug` form leaves the cookie's secret out (11.5).
impl fmt::Debug for SessionStarted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let attributes = self
            .cookie
            .split_once(';')
            .map_or("", |(_, attributes)| attributes);
        f.debug_struct("SessionStarted")
            .field("user", &self.user)
            .field("session", &self.session)
            .field("cookie", &format_args!("{COOKIE}=[redacted];{attributes}"))
            .finish()
    }
}

/// Signs a user in with email and password, and starts a session (11.4).
///
/// The email is trimmed and lowercased. The attempt is counted on the throttle
/// `sign_in:{email}` before anything else; over the limit (5 attempts within 60 seconds of the
/// first) it is `RateLimited` until the window ends, and the password is not checked. Every
/// failure (an unknown email, a wrong password, a user who is `invited` or `deactivated`) is the
/// same `Unauthenticated` error; an unknown email costs a password hash too. The password is
/// verified on the blocking pool with no transaction open. A success clears the throttle, stores
/// a session and sets the user's `last_sign_in_at`, in one transaction.
///
/// # Errors
///
/// `RateLimited` with `retry_after_seconds` (the seconds left in the window, rounded up);
/// `Unauthenticated`; `Unavailable` when the attempt cannot be counted; `Internal` when the
/// database fails.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub async fn sign_in(input: SignIn) -> Result<SessionStarted, Error> {
    password_sign_in(input).await
}

/// Signs the user in again after their session ended, and starts a new session: the same rules
/// and the same throttle as [`sign_in`] (11.3, 11.4).
///
/// # Errors
///
/// As [`sign_in`].
///
/// # Panics
///
/// As [`sign_in`].
pub async fn session_reauth(input: SignIn) -> Result<SessionStarted, Error> {
    password_sign_in(input).await
}

/// Ends a session (11.3). Ending a session that does not exist (any more) succeeds too.
///
/// # Errors
///
/// `Internal` when the database fails.
///
/// # Panics
///
/// As [`sign_in`].
pub async fn sign_out(session: SessionId) -> Result<(), Error> {
    let storage = storage().await?;
    let mut tx = storage.begin().await?;
    store::delete_session(&mut tx, session).await?;
    tx.commit().await?;
    Ok(())
}

/// Resolves a request to the signed-in Oxleaf user through the cookie `oxleaf_session` (11.2
/// rule 2): its value is hashed and looked up in `oxleaf_sessions`; the session must be valid
/// and its user `active`. A valid session's `last_active_at` becomes now when it is more than
/// 60 seconds old. Only Oxleaf's tables are read: the app's own users and guards play no part.
///
/// # Errors
///
/// `Unauthenticated` without the cookie, with an unknown secret, and for a session that ended
/// or whose user is not `active`, always with the same message; `Internal` when the database
/// fails.
///
/// # Panics
///
/// As [`sign_in`].
pub async fn authenticate(request: &Request) -> Result<CurrentUser, Error> {
    match request.cookie(COOKIE) {
        Some(secret) => authenticate_secret(&secret).await,
        None => Err(no_session()),
    }
}

tokio::task_local! {
    /// The signed-in user of the request whose operation runs on this task: set by the
    /// transport once [`authenticate`] resolved the request's session.
    static SIGNED_IN: CurrentUser;
}

/// Runs `operation` as the request of a signed-in user: the session context that the transport
/// sets after [`authenticate`] resolved the request's session (which refreshed its
/// `last_active_at`), around the call of the dispatcher or the read registry.
///
/// `docs/spec/actions.md` 2.1 allows no further `Principal` constructor and keeps the dispatcher's
/// signatures free of transport types, so the session travels beside the principal: the
/// `ActionCx` and `ReadCx` of the operation carry it. `session_get` reads the session from it, and
/// `ChangePassword` keeps that session (editorial-access.md 11.7). An operation outside such a
/// context has no session.
#[cfg_attr(
    not(feature = "testing"),
    allow(
        dead_code,
        reason = "the test kit sets the context now; the admin's transport (S-25) sets it later"
    )
)]
pub(crate) async fn as_signed_in<F: Future>(current: CurrentUser, operation: F) -> F::Output {
    SIGNED_IN.scope(current, operation).await
}

/// The signed-in user of the request whose operation runs on this task (see [`as_signed_in`]),
/// if any.
pub(crate) fn signed_in() -> Option<CurrentUser> {
    SIGNED_IN.try_with(|current| *current).ok()
}

/// Cross-site request forgery (11.2 rule 6): a request with a method other than `GET`, `HEAD`
/// or `OPTIONS` that authenticates through the session cookie must carry an `Origin` header
/// equal to the admin origin. Origins compare without regard to ASCII case and to a trailing
/// `/`.
///
/// # Errors
///
/// `PermissionDenied`, without `permission`, `site` or `reason`, for such a request without an
/// `Origin` header or with another origin.
pub fn check_origin(
    method: &Method,
    origin: Option<&str>,
    admin_origin: &str,
) -> Result<(), Error> {
    if *method == Method::GET || *method == Method::HEAD || *method == Method::OPTIONS {
        return Ok(());
    }
    match origin {
        Some(origin) if same_origin(origin, admin_origin) => Ok(()),
        _ => Err(Error::new(
            ErrorKind::PermissionDenied,
            "The request's Origin header is not the admin origin.",
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: None,
            },
        )),
    }
}

fn same_origin(origin: &str, admin_origin: &str) -> bool {
    origin
        .trim_end_matches('/')
        .eq_ignore_ascii_case(admin_origin.trim_end_matches('/'))
}

/// The user of a session secret (the value of the cookie), as [`authenticate`] resolves it.
pub(crate) async fn authenticate_secret(token: &str) -> Result<CurrentUser, Error> {
    // A value without the form of a secret was never handed out.
    if !secret::is_well_formed(token) {
        return Err(no_session());
    }
    let storage = storage().await?;
    let mut tx = storage.begin().await?;
    let now = tx.shared().clock.now();
    let session = store::find_session(&mut tx, &secret::hash(token)).await?;
    let Some(session) = session.filter(|session| is_valid(session, now)) else {
        tx.rollback().await?;
        return Err(no_session());
    };
    if now.duration_since(session.last_active_at) > ACTIVITY_GRANULARITY {
        store::touch_session(&mut tx, session.id, now).await?;
    }
    tx.commit().await?;
    Ok(CurrentUser {
        user: session.user,
        session: session.id,
    })
}

/// Whether a session is valid at `now` (11.3).
fn is_valid(session: &SessionRecord, now: Timestamp) -> bool {
    session.status == UserStatus::Active
        && now.duration_since(session.last_active_at) < IDLE_TIMEOUT
        && now.duration_since(session.created_at) < ABSOLUTE_LIFETIME
}

/// One sign-in of [`sign_in`] or [`session_reauth`]: count the attempt, read the user, verify the
/// password with no transaction open, then start the session in one transaction.
async fn password_sign_in(input: SignIn) -> Result<SessionStarted, Error> {
    let email_key = store::email_key(&input.email);
    let storage = storage().await?;
    let now = crate::clock::now();

    let key = throttle::sign_in_key(&email_key);
    if let Attempt::Limited {
        retry_after_seconds,
    } = throttle::attempt(&runtime().await?.reader, &key, SIGN_IN, now).await?
    {
        return Err(rate_limited(retry_after_seconds));
    }

    let user = {
        let mut tx = storage.begin().await?;
        let user = store::find_user_by_email_key(&mut tx, &email_key).await?;
        tx.rollback().await?;
        user
    };
    // The hash is computed whether or not the user exists or has a password (11.4 rule 3).
    let password_matches = match user.as_ref().and_then(|user| user.password_hash.as_ref()) {
        Some(hash) => password::verify(&input.password, hash).await,
        None => password::verify_nobody(&input.password).await,
    };
    let Some(user) = user.filter(|user| password_matches && user.status == UserStatus::Active)
    else {
        return Err(wrong_credentials());
    };

    let mut tx = storage.begin().await?;
    if !is_unchanged(&mut tx, &user).await? {
        tx.rollback().await?;
        return Err(wrong_credentials());
    }
    let started = start_session(&mut tx, user.id, &email_key).await?;
    tx.commit().await?;
    Ok(started)
}

/// Whether the user is still `active` with the hash the password was verified against: a reset
/// or a deactivation that committed while the password was verified wins.
async fn is_unchanged(tx: &mut Tx, verified: &UserRecord) -> Result<bool, Error> {
    Ok(store::find_user(tx, verified.id)
        .await?
        .is_some_and(|user| {
            user.status == UserStatus::Active && user.password_hash == verified.password_hash
        }))
}

/// Starts a session for a user inside `tx`, exactly as a successful sign-in does once the
/// password and the throttle have passed (11.4 rule 4): the user's sign-in throttle is removed,
/// a session is stored, and `last_sign_in_at` becomes now. `invitation_accept` and the test-mode
/// login (docs/spec/harness.md 5.3) start sessions through it.
pub(crate) async fn start_session(
    tx: &mut Tx,
    user: UserId,
    email_key: &str,
) -> Result<SessionStarted, Error> {
    let shared = tx.shared();
    let now = shared.clock.now();
    throttle::clear(tx, &throttle::sign_in_key(email_key)).await?;
    let secret = secret::Secret::generate()?;
    let session = SessionId::new();
    store::insert_session(tx, session, user, &secret.hash, now).await?;
    store::set_last_sign_in(tx, user, now).await?;
    Ok(SessionStarted {
        user,
        session,
        cookie: session_cookie(&secret.token, is_https(shared.sites.admin_origin())),
    })
}

/// Ends every session of a user inside `tx` (`DeactivateUser`, `password_reset`; 11.3); returns
/// how many ended.
pub(crate) async fn end_sessions(tx: &mut Tx, user: UserId) -> Result<u64, Error> {
    store::delete_sessions_of(tx, user, None).await
}

/// Ends every session of a user but `keep` inside `tx` (`ChangePassword` keeps the acting
/// session; 11.3, 11.7); returns how many ended.
pub(crate) async fn end_other_sessions(
    tx: &mut Tx,
    user: UserId,
    keep: SessionId,
) -> Result<u64, Error> {
    store::delete_sessions_of(tx, user, Some(keep)).await
}

/// The `Set-Cookie` value that hands out a session's secret (11.2 rule 5).
fn session_cookie(token: &str, secure: bool) -> String {
    cookie(token, ABSOLUTE_LIFETIME.as_secs(), secure)
}

/// The `Set-Cookie` value that clears the session cookie on sign-out (11.2 rule 5): no value,
/// `Max-Age=0`, the same path and flags.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the admin's sign-out route (S-25) sends it")
)]
pub(crate) fn cleared_cookie(admin_origin: &str) -> String {
    cookie("", 0, is_https(admin_origin))
}

fn cookie(value: &str, max_age: i64, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "{COOKIE}={value}; Path={COOKIE_PATH}; Max-Age={max_age}; HttpOnly{secure}; SameSite=Lax"
    )
}

/// Whether an origin has the scheme `https`.
fn is_https(origin: &str) -> bool {
    origin
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
}

/// What actions and reads run with, from the app context: the throttle counts with its reader.
pub(super) async fn runtime() -> Result<Arc<crate::action::Runtime>, Error> {
    laravel::resolve::<crate::action::Runtime>()
        .await
        .map(Into::into)
        .map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                format!(
                    "oxleaf::auth found no runtime; add OxleafServiceProvider to the app: {error}"
                ),
                ErrorData::None,
            )
        })
}

/// The app's storage, from the app context.
pub(super) async fn storage() -> Result<Arc<dyn Storage>, Error> {
    laravel::resolve::<dyn Storage>()
        .await
        .map(Into::into)
        .map_err(|error| {
            Error::new(
                ErrorKind::Internal,
                format!(
                    "oxleaf::auth found no storage; add OxleafServiceProvider to the app: {error}"
                ),
                ErrorData::None,
            )
        })
}

/// The one answer to every failed sign-in (11.4 rule 3).
fn wrong_credentials() -> Error {
    Error::new(
        ErrorKind::Unauthenticated,
        "The email or the password is not right.",
        ErrorData::None,
    )
}

/// The one answer to a request without a valid session (11.2 rule 2).
pub(crate) fn no_session() -> Error {
    Error::new(
        ErrorKind::Unauthenticated,
        "The request has no valid session.",
        ErrorData::None,
    )
}

fn rate_limited(retry_after_seconds: u32) -> Error {
    Error::new(
        ErrorKind::RateLimited,
        format!("Too many failed sign-ins for this email; try again in {retry_after_seconds} s."),
        ErrorData::RateLimited {
            retry_after_seconds,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cookie_carries_the_attributes_of_rule_5() {
        let token = "fixtureSessionTokenFixtureSessionTokenFixtu";

        assert_eq!(
            session_cookie(token, true),
            format!(
                "oxleaf_session={token}; Path=/admin; Max-Age=604800; HttpOnly; Secure; SameSite=Lax"
            )
        );
        assert_eq!(
            session_cookie(token, false),
            format!("oxleaf_session={token}; Path=/admin; Max-Age=604800; HttpOnly; SameSite=Lax")
        );
        assert_eq!(
            cleared_cookie("https://admin.oxleaf.test"),
            "oxleaf_session=; Path=/admin; Max-Age=0; HttpOnly; Secure; SameSite=Lax"
        );
        assert_eq!(
            cleared_cookie("http://localhost:8000"),
            "oxleaf_session=; Path=/admin; Max-Age=0; HttpOnly; SameSite=Lax"
        );
        assert!(is_https("HTTPS://admin.oxleaf.test"));
        assert!(!is_https("http://localhost"));
        assert!(!is_https("https:/"));
    }

    #[test]
    fn origins_compare_without_case_and_a_trailing_slash() {
        let post = Method::POST;
        let admin = "https://admin.oxleaf.test";

        assert!(check_origin(&post, Some("https://ADMIN.oxleaf.test"), admin).is_ok());
        assert!(
            check_origin(
                &post,
                Some("https://admin.oxleaf.test/"),
                "https://admin.oxleaf.test/"
            )
            .is_ok()
        );
        for refused in [
            Some("http://admin.oxleaf.test"),
            Some("https://admin.oxleaf.test:8443"),
            Some("https://admin.oxleaf.test.evil.example"),
            Some("null"),
            Some(""),
            None,
        ] {
            let error = check_origin(&post, refused, admin).expect_err("refused");
            assert_eq!(error.kind, ErrorKind::PermissionDenied, "{refused:?}");
            assert_eq!(
                error.data,
                ErrorData::PermissionDenied {
                    permission: None,
                    site: None,
                    reason: None
                }
            );
        }
        for method in [Method::PUT, Method::PATCH, Method::DELETE] {
            assert!(check_origin(&method, None, admin).is_err(), "{method}");
        }
        for method in [Method::GET, Method::HEAD, Method::OPTIONS] {
            assert!(
                check_origin(&method, Some("https://evil.example"), admin).is_ok(),
                "{method}"
            );
        }
    }

    #[test]
    fn the_debug_forms_name_no_password_and_no_secret() {
        let token = "fixtureSessionTokenFixtureSessionTokenFixtu";
        let started = SessionStarted {
            user: UserId::new(),
            session: SessionId::new(),
            cookie: session_cookie(token, true),
        };
        let input = SignIn {
            email: "ada@oxleaf.test".to_owned(),
            password: Password::from("oxleaf-fixture-password-1"),
        };

        let debug = format!("{started:?} {input:?}");

        assert!(!debug.contains(token), "{debug}");
        assert!(!debug.contains("oxleaf-fixture-password-1"), "{debug}");
        assert!(
            debug.contains("oxleaf_session=[redacted]; Path=/admin"),
            "{debug}"
        );
        assert!(debug.contains("ada@oxleaf.test"), "{debug}");
    }

    #[test]
    fn a_session_is_valid_for_8_idle_hours_and_7_days_while_its_user_is_active() {
        let at = |text: &str| -> Timestamp { text.parse().expect("a time") };
        let session = SessionRecord {
            id: SessionId::new(),
            user: UserId::new(),
            created_at: at("2026-12-01T12:00:00Z"),
            last_active_at: at("2026-12-07T20:00:00Z"),
            status: UserStatus::Active,
        };

        assert!(is_valid(&session, at("2026-12-08T03:59:59.999Z")));
        assert!(!is_valid(&session, at("2026-12-08T04:00:00Z")));
        let recent = SessionRecord {
            last_active_at: at("2026-12-08T11:00:00Z"),
            ..session
        };
        assert!(is_valid(&recent, at("2026-12-08T11:59:59.999Z")));
        assert!(!is_valid(&recent, at("2026-12-08T12:00:00Z")));
        for status in [UserStatus::Invited, UserStatus::Deactivated] {
            assert!(!is_valid(
                &SessionRecord { status, ..recent },
                at("2026-12-08T11:00:00Z")
            ));
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod kit_tests {
    use super::*;
    use crate::testing::{Fixture, TestApp};

    fn at(text: &str) -> Timestamp {
        text.parse().expect("an RFC 3339 time")
    }

    fn user(app: &TestApp, name: &str) -> UserId {
        UserId::from_uuid(app.id(&format!("user.{name}"))).expect("never nil")
    }

    async fn sessions_of(app: &TestApp, user: UserId) -> u64 {
        let rows = app
            .database()
            .query(
                "SELECT id FROM oxleaf_sessions WHERE user_id = $1",
                &[serde_json::json!(user.to_string())],
            )
            .await;
        u64::try_from(rows.len()).unwrap_or(u64::MAX)
    }

    /// Starts a session for a user of the UX fixture below `sign_in`.
    async fn started(app: &TestApp, name: &str) -> SessionStarted {
        let id = user(app, name);
        let mut tx = app.storage().begin().await.expect("a transaction");
        let started = start_session(&mut tx, id, &format!("{name}@oxleaf.test"))
            .await
            .expect("a session");
        tx.commit().await.expect("the commit");
        started
    }

    #[laravel::test]
    async fn the_helpers_end_all_sessions_of_a_user_or_all_but_one() {
        let app = TestApp::fixture(Fixture::Ux).await;
        let ada = user(&app, "ada");
        let paula = user(&app, "paula");
        let first = started(&app, "ada").await;
        let _second = started(&app, "ada").await;
        let _third = started(&app, "ada").await;
        let _other = started(&app, "paula").await;

        let mut tx = app.storage().begin().await.expect("a transaction");
        assert_eq!(end_other_sessions(&mut tx, ada, first.session).await, Ok(2));
        tx.commit().await.expect("the commit");
        assert_eq!(sessions_of(&app, ada).await, 1);
        let token = first.cookie
            ["oxleaf_session=".len()..first.cookie.find(';').expect("attributes")]
            .to_owned();
        let current = app.scope(async || authenticate_secret(&token).await).await;
        assert_eq!(current.map(|current| current.session), Ok(first.session));

        let mut tx = app.storage().begin().await.expect("a transaction");
        assert_eq!(end_sessions(&mut tx, ada).await, Ok(1));
        tx.commit().await.expect("the commit");
        assert_eq!(sessions_of(&app, ada).await, 0);
        // Another user's sessions stay.
        assert_eq!(sessions_of(&app, paula).await, 1);
    }

    #[laravel::test]
    async fn starting_a_session_clears_the_throttle_and_sets_the_last_sign_in() {
        let app = TestApp::fixture(Fixture::Ux).await;
        app.clock().set(at("2026-12-02T09:30:00Z"));
        throttle::attempt(
            &app.resolve::<crate::action::Runtime>().reader,
            "sign_in:eddie@oxleaf.test",
            SIGN_IN,
            at("2026-12-02T09:29:00Z"),
        )
        .await
        .expect("an attempt");
        assert_eq!(app.database().count("oxleaf_throttles").await, 1);

        let session = started(&app, "eddie").await;

        assert_eq!(app.database().count("oxleaf_throttles").await, 0);
        let rows = app
            .database()
            .query(
                "SELECT last_sign_in_at, version FROM oxleaf_users WHERE id = $1",
                &[serde_json::json!(session.user.to_string())],
            )
            .await;
        assert_eq!(
            serde_json::Value::Object(rows[0].clone()),
            serde_json::json!({ "last_sign_in_at": "2026-12-02T09:30:00.000Z", "version": 1 })
        );
        // The kit's admin origin is http: no `Secure`.
        assert!(
            session
                .cookie
                .ends_with("; Path=/admin; Max-Age=604800; HttpOnly; SameSite=Lax"),
            "{session:?}"
        );
    }
}
