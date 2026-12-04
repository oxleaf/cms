//! IDENT: Oxleaf's admin users, the guard and sessions (docs/spec/editorial-access.md 11).
//!
//! The tests whose names start with `ac_` are the checks of their ACs.

use std::time::Duration;

use chrono::{DateTime, Utc};
use laravel::http::Method;
use oxleaf::ErrorKind;
use oxleaf::action::{ErrorData, Principal};
use oxleaf::auth::provision::{self, ProvisionUser};
use oxleaf::auth::{
    AdminLanguage, AssignmentInput, CurrentUser, InvitationState, PanelLimit, RecentLeaf, Scope,
    SessionId, SessionStarted, SignIn, UiStateSet, UserStatus,
};
use oxleaf::editorial::Status;
use oxleaf::id::{LeafId, UserId};
use oxleaf::testing::ux::FIXTURE_IVY_INVITATION_TOKEN;
use oxleaf::testing::{
    CapturedMail, FIXTURE_PASSWORD, Fixture, TestApp, fixture_id, framework_execute,
};
use serde_json::{Value, json};

use crate::schemas::mini_note;

fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("an RFC 3339 time")
}

/// One assignment of a role on a site group or a site.
fn assignment(role: &str, scope: Scope, panels: PanelLimit) -> AssignmentInput {
    AssignmentInput {
        role: role.to_owned(),
        scope,
        panels,
    }
}

fn group(handle: &str) -> Scope {
    Scope::SiteGroup(handle.to_owned())
}

fn only(panels: &[&str]) -> PanelLimit {
    PanelLimit::Only(panels.iter().map(|panel| (*panel).to_owned()).collect())
}

/// An active user of `MiniNote`, Manager on `g`, with `FIXTURE_PASSWORD`.
fn zoe() -> ProvisionUser {
    ProvisionUser {
        id: None,
        name: "Zoe".to_owned(),
        email: "zoe@oxleaf.test".to_owned(),
        admin_language: AdminLanguage::En,
        password: Some(FIXTURE_PASSWORD.to_owned()),
        status: UserStatus::Active,
        assignments: vec![assignment("manager", group("g"), PanelLimit::All)],
        last_sign_in_at: None,
    }
}

/// Provisions a user in a transaction of its own, committed only when it succeeds.
#[allow(
    clippy::result_large_err,
    reason = "it hands on provision's result, whose error is oxleaf::Error"
)]
async fn provision(app: &TestApp, input: ProvisionUser) -> Result<UserId, oxleaf::Error> {
    let mut tx = app.storage().begin().await.expect("a transaction");
    let result = provision::user(&mut tx, input).await;
    match &result {
        Ok(_) => tx.commit().await.expect("the commit"),
        Err(_) => tx.rollback().await.expect("the rollback"),
    }
    result
}

/// The (path, key, args) of each problem of a `ValidationFailed` error.
fn problems(error: &oxleaf::Error) -> Vec<(String, String, Value)> {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    let ErrorData::ValidationFailed { problems } = &error.data else {
        panic!("no problems: {error:?}");
    };
    problems
        .iter()
        .map(|problem| {
            (
                problem.path.as_str().to_owned(),
                problem.key.clone(),
                Value::Object(problem.args.clone()),
            )
        })
        .collect()
}

/// The pointer of the one issue of an `InvalidInput` error.
fn pointer(error: &oxleaf::Error) -> String {
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    let ErrorData::InvalidInput { issues } = &error.data else {
        panic!("no issues: {error:?}");
    };
    assert_eq!(issues.len(), 1, "{issues:?}");
    issues[0].pointer.clone()
}

/// A password that is not `FIXTURE_PASSWORD`, and long enough to be a password.
const WRONG_PASSWORD: &str = "not-the-fixture-password";

fn user_id(app: &TestApp, name: &str) -> UserId {
    UserId::from_uuid(app.id(&format!("user.{name}"))).expect("never nil")
}

/// `oxleaf::auth::sign_in` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on sign_in's result, whose error is oxleaf::Error"
)]
async fn sign_in(
    app: &TestApp,
    email: &str,
    password: &str,
) -> Result<SessionStarted, oxleaf::Error> {
    let input = SignIn {
        email: email.to_owned(),
        password: password.to_owned(),
    };
    app.scope(async move || oxleaf::auth::sign_in(input).await)
        .await
}

/// `oxleaf::auth::session_reauth` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on session_reauth's result, whose error is oxleaf::Error"
)]
async fn session_reauth(
    app: &TestApp,
    email: &str,
    password: &str,
) -> Result<SessionStarted, oxleaf::Error> {
    let input = SignIn {
        email: email.to_owned(),
        password: password.to_owned(),
    };
    app.scope(async move || oxleaf::auth::session_reauth(input).await)
        .await
}

/// `oxleaf::auth::authenticate` for a request to `/admin` with this `Cookie` header, inside the
/// app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on authenticate's result, whose error is oxleaf::Error"
)]
async fn authenticate(app: &TestApp, cookie: Option<&str>) -> Result<CurrentUser, oxleaf::Error> {
    let mut request = laravel::axum::http::Request::builder().uri("http://localhost:8000/admin");
    if let Some(cookie) = cookie {
        request = request.header("cookie", cookie);
    }
    let request = laravel::http::Request::from_http(
        request
            .body(laravel::axum::body::Body::empty())
            .expect("a request"),
    );
    app.scope(async move || oxleaf::auth::authenticate(&request).await)
        .await
}

/// The `name=value` pair of a session's `Set-Cookie` value: what a browser sends back.
fn cookie_pair(started: &SessionStarted) -> &str {
    started
        .cookie
        .split(';')
        .next()
        .expect("a name and a value")
}

/// The secret a session's cookie hands out.
fn session_secret(started: &SessionStarted) -> &str {
    cookie_pair(started)
        .strip_prefix("oxleaf_session=")
        .expect("the cookie oxleaf_session")
}

fn retry_after(error: &oxleaf::Error) -> u32 {
    assert_eq!(error.kind, ErrorKind::RateLimited, "{error}");
    match error.data {
        ErrorData::RateLimited {
            retry_after_seconds,
        } => retry_after_seconds,
        _ => panic!("no retry delay: {error:?}"),
    }
}

/// The When of AC-IDENT-05: six sign-ins for `eddie` with a wrong password. Returns the six
/// results.
async fn six_wrong_sign_ins_for_eddie(app: &TestApp) -> Vec<oxleaf::Error> {
    let mut results = Vec::new();
    for _ in 0..6 {
        results.push(
            sign_in(app, "eddie@oxleaf.test", WRONG_PASSWORD)
                .await
                .expect_err("a wrong password signs nobody in"),
        );
    }
    results
}

// --- ACs ---------------------------------------------------------------------------------------

#[laravel::test]
async fn ac_ident_46_an_app_built_without_the_guard_registration_does_not_boot() {
    // With the call that `oxleaf:install` writes, the same registration boots.
    let _guarded = mini_note::builder().build().await;

    let failure = mini_note::builder()
        .without_guard()
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure.message.contains("oxleaf::auth::register_guard"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_ident_02_a_wrong_password_and_an_unknown_email_get_the_same_error() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let sessions = app.database().count("oxleaf_sessions").await;

    let wrong_password = sign_in(&app, "ada@oxleaf.test", WRONG_PASSWORD)
        .await
        .expect_err("a wrong password signs nobody in");
    let unknown_email = sign_in(&app, "nobody@oxleaf.test", "any password at all")
        .await
        .expect_err("an unknown email signs nobody in");

    assert_eq!(
        wrong_password.kind,
        ErrorKind::Unauthenticated,
        "{wrong_password}"
    );
    assert_eq!(
        unknown_email.kind,
        ErrorKind::Unauthenticated,
        "{unknown_email}"
    );
    assert_eq!(unknown_email, wrong_password);
    assert_eq!(unknown_email.to_json(), wrong_password.to_json());
    assert_eq!(app.database().count("oxleaf_sessions").await, sessions);
}

#[laravel::test]
async fn ac_ident_03_deactivated_and_invited_users_get_the_error_of_a_wrong_password() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let wrong_password = sign_in(&app, "ada@oxleaf.test", WRONG_PASSWORD)
        .await
        .expect_err("a wrong password signs nobody in");

    for email in ["dirk@oxleaf.test", "ivy@oxleaf.test"] {
        let error = sign_in(&app, email, FIXTURE_PASSWORD)
            .await
            .expect_err("the user cannot sign in");

        assert_eq!(error.kind, ErrorKind::Unauthenticated, "{email}: {error}");
        assert_eq!(error, wrong_password, "{email}");
        assert_eq!(error.to_json(), wrong_password.to_json(), "{email}");
    }
}

#[laravel::test]
async fn ac_ident_04_the_email_is_compared_trimmed_and_without_case() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let started = sign_in(&app, " ADA@Oxleaf.Test ", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");

    let ada = user_id(&app, "ada");
    assert_eq!(started.user, ada);
    let rows = app
        .database()
        .query(
            "SELECT user_id FROM oxleaf_sessions WHERE id = $1",
            &[json!(started.session.to_string())],
        )
        .await;
    assert_eq!(
        rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [json!({ "user_id": ada.to_string() })]
    );
}

#[laravel::test]
async fn ac_ident_05_the_sixth_failed_sign_in_within_a_minute_is_rate_limited() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let results = six_wrong_sign_ins_for_eddie(&app).await;

    for (attempt, error) in results[..5].iter().enumerate() {
        assert_eq!(
            error.kind,
            ErrorKind::Unauthenticated,
            "attempt {}: {error}",
            attempt + 1
        );
    }
    assert_eq!(retry_after(&results[5]), 60);
    assert_eq!(
        results[5].data,
        ErrorData::RateLimited {
            retry_after_seconds: 60
        }
    );
}

#[laravel::test]
async fn ac_ident_06_the_limit_holds_for_the_right_password_until_the_window_ends() {
    let app = TestApp::fixture(Fixture::Ux).await;
    six_wrong_sign_ins_for_eddie(&app).await;

    let first = sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD).await;
    app.clock().advance(Duration::from_secs(60));
    let second = sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD).await;

    let first = first.expect_err("still rate limited");
    assert_eq!(first.kind, ErrorKind::RateLimited, "{first}");
    let second = second.expect("the window ended");
    assert_eq!(second.user, user_id(&app, "eddie"));
}

#[laravel::test]
async fn ac_ident_07_a_successful_sign_in_starts_the_count_again() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut kinds = Vec::new();

    for password in [WRONG_PASSWORD; 4]
        .into_iter()
        .chain([FIXTURE_PASSWORD])
        .chain([WRONG_PASSWORD; 4])
    {
        let result = sign_in(&app, "eddie@oxleaf.test", password).await;
        kinds.push(result.err().map(|error| error.kind));
    }

    assert!(!kinds.contains(&Some(ErrorKind::RateLimited)), "{kinds:?}");
    let unauthenticated = Some(ErrorKind::Unauthenticated);
    assert_eq!(
        kinds,
        [
            unauthenticated,
            unauthenticated,
            unauthenticated,
            unauthenticated,
            None,
            unauthenticated,
            unauthenticated,
            unauthenticated,
            unauthenticated,
        ]
    );
}

#[laravel::test]
async fn ac_ident_08_the_limit_is_per_email() {
    let app = TestApp::fixture(Fixture::Ux).await;
    six_wrong_sign_ins_for_eddie(&app).await;

    let started = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in while eddie is rate limited");

    assert_eq!(started.user, user_id(&app, "ada"));
}

#[laravel::test]
async fn ac_ident_38_the_session_cookie_carries_its_attributes() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_ADMIN_URL", "https://admin.oxleaf.test")
        .build()
        .await;

    let started = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");

    let mut parts = started.cookie.split("; ");
    let (name, value) = parts
        .next()
        .and_then(|pair| pair.split_once('='))
        .expect("a name and a value");
    assert_eq!(name, "oxleaf_session", "{}", started.cookie);
    assert_eq!(value.len(), 43, "{value}");
    assert!(
        value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "{value}"
    );
    let mut attributes: Vec<&str> = parts.collect();
    attributes.sort_unstable();
    assert_eq!(
        attributes,
        [
            "HttpOnly",
            "Max-Age=604800",
            "Path=/admin",
            "SameSite=Lax",
            "Secure"
        ],
        "{}",
        started.cookie
    );
}

#[test]
fn ac_ident_39_an_unsafe_method_needs_the_admin_origin() {
    let admin = "https://admin.oxleaf.test";

    let same = oxleaf::auth::check_origin(&Method::POST, Some(admin), admin);
    let other = oxleaf::auth::check_origin(&Method::POST, Some("https://evil.example"), admin);
    let missing = oxleaf::auth::check_origin(&Method::POST, None, admin);
    let read = oxleaf::auth::check_origin(&Method::GET, None, admin);

    assert_eq!(same, Ok(()));
    assert_eq!(
        other.map_err(|error| error.kind),
        Err(ErrorKind::PermissionDenied)
    );
    assert_eq!(
        missing.map_err(|error| error.kind),
        Err(ErrorKind::PermissionDenied)
    );
    assert_eq!(read, Ok(()));
}

#[laravel::test]
async fn ac_ident_49_session_reauth_and_sign_in_count_on_one_throttle() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let mut reauths = Vec::new();
    for _ in 0..5 {
        reauths.push(session_reauth(&app, "eddie@oxleaf.test", WRONG_PASSWORD).await);
    }
    let signed_in = sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD).await;

    for (attempt, result) in reauths.iter().enumerate() {
        assert_eq!(
            result.as_ref().err().map(|error| error.kind),
            Some(ErrorKind::Unauthenticated),
            "reauth {}",
            attempt + 1
        );
    }
    assert_eq!(
        signed_in.err().map(|error| error.kind),
        Some(ErrorKind::RateLimited)
    );
}

// --- Sessions: what later ACs stand on ---------------------------------------------------------

#[laravel::test]
async fn a_sign_in_stores_the_session_by_the_hash_of_its_secret_and_sets_the_last_sign_in() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock().set(at("2026-12-02T09:30:00.250Z"));
    sign_in(&app, "ada@oxleaf.test", WRONG_PASSWORD)
        .await
        .expect_err("a wrong password");
    assert_eq!(app.database().count("oxleaf_throttles").await, 1);

    let started = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");

    let ada = user_id(&app, "ada");
    let rows = app
        .database()
        .query(
            "SELECT id, user_id, secret_hash, created_at, last_active_at FROM oxleaf_sessions",
            &[],
        )
        .await;
    assert_eq!(
        rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [json!({
            "id": started.session.to_string(),
            "user_id": ada.to_string(),
            "secret_hash": sha256_hex(session_secret(&started)),
            "created_at": "2026-12-02T09:30:00.250Z",
            "last_active_at": "2026-12-02T09:30:00.250Z",
        })]
    );
    let rows = app
        .database()
        .query(
            "SELECT last_sign_in_at, version FROM oxleaf_users WHERE id = $1",
            &[json!(ada.to_string())],
        )
        .await;
    assert_eq!(
        Value::Object(rows[0].clone()),
        json!({ "last_sign_in_at": "2026-12-02T09:30:00.250Z", "version": 1 })
    );
    // The success removed the throttle row.
    assert_eq!(app.database().count("oxleaf_throttles").await, 0);
    // The kit's admin origin is `http`: the cookie has no `Secure`.
    assert_eq!(
        started.cookie,
        format!(
            "{}; Path=/admin; Max-Age=604800; HttpOnly; SameSite=Lax",
            cookie_pair(&started)
        )
    );
    assert!(
        !format!("{started:?}").contains(session_secret(&started)),
        "{started:?}"
    );
}

#[laravel::test]
async fn the_wait_is_rounded_up_and_a_refused_attempt_does_not_extend_the_window() {
    let app = TestApp::fixture(Fixture::Ux).await;
    for _ in 0..5 {
        sign_in(&app, "eddie@oxleaf.test", WRONG_PASSWORD)
            .await
            .expect_err("a wrong password");
    }

    let mut waits = Vec::new();
    for millis in [500, 29_300, 29_699] {
        app.clock().advance(Duration::from_millis(millis));
        let error = sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
            .await
            .expect_err("rate limited");
        waits.push(retry_after(&error));
    }
    assert_eq!(waits, [60, 31, 1]);

    // 60 seconds after the first failure the window ends; a failure starts a new one.
    app.clock().advance(Duration::from_millis(501));
    let error = sign_in(&app, "eddie@oxleaf.test", WRONG_PASSWORD)
        .await
        .expect_err("a wrong password");
    assert_eq!(error.kind, ErrorKind::Unauthenticated, "{error}");
    let rows = app
        .database()
        .query(
            "SELECT \"key\", window_started_at, \"count\" FROM oxleaf_throttles",
            &[],
        )
        .await;
    assert_eq!(
        rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [json!({
            "key": "sign_in:eddie@oxleaf.test",
            "window_started_at": "2026-12-01T12:01:00.000Z",
            "count": 1,
        })]
    );
}

#[laravel::test]
async fn authenticate_resolves_the_cookie_and_refreshes_the_activity_after_a_minute() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let started = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");
    let cookie = format!("theme=dark; {}", cookie_pair(&started));
    let last_active = async || {
        app.database()
            .query(
                "SELECT last_active_at FROM oxleaf_sessions WHERE id = $1",
                &[json!(started.session.to_string())],
            )
            .await[0]["last_active_at"]
            .clone()
    };

    app.clock().advance(Duration::from_secs(60));
    let current = authenticate(&app, Some(&cookie)).await;
    assert_eq!(
        current,
        Ok(CurrentUser {
            user: user_id(&app, "ada"),
            session: started.session
        })
    );
    // Not more than 60 seconds old: unchanged.
    assert_eq!(last_active().await, json!("2026-12-01T12:00:00.000Z"));

    app.clock().advance(Duration::from_millis(1));
    authenticate(&app, Some(&cookie))
        .await
        .expect("still signed in");
    assert_eq!(last_active().await, json!("2026-12-01T12:01:00.001Z"));

    // 8 hours after the last request the session has ended.
    app.clock().set(at("2026-12-01T20:01:00Z"));
    authenticate(&app, Some(&cookie))
        .await
        .expect("7:59:59.999 after the last request");
    app.clock().set(at("2026-12-02T04:01:00Z"));
    let ended = authenticate(&app, Some(&cookie))
        .await
        .expect_err("8 hours after the last request");
    assert_eq!(ended.kind, ErrorKind::Unauthenticated, "{ended}");
}

#[laravel::test]
async fn a_session_ends_seven_days_after_sign_in_however_active() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let started = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");
    let cookie = cookie_pair(&started).to_owned();

    // A request every 7 hours: 23 of them fall within the 7 days, the 24th lands on the end.
    for step in 1..=23 {
        app.clock().advance(Duration::from_secs(7 * 3600));
        authenticate(&app, Some(&cookie))
            .await
            .unwrap_or_else(|error| panic!("request {step}: {error}"));
    }
    app.clock().advance(Duration::from_secs(7 * 3600));
    let ended = authenticate(&app, Some(&cookie))
        .await
        .expect_err("7 days after sign-in");
    assert_eq!(ended.kind, ErrorKind::Unauthenticated, "{ended}");
}

#[laravel::test]
async fn authenticate_refuses_a_missing_unknown_or_malformed_cookie_alike() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let started = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");

    let mut errors = Vec::new();
    for cookie in [
        None,
        Some("theme=dark"),
        Some("oxleaf_session=randomSecretRandomSecretRandomSecretRandomSe"),
        Some("oxleaf_session=not-a-secret"),
        Some("oxleaf_session="),
    ] {
        errors.push(
            authenticate(&app, cookie)
                .await
                .expect_err("no valid session"),
        );
    }

    assert_eq!(errors[0].kind, ErrorKind::Unauthenticated, "{}", errors[0]);
    assert!(errors.iter().all(|error| *error == errors[0]), "{errors:?}");
    // The session id is not the secret.
    let by_id = format!("oxleaf_session={}", started.session);
    assert_eq!(
        authenticate(&app, Some(&by_id)).await,
        Err(errors[0].clone())
    );
}

#[laravel::test]
async fn sign_out_ends_only_that_session() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let first = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");
    let second = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in again");
    assert_ne!(first.session, second.session);
    assert_ne!(session_secret(&first), session_secret(&second));

    let session = first.session;
    app.scope(async move || oxleaf::auth::sign_out(session).await)
        .await
        .expect("signed out");
    // Signing out of a session that has ended succeeds too.
    app.scope(async move || oxleaf::auth::sign_out(session).await)
        .await
        .expect("signed out again");

    let ended = authenticate(&app, Some(cookie_pair(&first))).await;
    assert_eq!(
        ended.err().map(|error| error.kind),
        Some(ErrorKind::Unauthenticated)
    );
    let current = authenticate(&app, Some(cookie_pair(&second)))
        .await
        .expect("the other session stays");
    assert_eq!(current.session, second.session);
    assert_eq!(app.database().count("oxleaf_sessions").await, 1);
}

// --- What later ACs stand on: users, provisioning and `MiniNote` -------------------------------

#[laravel::test]
async fn mini_note_holds_its_users_and_its_content() {
    let app = mini_note::build().await;

    let users = app
        .database()
        .query(
            "SELECT name, email, status FROM oxleaf_users ORDER BY email_key",
            &[],
        )
        .await;
    assert_eq!(
        users.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [
            json!({ "name": "Ed Editor", "email": "ed@oxleaf.test", "status": "active" }),
            json!({ "name": "Mia Manager", "email": "mia@oxleaf.test", "status": "active" }),
            json!({ "name": "Pat Publisher", "email": "pat@oxleaf.test", "status": "active" }),
        ]
    );
    for (name, role) in [("mia", "manager"), ("pat", "pub-only"), ("ed", "edit-only")] {
        let id = UserId::from_uuid(fixture_id(&format!("user.{name}"))).expect("never nil");
        assert_eq!(app.as_user(name).principal(), &Principal::admin(id));
        let roles = app
            .database()
            .query(
                "SELECT role, site_group FROM oxleaf_role_assignments WHERE user_id = $1",
                &[json!(id.to_string())],
            )
            .await;
        assert_eq!(
            roles.into_iter().map(Value::Object).collect::<Vec<_>>(),
            [json!({ "role": role, "site_group": "g" })],
            "{name}"
        );
    }

    let storage = app.storage();
    let root = LeafId::from_uuid(app.id("note.root")).expect("never nil");
    let first = LeafId::from_uuid(app.id("note.first")).expect("never nil");
    let head = storage
        .head(root, "g-en")
        .await
        .expect("head reads")
        .expect("note.root on g-en");
    assert_eq!(
        (head.status, head.title.as_str()),
        (Status::Published, "Root")
    );
    assert_eq!(head.published_at, Some(at("2026-12-01T12:00:00Z")));
    // The stamp names its actor from `oxleaf_users`.
    assert_eq!(head.draft_actor_names.name.as_deref(), Some("Mia Manager"));
    let head = storage
        .head(first, "g-en")
        .await
        .expect("head reads")
        .expect("note.first on g-en");
    assert_eq!((head.status, head.title.as_str()), (Status::Draft, "First"));
    let found = storage
        .resolve_path("g-en", "/first", oxleaf::storage::Variant::Draft)
        .await
        .expect("the path resolves");
    assert_eq!(found.map(|leaf| leaf.summary.id), Some(first));
    for leaf in [root, first] {
        let nl = storage.head(leaf, "g-nl").await.expect("head reads");
        assert!(
            nl.as_ref()
                .is_none_or(|head| head.status == Status::Disabled),
            "{nl:?}"
        );
    }
}

#[laravel::test]
async fn provision_creates_a_user_inside_the_callers_transaction() {
    let app = mini_note::builder().build().await;
    app.clock().set(at("2026-12-02T08:15:30.250Z"));

    let mut tx = app.storage().begin().await.expect("a transaction");
    let created = provision::user(&mut tx, zoe()).await.expect("provisioned");
    // Nothing is visible outside the transaction before the commit.
    assert_eq!(app.database().count("oxleaf_users").await, 3);
    tx.commit().await.expect("the commit");

    assert_eq!(app.database().count("oxleaf_users").await, 4);
    let rows = app
        .database()
        .query(
            "SELECT name, email, email_key, status, version, theme, created_at, updated_at, \
             updated_by_kind FROM oxleaf_users WHERE id = $1",
            &[json!(created.to_string())],
        )
        .await;
    assert_eq!(
        Value::Object(rows[0].clone()),
        json!({
            "name": "Zoe", "email": "zoe@oxleaf.test", "email_key": "zoe@oxleaf.test",
            "status": "active", "version": 1, "theme": "system",
            "created_at": "2026-12-02T08:15:30.250Z", "updated_at": "2026-12-02T08:15:30.250Z",
            "updated_by_kind": "system"
        })
    );
    // No permission check, no audit, no mail, no session, no invitation.
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
    assert_eq!(app.database().count("oxleaf_invitations").await, 0);

    // A name and an email are stored trimmed; the email keeps its case, its key is lowercased.
    let mut padded = zoe();
    padded.name = "  Zed Zebra  ".to_owned();
    padded.email = " Zed.Zebra@Oxleaf.Test ".to_owned();
    let zed = provision(&app, padded).await.expect("provisioned");
    let rows = app
        .database()
        .query(
            "SELECT name, email, email_key FROM oxleaf_users WHERE id = $1",
            &[json!(zed.to_string())],
        )
        .await;
    assert_eq!(
        Value::Object(rows[0].clone()),
        json!({ "name": "Zed Zebra", "email": "Zed.Zebra@Oxleaf.Test", "email_key": "zed.zebra@oxleaf.test" })
    );
}

#[laravel::test]
async fn provision_checks_the_form_rules_and_stores_nothing_when_one_fails() {
    let app = mini_note::builder().build().await;

    let mut input = zoe();
    input.name = "   ".to_owned();
    input.email = " MIA@Oxleaf.Test ".to_owned();
    input.password = Some("short".to_owned());
    input.assignments = vec![
        assignment("manager", group("g"), PanelLimit::All),
        assignment("pub-only", group("g"), only(&[])),
    ];
    let error = provision(&app, input).await.expect_err("refused");
    assert_eq!(
        problems(&error),
        [
            (
                "name".to_owned(),
                "validation.required".to_owned(),
                json!({})
            ),
            ("email".to_owned(), "users.emailTaken".to_owned(), json!({})),
            (
                "password".to_owned(),
                "auth.passwordTooShort".to_owned(),
                json!({ "min": 12 })
            ),
            (
                "assignments.1.panels".to_owned(),
                "users.choosePanel".to_owned(),
                json!({})
            ),
        ]
    );

    let mut input = zoe();
    input.name = "N".repeat(121);
    input.email = "not an email".to_owned();
    input.password = Some("p".repeat(129));
    input.assignments = Vec::new();
    let error = provision(&app, input).await.expect_err("refused");
    assert_eq!(
        problems(&error),
        [
            (
                "name".to_owned(),
                "validation.maxLength".to_owned(),
                json!({ "max": 120 })
            ),
            ("email".to_owned(), "validation.email".to_owned(), json!({})),
            (
                "password".to_owned(),
                "auth.passwordTooLong".to_owned(),
                json!({ "max": 128 })
            ),
            (
                "assignments".to_owned(),
                "users.rolesRequired".to_owned(),
                json!({})
            ),
        ]
    );
    // The error names no password.
    assert!(!format!("{error:?}").contains(&"p".repeat(129)));

    assert_eq!(app.database().count("oxleaf_users").await, 3);
    assert_eq!(app.database().count("oxleaf_role_assignments").await, 3);
}

#[laravel::test]
async fn provision_refuses_handles_that_are_not_registered() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let refused = async |assignments: Vec<AssignmentInput>| {
        let mut input = zoe();
        input.assignments = assignments;
        pointer(&provision(&app, input).await.expect_err("refused"))
    };

    assert_eq!(
        refused(vec![assignment(
            "no-such-role",
            group("demo"),
            PanelLimit::All
        )])
        .await,
        "/assignments/0/role"
    );
    assert_eq!(
        refused(vec![
            assignment("editor", group("demo"), PanelLimit::All),
            assignment("editor", group("no-such-group"), PanelLimit::All),
        ])
        .await,
        "/assignments/1/scope/site_group"
    );
    assert_eq!(
        refused(vec![assignment(
            "editor",
            Scope::Site("no-such-site".to_owned()),
            PanelLimit::All
        )])
        .await,
        "/assignments/0/scope/site"
    );
    assert_eq!(
        refused(vec![assignment(
            "editor",
            group("demo"),
            only(&["news", "no-such-panel"])
        )])
        .await,
        "/assignments/0/panels/1"
    );
    // `categories` is a panel of `demo`, not of `brand-b`.
    assert_eq!(
        refused(vec![assignment(
            "editor",
            group("brand-b"),
            only(&["categories"])
        )])
        .await,
        "/assignments/0/panels/0"
    );
    assert_eq!(
        refused(vec![assignment(
            "editor",
            Scope::Site("brand-b-en".to_owned()),
            only(&["categories"])
        )])
        .await,
        "/assignments/0/panels/0"
    );
    assert_eq!(app.database().count("oxleaf_users").await, 8);
}

#[laravel::test]
async fn provision_stores_equal_assignments_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut input = zoe();
    input.assignments = vec![
        assignment("editor", group("demo"), only(&["news", "news"])),
        assignment("viewer", Scope::Site("demo-nl".to_owned()), PanelLimit::All),
        assignment("editor", group("demo"), only(&["news"])),
        assignment("viewer", Scope::Site("demo-nl".to_owned()), PanelLimit::All),
    ];

    let user = provision(&app, input).await.expect("provisioned");

    let rows = app
        .database()
        .query(
            "SELECT id, role, site_group, site, CAST(panels AS TEXT) AS panels \
             FROM oxleaf_role_assignments WHERE user_id = $1 ORDER BY role",
            &[json!(user.to_string())],
        )
        .await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(
        json!([
            rows[0]["role"],
            rows[0]["site_group"],
            rows[0]["site"],
            rows[0]["panels"]
        ]),
        json!(["editor", "demo", null, "[\"news\"]"])
    );
    assert_eq!(
        json!([
            rows[1]["role"],
            rows[1]["site_group"],
            rows[1]["site"],
            rows[1]["panels"]
        ]),
        json!(["viewer", "demo", "demo-nl", null])
    );
    assert_ne!(rows[0]["id"], rows[1]["id"]);
}

#[laravel::test]
async fn provision_stores_an_invitation_by_the_hash_of_its_token() {
    let app = mini_note::builder().build().await;
    let mut invited = zoe();
    invited.password = None;
    invited.status = UserStatus::Invited;
    let zoe = provision(&app, invited).await.expect("provisioned");
    app.clock().set(at("2026-12-03T10:00:00Z"));

    let mut tx = app.storage().begin().await.expect("a transaction");
    let token = provision::invitation(&mut tx, zoe, None, at("2026-12-10T10:00:00Z"))
        .await
        .expect("an invitation");
    tx.commit().await.expect("the commit");

    assert_eq!(token.len(), 43);
    assert!(
        token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "{token}"
    );
    let rows = app
        .database()
        .query(
            "SELECT user_id, token_hash, created_at, expires_at FROM oxleaf_invitations",
            &[],
        )
        .await;
    assert_eq!(
        rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [json!({
            "user_id": zoe.to_string(),
            "token_hash": sha256_hex(&token),
            "created_at": "2026-12-03T10:00:00.000Z",
            "expires_at": "2026-12-10T10:00:00.000Z",
        })]
    );

    // A fixed token replaces the earlier invitation: one per user.
    let fixed = "fixtureInvitationTokenFixtureInvitationToke";
    let mut tx = app.storage().begin().await.expect("a transaction");
    let returned = provision::invitation(&mut tx, zoe, Some(fixed), at("2026-12-11T10:00:00Z"))
        .await
        .expect("an invitation");
    tx.commit().await.expect("the commit");
    assert_eq!(returned, fixed);
    let rows = app
        .database()
        .query("SELECT token_hash FROM oxleaf_invitations", &[])
        .await;
    assert_eq!(
        rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [json!({ "token_hash": sha256_hex(fixed) })]
    );

    let mut tx = app.storage().begin().await.expect("a transaction");
    let mia = UserId::from_uuid(fixture_id("user.mia")).expect("never nil");
    let active = provision::invitation(&mut tx, mia, None, at("2026-12-10T10:00:00Z"))
        .await
        .expect_err("mia is active");
    assert_eq!(active.kind, ErrorKind::Conflict);
    assert!(
        matches!(&active.data, ErrorData::Conflict { reason, .. } if reason == "not_invited"),
        "{active:?}"
    );
    let unknown = provision::invitation(&mut tx, UserId::new(), None, at("2026-12-10T10:00:00Z"))
        .await
        .expect_err("no such user");
    assert_eq!(unknown.kind, ErrorKind::NotFound);
    let malformed = provision::invitation(
        &mut tx,
        zoe,
        Some("not-an-invitation-token"),
        at("2026-12-10T10:00:00Z"),
    )
    .await
    .expect_err("not a token");
    assert_eq!(pointer(&malformed), "/token");
    tx.rollback().await.expect("the rollback");
}

// --- Password reset, invitations and mail (11.5, 11.6, 11.8) ------------------------------------

/// The admin origin of every app the kit builds (docs/spec/harness.md 4.2).
const ADMIN_ORIGIN: &str = "http://localhost:8000";

/// A valid new password of 14 characters.
const NEW_PASSWORD: &str = "new-password-1";

/// `oxleaf::auth::password_forgot` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on password_forgot's result, whose error is oxleaf::Error"
)]
async fn password_forgot(app: &TestApp, email: &str) -> Result<(), oxleaf::Error> {
    let email = email.to_owned();
    app.scope(async move || oxleaf::auth::password_forgot(&email).await)
        .await
}

/// `oxleaf::auth::password_reset_check` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on password_reset_check's result, whose error is oxleaf::Error"
)]
async fn password_reset_check(app: &TestApp, token: &str) -> Result<bool, oxleaf::Error> {
    let token = token.to_owned();
    app.scope(async move || oxleaf::auth::password_reset_check(&token).await)
        .await
}

/// `oxleaf::auth::password_reset` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on password_reset's result, whose error is oxleaf::Error"
)]
async fn password_reset(app: &TestApp, token: &str, password: &str) -> Result<(), oxleaf::Error> {
    let (token, password) = (token.to_owned(), password.to_owned());
    app.scope(async move || oxleaf::auth::password_reset(&token, &password).await)
        .await
}

/// `oxleaf::auth::invitation_check` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on invitation_check's result, whose error is oxleaf::Error"
)]
async fn invitation_check(app: &TestApp, token: &str) -> Result<InvitationState, oxleaf::Error> {
    let token = token.to_owned();
    app.scope(async move || oxleaf::auth::invitation_check(&token).await)
        .await
}

/// `oxleaf::auth::invitation_accept` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on invitation_accept's result, whose error is oxleaf::Error"
)]
async fn invitation_accept(
    app: &TestApp,
    token: &str,
    password: &str,
) -> Result<SessionStarted, oxleaf::Error> {
    let (token, password) = (token.to_owned(), password.to_owned());
    app.scope(async move || oxleaf::auth::invitation_accept(&token, &password).await)
        .await
}

/// The reason of a `Conflict` error.
fn conflict_reason(error: &oxleaf::Error) -> String {
    assert_eq!(error.kind, ErrorKind::Conflict, "{error}");
    match &error.data {
        ErrorData::Conflict { reason, details } => {
            assert_eq!(details, &json!({}), "{error:?}");
            reason.clone()
        }
        _ => panic!("no reason: {error:?}"),
    }
}

/// The token of a reset mail: what its one link ends with.
fn reset_token(mail: &CapturedMail) -> String {
    assert_eq!(mail.links.len(), 1, "{mail:?}");
    mail.links[0]
        .strip_prefix(&format!("{ADMIN_ORIGIN}/admin/reset-password/"))
        .unwrap_or_else(|| panic!("not a reset link: {mail:?}"))
        .to_owned()
}

/// The When of AC-IDENT-12: `password_forgot` for `eddie`. Returns the token of the mail.
async fn forgot_for_eddie(app: &TestApp) -> String {
    password_forgot(app, "eddie@oxleaf.test")
        .await
        .expect("password_forgot succeeds");
    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    reset_token(&mails[0])
}

/// Sets the status of a user, below every operation.
async fn set_status(app: &TestApp, email_key: &str, status: &str) {
    let mut tx = app.storage().begin().await.expect("a transaction");
    let changed = framework_execute(
        &mut tx,
        "UPDATE oxleaf_users SET status = $1 WHERE email_key = $2",
        &[json!(status), json!(email_key)],
    )
    .await;
    tx.commit().await.expect("the commit");
    assert_eq!(changed, 1, "{email_key}");
}

/// The rows of a query as JSON objects.
async fn rows(app: &TestApp, sql: &str, params: &[Value]) -> Vec<Value> {
    app.database()
        .query(sql, params)
        .await
        .into_iter()
        .map(Value::Object)
        .collect()
}

#[laravel::test]
async fn ac_ident_12_a_forgotten_password_mails_one_reset_link() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let result = password_forgot(&app, "eddie@oxleaf.test").await;

    assert_eq!(result, Ok(()));
    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].to, "eddie@oxleaf.test");
    assert_eq!(mails[0].subject, "Reset your Oxleaf password");
    assert_eq!(mails[0].links.len(), 1, "{:?}", mails[0]);
    assert!(
        mails[0].links[0].starts_with(&format!("{ADMIN_ORIGIN}/admin/reset-password/")),
        "{:?}",
        mails[0]
    );
}

#[laravel::test]
async fn ac_ident_13_an_unknown_invited_or_deactivated_address_gets_no_mail() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let mut results = Vec::new();
    for email in ["nobody@oxleaf.test", "dirk@oxleaf.test", "ivy@oxleaf.test"] {
        results.push((email, password_forgot(&app, email).await));
    }

    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
    // The result of AC-IDENT-12, for an address that gets a mail.
    let mailed = password_forgot(&app, "eddie@oxleaf.test").await;
    assert_eq!(app.mailbox().len(), 1);
    for (email, result) in results {
        assert_eq!(result, mailed, "{email}");
        assert_eq!(result, Ok(()), "{email}");
    }
}

#[laravel::test]
async fn ac_ident_15_a_used_reset_token_is_invalid() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // Given AC-IDENT-14 completed: AC-IDENT-12, `eddie` signed in, and the reset with the token.
    let token = forgot_for_eddie(&app).await;
    sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("eddie signs in");
    password_reset(&app, &token, NEW_PASSWORD)
        .await
        .expect("the first reset succeeds");

    let again = password_reset(&app, &token, NEW_PASSWORD).await;
    let check = password_reset_check(&app, &token).await;

    let again = again.expect_err("the token was used");
    assert_eq!(conflict_reason(&again), "token_invalid");
    assert_eq!(check, Ok(false));
}

#[laravel::test]
async fn ac_ident_16_a_reset_token_expires_60_minutes_after_the_mail() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let token = forgot_for_eddie(&app).await;

    app.clock().set(at("2026-12-01T12:59:59Z"));
    let check = password_reset_check(&app, &token).await;
    app.clock().set(at("2026-12-01T13:00:00Z"));
    let reset = password_reset(&app, &token, NEW_PASSWORD).await;

    assert_eq!(check, Ok(true));
    let reset = reset.expect_err("the token expired");
    assert_eq!(conflict_reason(&reset), "token_expired");
    // The password did not change.
    sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("the old password still works");
}

#[laravel::test]
async fn ac_ident_17_a_reset_checks_the_password_rules_and_keeps_the_token() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let token = forgot_for_eddie(&app).await;

    let short = password_reset(&app, &token, "short").await;
    let long = password_reset(&app, &token, &"a".repeat(129)).await;

    assert_eq!(
        problems(&short.expect_err("too short")),
        [(
            "password".to_owned(),
            "auth.passwordTooShort".to_owned(),
            json!({ "min": 12 })
        )]
    );
    assert_eq!(
        problems(&long.expect_err("too long")),
        [(
            "password".to_owned(),
            "auth.passwordTooLong".to_owned(),
            json!({ "max": 128 })
        )]
    );
    assert_eq!(password_reset_check(&app, &token).await, Ok(true));
}

#[laravel::test]
async fn ac_ident_18_at_most_three_reset_mails_go_out_per_hour() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let mut results = Vec::new();
    for _ in 0..4 {
        results.push(password_forgot(&app, "eddie@oxleaf.test").await);
    }

    assert_eq!(results, [Ok(()), Ok(()), Ok(()), Ok(())]);
    let mails = app.mailbox();
    assert_eq!(mails.len(), 3, "{mails:?}");
    assert!(mails.iter().all(|mail| mail.to == "eddie@oxleaf.test"));
}

#[laravel::test]
async fn ac_ident_24_an_invitation_expires_at_its_expiry_time() {
    let app = TestApp::fixture(Fixture::Ux).await;

    app.clock().set(at("2026-12-07T15:59:59Z"));
    let pending = invitation_check(&app, FIXTURE_IVY_INVITATION_TOKEN).await;
    app.clock().set(at("2026-12-07T16:00:00Z"));
    let expired = invitation_check(&app, FIXTURE_IVY_INVITATION_TOKEN).await;
    let accepted = invitation_accept(&app, FIXTURE_IVY_INVITATION_TOKEN, NEW_PASSWORD).await;

    assert_eq!(
        pending,
        Ok(InvitationState::Pending {
            email: "ivy@oxleaf.test".to_owned(),
            name: "Ivy Invited".to_owned(),
        })
    );
    assert_eq!(expired, Ok(InvitationState::Expired));
    let accepted = accepted.expect_err("the invitation expired");
    assert_eq!(conflict_reason(&accepted), "token_expired");
}

#[laravel::test]
async fn ac_ident_25_an_unknown_invitation_token_is_invalid() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let state = invitation_check(&app, "not-an-invitation-token").await;

    assert_eq!(state, Ok(InvitationState::Invalid));
    // The pending invitation of the fixture is told apart from it.
    assert!(matches!(
        invitation_check(&app, FIXTURE_IVY_INVITATION_TOKEN).await,
        Ok(InvitationState::Pending { .. })
    ));
}

#[laravel::test]
async fn password_forgot_stores_the_token_by_its_hash_for_60_minutes_and_mails_its_link() {
    let app = TestApp::fixture(Fixture::Ux).await;

    // The email is compared trimmed and without case; the mail goes to the stored address.
    password_forgot(&app, " EDDIE@Oxleaf.Test ")
        .await
        .expect("password_forgot succeeds");

    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    let token = reset_token(&mails[0]);
    assert_eq!(token.len(), 43, "{token}");
    assert_eq!(
        mails[0],
        CapturedMail {
            to: "eddie@oxleaf.test".to_owned(),
            subject: "Reset your Oxleaf password".to_owned(),
            text: format!(
                "Hi Eddie Editor, use this link within 60 minutes to choose a new password: \
                 {ADMIN_ORIGIN}/admin/reset-password/{token}. If you didn't ask for this, you \
                 can ignore this mail."
            ),
            links: vec![format!("{ADMIN_ORIGIN}/admin/reset-password/{token}")],
        }
    );
    assert_eq!(
        rows(
            &app,
            "SELECT user_id, token_hash, created_at, expires_at FROM oxleaf_password_resets",
            &[]
        )
        .await,
        [json!({
            "user_id": user_id(&app, "eddie").to_string(),
            "token_hash": sha256_hex(&token),
            "created_at": "2026-12-01T12:00:00.000Z",
            "expires_at": "2026-12-01T13:00:00.000Z",
        })]
    );
    assert_eq!(
        rows(&app, "SELECT \"key\", \"count\" FROM oxleaf_throttles", &[]).await,
        [json!({ "key": "forgot:eddie@oxleaf.test", "count": 1 })]
    );
}

#[laravel::test]
async fn a_dutch_user_gets_the_dutch_reset_mail() {
    let app = TestApp::fixture(Fixture::Ux).await;

    password_forgot(&app, "tess@oxleaf.test")
        .await
        .expect("password_forgot succeeds");

    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    let token = reset_token(&mails[0]);
    assert_eq!(mails[0].subject, "Stel je Oxleaf-wachtwoord opnieuw in");
    assert_eq!(
        mails[0].text,
        format!(
            "Hoi Tess Translator, gebruik deze link binnen 60 minuten om een nieuw wachtwoord te \
             kiezen: {ADMIN_ORIGIN}/admin/reset-password/{token}. Heb je hier niet om gevraagd, \
             dan kun je deze mail negeren."
        )
    );
}

#[laravel::test]
async fn a_failed_mail_hand_off_is_unavailable_and_stores_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.fail_next_mail();

    let failed = password_forgot(&app, "eddie@oxleaf.test").await;

    let failed = failed.expect_err("the hand-off failed");
    assert_eq!(failed.kind, ErrorKind::Unavailable, "{failed}");
    assert!(app.mailbox().is_empty());
    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
    assert_eq!(app.database().count("oxleaf_throttles").await, 0);

    // The failure is used up: the next hand-off goes through.
    password_forgot(&app, "eddie@oxleaf.test")
        .await
        .expect("the next mail goes out");
    assert_eq!(app.mailbox().len(), 1);
    assert_eq!(app.database().count("oxleaf_password_resets").await, 1);
}

#[laravel::test]
async fn the_reset_mail_limit_ends_an_hour_after_the_first_mail() {
    let app = TestApp::fixture(Fixture::Ux).await;
    for _ in 0..3 {
        password_forgot(&app, "eddie@oxleaf.test")
            .await
            .expect("a mail");
    }

    app.clock().set(at("2026-12-01T12:59:59.999Z"));
    password_forgot(&app, "eddie@oxleaf.test")
        .await
        .expect("answered as usual");
    assert_eq!(app.mailbox().len(), 3);
    assert_eq!(app.database().count("oxleaf_password_resets").await, 3);

    app.clock().set(at("2026-12-01T13:00:00Z"));
    password_forgot(&app, "eddie@oxleaf.test")
        .await
        .expect("a mail");
    assert_eq!(app.mailbox().len(), 4);
    // The limit is per email.
    password_forgot(&app, "ada@oxleaf.test")
        .await
        .expect("a mail");
    assert_eq!(app.mailbox().len(), 5);
}

#[laravel::test]
async fn a_password_reset_replaces_the_hash_and_ends_every_session_of_the_user() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = user_id(&app, "eddie");
    let session = sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("eddie signs in");
    let other = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");
    sign_in(&app, "eddie@oxleaf.test", WRONG_PASSWORD)
        .await
        .expect_err("a wrong password");
    let token = forgot_for_eddie(&app).await;
    password_forgot(&app, "eddie@oxleaf.test")
        .await
        .expect("a second mail");
    let before = rows(
        &app,
        "SELECT version, updated_at, password_hash FROM oxleaf_users WHERE id = $1",
        &[json!(eddie.to_string())],
    )
    .await;
    app.clock().set(at("2026-12-01T12:30:00Z"));

    password_reset(&app, &token, NEW_PASSWORD)
        .await
        .expect("the reset succeeds");

    // No session started; every session of eddie and every reset token of eddie went; the
    // sign-in throttle went, the mail throttle stays.
    assert_eq!(
        rows(&app, "SELECT user_id FROM oxleaf_sessions", &[]).await,
        [json!({ "user_id": user_id(&app, "ada").to_string() })]
    );
    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
    assert_eq!(
        rows(&app, "SELECT \"key\" FROM oxleaf_throttles", &[]).await,
        [json!({ "key": "forgot:eddie@oxleaf.test" })]
    );
    let after = rows(
        &app,
        "SELECT version, updated_at, password_hash FROM oxleaf_users WHERE id = $1",
        &[json!(eddie.to_string())],
    )
    .await;
    // The version and the time of the last versioned change stay; the hash is new.
    assert_eq!(after[0]["version"], before[0]["version"]);
    assert_eq!(after[0]["updated_at"], before[0]["updated_at"]);
    assert_ne!(after[0]["password_hash"], before[0]["password_hash"]);
    assert!(
        after[0]["password_hash"]
            .as_str()
            .is_some_and(|hash| hash.starts_with("$argon2id$")),
        "{after:?}"
    );
    let gone = authenticate(&app, Some(cookie_pair(&session)))
        .await
        .expect_err("the session ended");
    assert_eq!(gone.kind, ErrorKind::Unauthenticated);
    assert_eq!(
        authenticate(&app, Some(cookie_pair(&other)))
            .await
            .map(|current| current.user),
        Ok(user_id(&app, "ada"))
    );
    let old = sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect_err("the old password");
    assert_eq!(old.kind, ErrorKind::Unauthenticated);
    let new = sign_in(&app, "eddie@oxleaf.test", NEW_PASSWORD)
        .await
        .expect("the new password");
    assert_eq!(new.user, eddie);
}

#[laravel::test]
async fn a_password_reset_refuses_unknown_tokens_and_users_who_are_not_active() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let unknown = "unknownResetTokenUnknownResetTokenUnknownRe";

    for token in ["not-a-reset-token", unknown, ""] {
        let error = password_reset(&app, token, NEW_PASSWORD)
            .await
            .expect_err("no such token");
        assert_eq!(conflict_reason(&error), "token_invalid", "{token:?}");
        assert_eq!(password_reset_check(&app, token).await, Ok(false));
    }
    // The password rules come first.
    let short = password_reset(&app, unknown, "short")
        .await
        .expect_err("too short");
    assert_eq!(short.kind, ErrorKind::ValidationFailed, "{short}");

    let token = forgot_for_eddie(&app).await;
    set_status(&app, "eddie@oxleaf.test", "deactivated").await;
    assert_eq!(password_reset_check(&app, &token).await, Ok(false));
    let error = password_reset(&app, &token, NEW_PASSWORD)
        .await
        .expect_err("eddie is deactivated");
    assert_eq!(conflict_reason(&error), "token_invalid");
    // Nothing of the failed attempts names the token.
    assert!(!format!("{error:?}").contains(&token));
}

#[laravel::test]
async fn invitation_accept_activates_the_user_and_signs_them_in() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ivy = user_id(&app, "ivy");
    app.clock().set(at("2026-12-02T10:15:00Z"));

    let started = invitation_accept(&app, FIXTURE_IVY_INVITATION_TOKEN, NEW_PASSWORD)
        .await
        .expect("ivy accepts");

    assert_eq!(started.user, ivy);
    assert_eq!(
        authenticate(&app, Some(cookie_pair(&started)))
            .await
            .map(|current| (current.user, current.session)),
        Ok((ivy, started.session))
    );
    assert_eq!(
        rows(
            &app,
            "SELECT status, version, updated_at, updated_by_kind, updated_by_user_id, \
             updated_by_token_id, updated_by_name, updated_by_token_name, last_sign_in_at \
             FROM oxleaf_users WHERE id = $1",
            &[json!(ivy.to_string())]
        )
        .await,
        [json!({
            "status": "active",
            "version": 2,
            "updated_at": "2026-12-02T10:15:00.000Z",
            "updated_by_kind": "user",
            "updated_by_user_id": ivy.to_string(),
            "updated_by_token_id": null,
            "updated_by_name": "Ivy Invited",
            "updated_by_token_name": null,
            "last_sign_in_at": "2026-12-02T10:15:00.000Z",
        })]
    );
    assert_eq!(app.database().count("oxleaf_invitations").await, 0);
    assert_eq!(
        rows(
            &app,
            "SELECT user_id, secret_hash FROM oxleaf_sessions",
            &[]
        )
        .await,
        [json!({
            "user_id": ivy.to_string(),
            "secret_hash": sha256_hex(session_secret(&started)),
        })]
    );
    let again = invitation_accept(&app, FIXTURE_IVY_INVITATION_TOKEN, NEW_PASSWORD)
        .await
        .expect_err("the invitation was accepted");
    assert_eq!(conflict_reason(&again), "token_invalid");
    assert_eq!(
        invitation_check(&app, FIXTURE_IVY_INVITATION_TOKEN).await,
        Ok(InvitationState::Invalid)
    );
    let signed_in = sign_in(&app, "ivy@oxleaf.test", NEW_PASSWORD)
        .await
        .expect("ivy signs in with her password");
    assert_eq!(signed_in.user, ivy);
}

#[laravel::test]
async fn invitation_accept_checks_the_password_first_and_refuses_what_is_not_pending() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ivy = user_id(&app, "ivy");

    let short = invitation_accept(&app, FIXTURE_IVY_INVITATION_TOKEN, "short")
        .await
        .expect_err("too short");
    assert_eq!(
        problems(&short),
        [(
            "password".to_owned(),
            "auth.passwordTooShort".to_owned(),
            json!({ "min": 12 })
        )]
    );
    assert!(matches!(
        invitation_check(&app, FIXTURE_IVY_INVITATION_TOKEN).await,
        Ok(InvitationState::Pending { .. })
    ));
    for token in [
        "not-an-invitation-token",
        "unknownInviteTokenUnknownInviteTokenUnknown",
    ] {
        let error = invitation_accept(&app, token, NEW_PASSWORD)
            .await
            .expect_err("no such invitation");
        assert_eq!(conflict_reason(&error), "token_invalid", "{token}");
    }

    // A replaced token stops working; the new one is pending.
    let mut tx = app.storage().begin().await.expect("a transaction");
    let replacement = provision::invitation(&mut tx, ivy, None, at("2026-12-08T12:00:00Z"))
        .await
        .expect("a new invitation");
    tx.commit().await.expect("the commit");
    assert_eq!(
        invitation_check(&app, FIXTURE_IVY_INVITATION_TOKEN).await,
        Ok(InvitationState::Invalid)
    );
    let replaced = invitation_accept(&app, FIXTURE_IVY_INVITATION_TOKEN, NEW_PASSWORD)
        .await
        .expect_err("the token was replaced");
    assert_eq!(conflict_reason(&replaced), "token_invalid");
    assert!(matches!(
        invitation_check(&app, &replacement).await,
        Ok(InvitationState::Pending { .. })
    ));

    // A user who is no longer invited.
    set_status(&app, "ivy@oxleaf.test", "deactivated").await;
    assert_eq!(
        invitation_check(&app, &replacement).await,
        Ok(InvitationState::Invalid)
    );
    let deactivated = invitation_accept(&app, &replacement, NEW_PASSWORD)
        .await
        .expect_err("ivy is deactivated");
    assert_eq!(conflict_reason(&deactivated), "token_invalid");
    assert_eq!(
        rows(
            &app,
            "SELECT status, version FROM oxleaf_users WHERE id = $1",
            &[json!(ivy.to_string())]
        )
        .await,
        [json!({ "status": "deactivated", "version": 1 })]
    );
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
}

#[laravel::test]
async fn two_apps_capture_their_mail_separately() {
    let first = TestApp::fixture(Fixture::Ux).await;
    let second = TestApp::fixture(Fixture::Ux).await;

    password_forgot(&first, "eddie@oxleaf.test")
        .await
        .expect("a mail");
    second.fail_next_mail();

    assert_eq!(first.mailbox().len(), 1);
    assert!(second.mailbox().is_empty());
    // The failure asked of the second app does not reach the first.
    password_forgot(&first, "ada@oxleaf.test")
        .await
        .expect("a mail");
    assert_eq!(first.mailbox().len(), 2);
}

/// The lowercase hex SHA-256 of a text: how a secret is stored (editorial-access.md 11.1).
fn sha256_hex(text: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// --- The UI state (11.10) ----------------------------------------------------------------------

/// `oxleaf::auth::ui_state_set` for a signed-in user, inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on ui_state_set's result, whose error is oxleaf::Error"
)]
async fn ui_state_set(
    app: &TestApp,
    user: CurrentUser,
    input: UiStateSet,
) -> Result<(), oxleaf::Error> {
    app.scope(async move || oxleaf::auth::ui_state_set(&user, input).await)
        .await
}

/// The signed-in user of a fresh session of a fixture user.
async fn signed_in(app: &TestApp, name: &str) -> CurrentUser {
    let started = sign_in(app, &format!("{name}@oxleaf.test"), FIXTURE_PASSWORD)
        .await
        .unwrap_or_else(|error| panic!("{name} signs in: {error}"));
    CurrentUser {
        user: started.user,
        session: started.session,
    }
}

/// The stored UI state of a user: `[last_site, sidebar_collapsed (0 or 1), recent_leaves]`, or
/// `None` without a row.
async fn ui_state_of(app: &TestApp, name: &str) -> Option<Value> {
    let rows = app
        .database()
        .query(
            "SELECT last_site, CASE WHEN sidebar_collapsed THEN 1 ELSE 0 END AS collapsed, \
             CAST(recent_leaves AS TEXT) AS recent FROM oxleaf_ui_state WHERE user_id = $1",
            &[json!(fixture_id(&format!("user.{name}")).to_string())],
        )
        .await;
    assert!(rows.len() <= 1, "{rows:?}");
    rows.into_iter().next().map(|row| {
        let recent: Value = serde_json::from_str(row["recent"].as_str().expect("JSON text"))
            .expect("recent_leaves is JSON");
        json!([row["last_site"], row["collapsed"], recent])
    })
}

fn recent(app: &TestApp, leaf: &str, site: &str) -> RecentLeaf {
    RecentLeaf {
        leaf: LeafId::from_uuid(app.id(leaf)).expect("never nil"),
        site: site.to_owned(),
    }
}

#[laravel::test]
async fn ac_ident_41_a_last_site_the_user_may_not_access_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let tess = signed_in(&app, "tess").await;

    let error = ui_state_set(
        &app,
        tess,
        UiStateSet {
            last_site: Some("brand-b-en".to_owned()),
            ..UiStateSet::default()
        },
    )
    .await
    .expect_err("Tess holds nothing on Brand B");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert!(
        matches!(
            &error.data,
            ErrorData::PermissionDenied { site: Some(site), .. } if site == "brand-b-en"
        ),
        "{error:?}"
    );
    assert_eq!(
        ui_state_of(&app, "tess").await,
        Some(json!(["demo-nl", 0, []]))
    );
}

#[laravel::test]
async fn ui_state_set_stores_the_last_site_the_sidebar_and_the_recent_leaves() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = signed_in(&app, "ada").await;

    // The When of AC-IDENT-40, read back from the table (its `session_get` is S-08's).
    ui_state_set(
        &app,
        ada,
        UiStateSet {
            last_site: Some("demo-nl".to_owned()),
            sidebar_collapsed: Some(true),
            recent_leaf: None,
        },
    )
    .await
    .expect("ada may access demo-nl");
    for name in [
        "leaf.home",
        "leaf.about",
        "leaf.services",
        "leaf.contact",
        "leaf.news",
        "leaf.about",
    ] {
        ui_state_set(
            &app,
            ada,
            UiStateSet {
                recent_leaf: Some(recent(&app, name, "demo-en")),
                ..UiStateSet::default()
            },
        )
        .await
        .expect("a recent leaf is stored");
    }
    let entry = |name: &str| json!({ "leaf": app.id(name).to_string(), "site": "demo-en" });
    assert_eq!(
        ui_state_of(&app, "ada").await,
        Some(json!([
            "demo-nl",
            1,
            [
                entry("leaf.about"),
                entry("leaf.news"),
                entry("leaf.contact"),
                entry("leaf.services"),
                entry("leaf.home"),
            ]
        ]))
    );

    // A site covered by a site assignment counts: Tess is Viewer on demo-en.
    let tess = signed_in(&app, "tess").await;
    ui_state_set(
        &app,
        tess,
        UiStateSet {
            last_site: Some("demo-en".to_owned()),
            ..UiStateSet::default()
        },
    )
    .await
    .expect("Tess may access demo-en");
    assert_eq!(
        ui_state_of(&app, "tess").await,
        Some(json!(["demo-en", 0, []]))
    );
}

#[laravel::test]
async fn ui_state_set_creates_the_defaults_and_refuses_a_user_who_may_access_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = signed_in(&app, "eddie").await;

    // Eddie has no stored UI state; nothing to change stores nothing.
    assert_eq!(ui_state_of(&app, "eddie").await, None);
    ui_state_set(&app, eddie, UiStateSet::default())
        .await
        .expect("nothing to change");
    assert_eq!(ui_state_of(&app, "eddie").await, None);
    ui_state_set(
        &app,
        eddie,
        UiStateSet {
            recent_leaf: Some(recent(&app, "leaf.services", "demo-nl")),
            ..UiStateSet::default()
        },
    )
    .await
    .expect("a recent leaf is stored");
    assert_eq!(
        ui_state_of(&app, "eddie").await,
        Some(json!([
            null,
            0,
            [{ "leaf": app.id("leaf.services").to_string(), "site": "demo-nl" }]
        ]))
    );

    // A deactivated user may access no site.
    let dirk = CurrentUser {
        user: user_id(&app, "dirk"),
        session: SessionId::new(),
    };
    let error = ui_state_set(
        &app,
        dirk,
        UiStateSet {
            last_site: Some("demo-en".to_owned()),
            ..UiStateSet::default()
        },
    )
    .await
    .expect_err("Dirk is deactivated");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(ui_state_of(&app, "dirk").await, None);
}
