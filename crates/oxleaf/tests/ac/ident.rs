//! IDENT: Oxleaf's admin users, the guard and sessions.
//!
//! The tests whose names start with `ac_` are the checks of their ACs.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use laravel::auth::{Authenticate, Authenticated};
use laravel::http::{Method, Request, Response};
use laravel::time::Timestamp;
use oxleaf::ErrorKind;
use oxleaf::action::{ContentEvent, ErrorData, Principal, Source};
use oxleaf::audit::{ActorKind, AuditCode, AuditEntry, AuditList, AuditLog, TargetKind};
use oxleaf::auth::provision::{self, ProvisionUser};
use oxleaf::auth::{
    AdminLanguage, AdminSessions, AssignmentInput, ChangePassword, CurrentUser, DeactivateUser,
    InvitationState, InviteUser, PanelLimit, ReactivateUser, RecentLeaf, ResendInvitation, Scope,
    SessionId, SessionStarted, SignIn, Theme, TokenIdentity, UiStateSet, UpdateAccount, UpdateUser,
    UserStatus,
};
use oxleaf::editorial::Status;
use oxleaf::id::{LeafId, TokenId, UserId};
use oxleaf::storage::Version;
use oxleaf::testing::ux::{FIXTURE_AGENT_TOKEN, FIXTURE_IVY_INVITATION_TOKEN};
use oxleaf::testing::{
    CapturedMail, Db, FIXTURE_PASSWORD, Fixture, TestApp, fixture_id, framework_execute,
};
use serde_json::{Value, json};

use crate::schemas::mini_note;

fn at(text: &str) -> Timestamp {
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
        password: password.into(),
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
        password: password.into(),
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

/// Runs `count` operations at once, each on a task of its own that starts once all are ready, and
/// returns their results in task order.
async fn at_once<T, F, Fut>(app: &TestApp, count: usize, operation: F) -> Vec<T>
where
    F: Fn(TestApp) -> Fut,
    Fut: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    // The framework's default pool holds 10 connections; warming more would wait for itself.
    crate::store::warm_pool(app, count.min(10)).await;
    let start = Arc::new(tokio::sync::Barrier::new(count));
    let tasks: Vec<_> = (0..count)
        .map(|_| {
            let (start, operation) = (Arc::clone(&start), operation(app.clone()));
            tokio::spawn(async move {
                start.wait().await;
                operation.await
            })
        })
        .collect();
    let mut results = Vec::with_capacity(count);
    for task in tasks {
        results.push(task.await.expect("the task ran"));
    }
    results
}

/// How many results failed with each of `kinds`; every result must be one of them.
fn tally<T: std::fmt::Debug>(
    results: &[Result<T, oxleaf::Error>],
    kinds: &[ErrorKind],
) -> Vec<usize> {
    let found: Vec<Option<ErrorKind>> = results
        .iter()
        .map(|result| result.as_ref().err().map(|error| error.kind))
        .collect();
    let counts: Vec<usize> = kinds
        .iter()
        .map(|kind| found.iter().filter(|found| **found == Some(*kind)).count())
        .collect();
    assert_eq!(counts.iter().sum::<usize>(), results.len(), "{results:?}");
    counts
}

#[laravel::test]
async fn ac_ident_55_twenty_concurrent_wrong_sign_ins_let_exactly_five_through() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let results = at_once(&app, 20, |app| async move {
        sign_in(&app, "eddie@oxleaf.test", WRONG_PASSWORD).await
    })
    .await;

    assert_eq!(
        tally(
            &results,
            &[ErrorKind::Unauthenticated, ErrorKind::RateLimited]
        ),
        [5, 15]
    );
}

#[laravel::test]
async fn ac_ident_56_twenty_concurrent_wrong_current_passwords_let_exactly_five_through() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let s = session_of(&app, "eddie").await;

    let results = at_once(&app, 20, |app| {
        let s = s.clone();
        async move {
            app.with_session(&s)
                .dispatch(ChangePassword {
                    current_password: WRONG_PASSWORD.into(),
                    new_password: NEW_PASSWORD.into(),
                })
                .await
        }
    })
    .await;

    assert_eq!(
        tally(
            &results,
            &[ErrorKind::ValidationFailed, ErrorKind::RateLimited]
        ),
        [5, 15]
    );
}

#[laravel::test]
async fn ac_ident_57_ten_concurrent_reset_requests_send_exactly_three_mails() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let results = at_once(&app, 10, |app| async move {
        password_forgot(&app, "eddie@oxleaf.test").await
    })
    .await;

    assert!(results.iter().all(Result::is_ok), "{results:?}");
    let mails = app.mailbox();
    assert_eq!(mails.len(), 3, "{mails:?}");
}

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

/// The admin origin of every app the kit builds.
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
    app.scope(async move || oxleaf::auth::password_reset(&token, password.into()).await)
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
    app.scope(async move || oxleaf::auth::invitation_accept(&token, password.into()).await)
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

/// The token of a link whose path ends at `{ADMIN_ORIGIN}{path}`: its fragment, 43 characters of
/// unpadded base64url.
fn fragment_token(mail: &CapturedMail, path: &str) -> String {
    assert_eq!(mail.links.len(), 1, "{mail:?}");
    let token = mail.links[0]
        .strip_prefix(&format!("{ADMIN_ORIGIN}{path}#"))
        .unwrap_or_else(|| panic!("not a link to {path} with a fragment: {mail:?}"));
    assert_eq!(token.len(), 43, "{mail:?}");
    assert!(
        token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "{mail:?}"
    );
    token.to_owned()
}

/// The token of a reset mail: the fragment of its one link.
fn reset_token(mail: &CapturedMail) -> String {
    fragment_token(mail, "/admin/reset-password/")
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
    // The link's path ends at the screen and the token is its fragment.
    reset_token(&mails[0]);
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
                 {ADMIN_ORIGIN}/admin/reset-password/#{token}. If you didn't ask for this, you \
                 can ignore this mail."
            ),
            links: vec![format!("{ADMIN_ORIGIN}/admin/reset-password/#{token}")],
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
             kiezen: {ADMIN_ORIGIN}/admin/reset-password/#{token}. Heb je hier niet om gevraagd, \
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
    // The request was counted before the mail, and stays counted.
    assert_eq!(
        rows(&app, "SELECT \"key\", \"count\" FROM oxleaf_throttles", &[]).await,
        [json!({ "key": "forgot:eddie@oxleaf.test", "count": 1 })]
    );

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

/// The lowercase hex SHA-256 of a text: how a secret is stored.
fn sha256_hex(text: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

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

    // The When of AC-IDENT-40, read back from the table.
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

/// `session_get` through the admin in a session: the kit authenticates the session's cookie
/// first, as the admin's transport does.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn session_get(app: &TestApp, session: &SessionStarted) -> Result<Value, oxleaf::Error> {
    app.with_session(session)
        .read_json("session_get", json!({}))
        .await
}

/// A fresh session of a fixture user, by `sign_in` with `FIXTURE_PASSWORD`.
async fn session_of(app: &TestApp, name: &str) -> SessionStarted {
    sign_in(app, &format!("{name}@oxleaf.test"), FIXTURE_PASSWORD)
        .await
        .unwrap_or_else(|error| panic!("{name} signs in: {error}"))
}

/// Asserts the `Unauthenticated` error.
#[track_caller]
#[allow(
    clippy::result_large_err,
    clippy::needless_pass_by_value,
    reason = "it takes a read's result as it comes"
)]
fn assert_unauthenticated(result: Result<Value, oxleaf::Error>) {
    let error = result.expect_err("no valid session");
    assert_eq!(error.kind, ErrorKind::Unauthenticated, "{error}");
    assert_eq!(error.data, ErrorData::None, "{error:?}");
}

/// The number of audit entries, through the audit log itself.
async fn audit_count(app: &TestApp) -> u64 {
    app.resolve::<oxleaf::audit::AuditLog>()
        .list(oxleaf::audit::AuditList::default())
        .await
        .expect("a page")
        .total
}

#[laravel::test]
async fn ac_ident_01_a_sign_in_gives_a_session_that_session_get_and_user_get_reflect() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let started = sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("ada signs in");

    assert_eq!(started.user, user_id(&app, "ada"));
    let view = session_get(&app, &started).await.expect("a valid session");
    assert_eq!(view["user"]["name"], "Ada Admin");
    assert_eq!(view["user"]["id"], json!(user_id(&app, "ada").to_string()));
    let ada = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": user_id(&app, "ada") }))
        .await
        .expect("ada holds users.manage");
    assert_eq!(ada["last_sign_in_at"], "2026-12-01T12:00:00Z");
}

#[laravel::test]
async fn ac_ident_09_a_session_ends_8_hours_after_its_last_request() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let started = session_of(&app, "ada").await;

    app.clock().set(at("2026-12-01T19:59:59Z"));
    let first = session_get(&app, &started).await;
    app.clock().set(at("2026-12-02T03:59:59Z"));
    let second = session_get(&app, &started).await;

    assert_eq!(
        first.expect("7:59:59 after sign-in")["user"]["name"],
        "Ada Admin"
    );
    assert_unauthenticated(second);
}

#[laravel::test]
async fn ac_ident_10_a_session_ends_7_days_after_sign_in() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let started = session_of(&app, "ada").await;

    // Every 7 hours from FIXTURE_NOW up to 2026-12-08T05:00:00Z: 23 reads.
    let mut now = at("2026-12-01T12:00:00Z");
    let last = at("2026-12-08T05:00:00Z");
    let mut reads = 0;
    while now < last {
        now += laravel::time::SignedDuration::from_hours(7);
        app.clock().set(now);
        session_get(&app, &started)
            .await
            .unwrap_or_else(|error| panic!("the read at {now}: {error}"));
        reads += 1;
    }
    assert_eq!((now, reads), (last, 23));
    app.clock().set(at("2026-12-08T12:00:00Z"));
    assert_unauthenticated(session_get(&app, &started).await);
}

#[laravel::test]
async fn ac_ident_11_signing_out_ends_only_that_session() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let a = session_of(&app, "ada").await;
    let b = session_of(&app, "ada").await;

    let session = a.session;
    app.scope(async move || oxleaf::auth::sign_out(session).await)
        .await
        .expect("signed out");

    assert_unauthenticated(session_get(&app, &a).await);
    let view = session_get(&app, &b).await.expect("B stays signed in");
    assert_eq!(view["user"]["name"], "Ada Admin");
}

#[laravel::test]
async fn ac_ident_36_session_get_needs_a_valid_session_cookie() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // A session exists, so the refusals below are not for want of any session.
    let started = session_of(&app, "ada").await;
    assert!(session_get(&app, &started).await.is_ok());

    let without = app
        .with_session_cookie(None)
        .read_json("session_get", json!({}))
        .await;
    let random = app
        // 43 characters of base64url: the form of a secret, but no session's.
        .with_session_cookie(Some(
            "oxleaf_session=randomSecretRandomSecretRandomSecretRandomS",
        ))
        .read_json("session_get", json!({}))
        .await;

    assert_unauthenticated(without);
    assert_unauthenticated(random);
}

#[laravel::test]
async fn ac_ident_40_session_get_returns_the_ui_state_that_ui_state_set_stored() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let started = session_of(&app, "ada").await;
    let ada = CurrentUser {
        user: started.user,
        session: started.session,
    };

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

    let view = session_get(&app, &started).await.expect("a valid session");
    let entry = |name: &str| json!({ "leaf": app.id(name).to_string(), "site": "demo-en" });
    assert_eq!(
        view["ui_state"],
        json!({
            "last_site": "demo-nl",
            "sidebar_collapsed": true,
            "recent_leaves": [
                entry("leaf.about"),
                entry("leaf.news"),
                entry("leaf.contact"),
                entry("leaf.services"),
                entry("leaf.home"),
            ]
        })
    );
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn ac_ident_44_session_reauth_gives_a_new_session_after_the_old_one_ended() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let old = session_of(&app, "ada").await;

    app.clock().set(at("2026-12-01T20:00:00Z"));
    let read = session_get(&app, &old).await;
    let renewed = session_reauth(&app, "ada@oxleaf.test", FIXTURE_PASSWORD).await;

    assert_unauthenticated(read);
    let renewed = renewed.expect("the re-authentication succeeds");
    assert_ne!(renewed.session, old.session);
    assert_eq!(renewed.user, user_id(&app, "ada"));
    let view = session_get(&app, &renewed)
        .await
        .expect("the new session is valid");
    assert_eq!(view["user"]["name"], "Ada Admin");
}

#[laravel::test]
async fn ac_ident_45_user_list_orders_by_name_and_user_get_lists_the_assignments() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let list = app
        .as_user("ada")
        .read_json("user_list", json!({}))
        .await
        .expect("ada holds users.manage");
    let tess = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": user_id(&app, "tess") }))
        .await
        .expect("tess exists");

    assert_eq!(list["total"], 8);
    let items = list["items"].as_array().expect("items");
    let names: Vec<&str> = items
        .iter()
        .map(|item| item["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(
        names,
        [
            "Ada Admin",
            "Bob Brand",
            "Dirk Deactivated",
            "Eddie Editor",
            "Ivy Invited",
            "Nora News",
            "Paula Publisher",
            "Tess Translator",
        ]
    );
    let status_of = |name: &str| {
        items
            .iter()
            .find(|item| item["name"] == name)
            .map(|item| item["status"].clone())
    };
    assert_eq!(status_of("Ivy Invited"), Some(json!("invited")));
    assert_eq!(status_of("Dirk Deactivated"), Some(json!("deactivated")));
    assert_eq!(status_of("Ada Admin"), Some(json!("active")));
    let assignments: Vec<Value> = tess["assignments"]
        .as_array()
        .expect("assignments")
        .iter()
        .map(|assignment| {
            assert!(assignment["id"].is_string(), "{assignment}");
            json!({
                "role": assignment["role"],
                "scope": assignment["scope"],
                "panels": assignment["panels"]
            })
        })
        .collect();
    assert_eq!(
        assignments,
        [
            json!({ "role": "translator", "scope": { "site": "demo-nl" }, "panels": "all" }),
            json!({ "role": "viewer", "scope": { "site": "demo-en" }, "panels": "all" }),
        ]
    );
}

#[laravel::test]
async fn ac_ident_52_provisioning_writes_no_audit_entry_and_sends_no_mail() {
    let app = mini_note::build().await;
    let audit_before = app
        .as_user("mia")
        .read_json("audit_list", json!({}))
        .await
        .expect("mia holds audit.view")["total"]
        .clone();

    let mut tx = app.storage().begin().await.expect("a transaction");
    let zoe_id = provision::user(&mut tx, zoe()).await.expect("provisioned");
    tx.commit().await.expect("the commit");
    let session = sign_in(&app, "zoe@oxleaf.test", FIXTURE_PASSWORD).await;

    assert_eq!(session.expect("zoe signs in").user, zoe_id);
    let users = app
        .as_user("mia")
        .read_json("user_list", json!({}))
        .await
        .expect("mia holds users.manage");
    assert_eq!(users["total"], 4);
    assert_eq!(users["items"].as_array().map(Vec::len), Some(4));
    let audit_after = app
        .as_user("mia")
        .read_json("audit_list", json!({}))
        .await
        .expect("mia holds audit.view")["total"]
        .clone();
    assert!(audit_before.is_u64(), "{audit_before}");
    assert_eq!(audit_after, audit_before);
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
}

#[laravel::test]
async fn ac_ident_53_the_admin_guard_works_without_auth_wiring_in_the_app() {
    // The kit makes no `with_auth` call: the provider registers the guard.
    let app = mini_note::builder()
        .routing(|routing| {
            // The admin's host serves `/admin/...`, so the route sits in its route domain, beside
            // the admin's own routes, where the more specific path wins.
            routing.routes(|router| {
                router.domain("localhost").group(|router| {
                    router
                        .get("/admin/whoami", whoami)
                        .middleware(Authenticate::via::<AdminSessions>());
                });
            });
        })
        .build()
        .await;
    mini_note::content(&app).await;
    let started = sign_in(&app, "mia@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("mia signs in");

    let signed_in = app
        .request("GET", "/admin/whoami")
        .header("cookie", cookie_pair(&started))
        .send()
        .await;
    let guest = app.request("GET", "/admin/whoami").send().await;

    assert_eq!(signed_in.status, 200, "{}", signed_in.text());
    assert_eq!(signed_in.text(), user_id(&app, "mia").to_string());
    assert_ne!(guest.status, 200, "{}", guest.text());
}

/// The route of AC-IDENT-53: the user the guard found.
async fn whoami(Authenticated(current): Authenticated<CurrentUser>) -> String {
    current.user.to_string()
}

#[laravel::test]
async fn ac_ident_54_the_session_cookie_is_encrypted_on_the_wire_and_reads_back_unchanged() {
    // The `Set-Cookie` value that `sign_in` hands out, which the route sends once the test knows
    // it.
    let handed_out = Arc::new(OnceLock::<String>::new());
    let set = Arc::clone(&handed_out);
    let app = mini_note::builder()
        .routing(move |routing| {
            let set = Arc::clone(&set);
            // The admin's host serves `/admin/...`, so the routes sit in its route domain, beside
            // the admin's own routes, where the more specific path wins.
            routing.web(move |router| {
                let set = Arc::clone(&set);
                router.domain("localhost").group(move |router| {
                    router.get("/admin/cookie/set", move || {
                        let cookie = set.get().cloned().expect("the test signed in first");
                        async move { Response::new("set").with_header("set-cookie", cookie) }
                    });
                    router.get("/admin/cookie/read", |request: Request| async move {
                        request.cookie("oxleaf_session").unwrap_or_default()
                    });
                });
            });
        })
        .build()
        .await;
    mini_note::content(&app).await;
    let started = sign_in(&app, "mia@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("mia signs in");
    let secret = session_secret(&started).to_owned();
    handed_out.set(started.cookie.clone()).expect("set once");

    let set = app.request("GET", "/admin/cookie/set").send().await;
    let on_the_wire: Vec<&str> = set
        .headers
        .iter()
        .filter(|(name, value)| name == "set-cookie" && value.starts_with("oxleaf_session="))
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(on_the_wire.len(), 1, "{:?}", set.headers);
    let pair = on_the_wire[0]
        .split(';')
        .next()
        .expect("a name and a value");
    let read = app
        .request("GET", "/admin/cookie/read")
        .header("cookie", pair)
        .send()
        .await;

    assert_ne!(pair, format!("oxleaf_session={secret}"));
    assert_eq!(read.text(), secret);
    // The encryption keeps the cookie's attributes: still host-only, still `HttpOnly`.
    assert!(!on_the_wire[0].contains("Domain"), "{}", on_the_wire[0]);
    assert!(on_the_wire[0].contains("HttpOnly"), "{}", on_the_wire[0]);
    assert!(on_the_wire[0].contains("Path=/admin"), "{}", on_the_wire[0]);
}

// What the ACs above stand on (no AC ID).

#[laravel::test]
async fn session_get_needs_the_principals_own_session() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let _started = session_of(&app, "ada").await;

    // A principal without the session context of a request: no session.
    assert_unauthenticated(app.as_user("ada").read_json("session_get", json!({})).await);
    // The system actor has no session either.
    assert_unauthenticated(app.as_system().read_json("session_get", json!({})).await);
}

#[laravel::test]
async fn session_get_returns_the_user_the_defaults_and_refreshes_the_session() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = session_of(&app, "eddie").await;

    app.clock().set(at("2026-12-01T12:05:00Z"));
    let view = session_get(&app, &eddie).await.expect("a valid session");

    assert_eq!(
        view["user"],
        json!({
            "id": user_id(&app, "eddie").to_string(),
            "name": "Eddie Editor",
            "email": "eddie@oxleaf.test",
            "admin_language": "en",
            "theme": "system",
            "roles": ["editor"]
        })
    );
    // Eddie has no stored UI state.
    assert_eq!(
        view["ui_state"],
        json!({ "last_site": null, "sidebar_collapsed": false, "recent_leaves": [] })
    );
    assert_eq!(
        view["access"]["capabilities"],
        json!(["assets.view", "assets.upload", "assets.edit"])
    );
    // Authenticating the request stored its time (more than 60 seconds after the last one).
    let rows = app
        .database()
        .query(
            "SELECT last_active_at FROM oxleaf_sessions WHERE id = $1",
            &[json!(eddie.session.to_string())],
        )
        .await;
    assert_eq!(rows[0]["last_active_at"], "2026-12-01T12:05:00.000Z");
    // Tess has her stored last used site.
    let tess = session_of(&app, "tess").await;
    let view = session_get(&app, &tess).await.expect("a valid session");
    assert_eq!(view["ui_state"]["last_site"], "demo-nl");
    assert_eq!(view["user"]["admin_language"], "nl");
}

#[laravel::test]
async fn session_get_leaves_out_recent_leaves_in_the_trash_or_not_viewable() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let started = session_of(&app, "nora").await;
    let nora = CurrentUser {
        user: started.user,
        session: started.session,
    };
    // Nora holds the News panel only: `leaf.about` is not viewable for her; `leaf.oldPromo` is
    // in the trash; `leaf.helloOxleaf` is a News article.
    for (name, site) in [
        ("leaf.helloOxleaf", "demo-en"),
        ("leaf.about", "demo-en"),
        ("leaf.oldPromo", "demo-en"),
        ("leaf.helloOxleaf", "demo-nl"),
    ] {
        ui_state_set(
            &app,
            nora,
            UiStateSet {
                recent_leaf: Some(recent(&app, name, site)),
                ..UiStateSet::default()
            },
        )
        .await
        .expect("a recent leaf is stored");
    }

    let view = session_get(&app, &started).await.expect("a valid session");

    let hello = app.id("leaf.helloOxleaf").to_string();
    assert_eq!(
        view["ui_state"]["recent_leaves"],
        json!([
            { "leaf": hello, "site": "demo-nl" },
            { "leaf": hello, "site": "demo-en" },
        ])
    );
    // The stored list keeps all four.
    assert_eq!(
        ui_state_of(&app, "nora")
            .await
            .map(|state| state[2].as_array().map(Vec::len)),
        Some(Some(4))
    );
}

#[laravel::test]
async fn user_list_filters_pages_and_checks_its_bounds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");
    let names = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["name"].as_str().expect("a name").to_owned())
            .collect()
    };

    // `q`: a case-insensitive part of the name or the email.
    let found = ada
        .read_json("user_list", json!({ "q": " ED" }))
        .await
        .expect("a page");
    assert_eq!(
        names(&found),
        ["Dirk Deactivated", "Eddie Editor", "Ivy Invited"]
    );
    assert_eq!(
        (
            found["total"].clone(),
            found["page"].clone(),
            found["per_page"].clone()
        ),
        (json!(3), json!(1), json!(50))
    );
    let by_email = ada
        .read_json("user_list", json!({ "q": "NORA@" }))
        .await
        .expect("a page");
    assert_eq!(names(&by_email), ["Nora News"]);

    // Pages of 3; a page past the end is empty.
    let second = ada
        .read_json("user_list", json!({ "page": 2, "per_page": 3 }))
        .await
        .expect("a page");
    assert_eq!(names(&second), ["Eddie Editor", "Ivy Invited", "Nora News"]);
    assert_eq!(second["total"], 8);
    let past = ada
        .read_json("user_list", json!({ "page": 4, "per_page": 3 }))
        .await
        .expect("a page");
    assert_eq!(
        (past["items"].clone(), past["total"].clone()),
        (json!([]), json!(8))
    );
    let all = ada
        .read_json("user_list", json!({ "per_page": 100 }))
        .await
        .expect("the largest page");
    assert_eq!(all["items"].as_array().map(Vec::len), Some(8));

    // Out of range: InvalidInput, before the permission check.
    for (input, at) in [
        (json!({ "per_page": 101 }), "/per_page"),
        (json!({ "per_page": 0 }), "/per_page"),
        (json!({ "page": 0 }), "/page"),
    ] {
        for who in ["ada", "eddie"] {
            let error = app
                .as_user(who)
                .read_json("user_list", input.clone())
                .await
                .expect_err("out of range");
            assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
            let ErrorData::InvalidInput { issues } = &error.data else {
                panic!("no issues: {error:?}");
            };
            assert_eq!(
                (issues[0].pointer.as_str(), issues[0].code.as_str()),
                (at, "range")
            );
        }
    }
    let error = ada
        .read_json("user_list", json!({ "q": null }))
        .await
        .expect_err("q is never null");
    assert_eq!(pointer(&error), "/q");
}

#[laravel::test]
async fn user_get_adds_the_last_change_and_the_pending_invitation() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");

    let ivy = ada
        .read_json("user_get", json!({ "user": user_id(&app, "ivy") }))
        .await
        .expect("ivy exists");
    assert_eq!(
        ivy,
        json!({
            "id": user_id(&app, "ivy").to_string(),
            "name": "Ivy Invited",
            "email": "ivy@oxleaf.test",
            "status": "invited",
            "admin_language": "en",
            "last_sign_in_at": null,
            "version": 1,
            "assignments": [{
                "id": ivy["assignments"][0]["id"],
                "role": "editor",
                "scope": { "site_group": "demo" },
                "panels": "all"
            }],
            "updated_at": "2026-11-30T16:00:00Z",
            "updated_by": { "kind": "system" },
            "invitation": {
                "sent_at": "2026-11-30T16:00:00Z",
                "expires_at": "2026-12-07T16:00:00Z",
                "expired": false
            }
        })
    );
    app.clock().set(at("2026-12-07T16:00:00Z"));
    let expired = ada
        .read_json("user_get", json!({ "user": user_id(&app, "ivy") }))
        .await
        .expect("ivy exists");
    assert_eq!(expired["invitation"]["expired"], true);

    // Only an invited user has an invitation.
    let dirk = ada
        .read_json("user_get", json!({ "user": user_id(&app, "dirk") }))
        .await
        .expect("dirk exists");
    assert_eq!(dirk["invitation"], Value::Null);
    assert_eq!(dirk["status"], "deactivated");

    // An unknown user is NotFound; a principal without users.manage is refused first.
    let unknown = UserId::new();
    let error = ada
        .read_json("user_get", json!({ "user": unknown }))
        .await
        .expect_err("no such user");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
    assert_eq!(
        error.data,
        ErrorData::NotFound {
            resource: "user".to_owned(),
            id: Some(unknown.to_string())
        }
    );
    let error = app
        .as_user("eddie")
        .read_json("user_get", json!({ "user": unknown }))
        .await
        .expect_err("eddie lacks users.manage");
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
}

#[laravel::test]
async fn the_user_reads_are_for_users_only() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let token = Principal::mcp(
        oxleaf::id::TokenId::from_uuid(app.id("token.contentAgent")).expect("never nil"),
        user_id(&app, "paula"),
    );

    for (read, input) in [
        ("user_list", json!({})),
        ("user_get", json!({ "user": user_id(&app, "ada") })),
        ("role_list", json!({})),
        ("role_get", json!({ "role": "editor" })),
        ("session_get", json!({})),
    ] {
        let error = app
            .as_principal(token.clone())
            .read_json(read, input)
            .await
            .expect_err("an agent token may not run it");
        assert_eq!(
            error.data,
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: Some("user_only".to_owned())
            },
            "{read}"
        );
    }
}

/// One assignment of a role on the site group `demo`, without a panel limit.
fn on_demo(role: &str) -> AssignmentInput {
    assignment(role, group("demo"), PanelLimit::All)
}

/// `InviteUser` with `admin_language` `en`.
fn invite(name: &str, email: &str, assignments: Vec<AssignmentInput>) -> InviteUser {
    InviteUser {
        name: name.to_owned(),
        email: email.to_owned(),
        admin_language: AdminLanguage::En,
        assignments,
    }
}

/// `UpdateUser` with only the assignments.
fn reassign(user: UserId, base_version: Version, assignments: Vec<AssignmentInput>) -> UpdateUser {
    UpdateUser {
        user,
        base_version,
        name: None,
        admin_language: None,
        assignments: Some(assignments),
    }
}

/// `user_get` as `ada`.
async fn user_detail(app: &TestApp, user: UserId) -> Value {
    app.as_user("ada")
        .read_json("user_get", json!({ "user": user }))
        .await
        .unwrap_or_else(|error| panic!("user_get for {user}: {error}"))
}

/// The version of a user, through `user_get` as `ada`.
async fn version_of(app: &TestApp, user: UserId) -> Version {
    let version = user_detail(app, user).await["version"]
        .as_u64()
        .expect("a version");
    Version::new(version).expect("a version from 1")
}

/// The number of users `ada` lists.
async fn user_count(app: &TestApp) -> u64 {
    app.as_user("ada")
        .read_json("user_list", json!({}))
        .await
        .expect("ada lists the users")["total"]
        .as_u64()
        .expect("a total")
}

/// The newest audit entry, through the audit log itself.
async fn newest_audit(app: &TestApp) -> AuditEntry {
    app.resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page")
        .items
        .into_iter()
        .next()
        .expect("an entry")
}

/// The (role, scope, panels) of each assignment of a user as `user_get` returns them.
fn assignments_of(user: &Value) -> Vec<Value> {
    user["assignments"]
        .as_array()
        .expect("assignments")
        .iter()
        .map(|a| json!([a["role"], a["scope"], a["panels"]]))
        .collect()
}

/// The token of an invitation mail: the fragment of its one link.
fn invitation_token(mail: &CapturedMail) -> String {
    fragment_token(mail, "/admin/invitation/")
}

/// The names of the events the app emitted, oldest first.
fn event_names(app: &TestApp) -> Vec<&'static str> {
    app.events().iter().map(ContentEvent::name).collect()
}

/// Asserts the `PermissionDenied` error and returns its reason.
#[track_caller]
fn denied_reason(error: &oxleaf::Error) -> Option<String> {
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    match &error.data {
        ErrorData::PermissionDenied { reason, .. } => reason.clone(),
        other => panic!("not a permission_denied payload: {other:?}"),
    }
}

#[laravel::test]
async fn ac_ident_14_a_password_reset_ends_the_sessions_and_writes_its_audit_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let token = forgot_for_eddie(&app).await;
    let s = session_of(&app, "eddie").await;
    let before = audit_count(&app).await;

    password_reset(&app, &token, NEW_PASSWORD)
        .await
        .expect("the reset succeeds");

    let started = sign_in(&app, "eddie@oxleaf.test", NEW_PASSWORD)
        .await
        .expect("the new password signs eddie in");
    assert_eq!(started.user, user_id(&app, "eddie"));
    let old = sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect_err("the old password no longer works");
    assert_eq!(old.kind, ErrorKind::Unauthenticated, "{old}");
    assert_unauthenticated(session_get(&app, &s).await);
    assert_eq!(audit_count(&app).await, before + 1);
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::UserUpdated);
    assert_eq!(entry.action, "password_reset");
    assert_eq!(entry.source, Source::Admin);
    assert_eq!(entry.actor.kind, ActorKind::User);
    assert_eq!(entry.actor.user, Some(user_id(&app, "eddie")));
    assert_eq!(entry.actor.name.as_deref(), Some("Eddie Editor"));
    let target = entry.target.expect("a target");
    assert_eq!(target.kind, TargetKind::User);
    assert_eq!(target.id, Some(user_id(&app, "eddie").as_uuid()));
    assert_eq!(target.label, "Eddie Editor");
    assert_eq!(entry.details, json!({ "change": "password_reset" }));
    assert_eq!((entry.site, entry.site_group), (None, None));
    // Nothing of the entry names the token or a password.
    let text = serde_json::to_string(&newest_audit(&app).await).expect("serializes");
    for secret in [token.as_str(), NEW_PASSWORD, FIXTURE_PASSWORD] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[laravel::test]
async fn ac_ident_19_an_invitation_creates_an_invited_user_and_mails_the_link() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .as_user("ada")
        .dispatch(invite(
            "New Person",
            "new@oxleaf.test",
            vec![on_demo("editor")],
        ))
        .await
        .expect("ada invites");

    let user = user_detail(&app, output.user).await;
    assert_eq!(user["status"], "invited");
    assert_eq!(user["version"], 1);
    assert_eq!(
        assignments_of(&user),
        [json!(["editor", { "site_group": "demo" }, "all"])]
    );
    assert_eq!(user["invitation"]["expires_at"], "2026-12-08T12:00:00Z");
    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].to, "new@oxleaf.test");
    assert_eq!(mails[0].subject, "You're invited to Oxleaf");
    assert_eq!(mails[0].links.len(), 1, "{:?}", mails[0]);
    assert!(
        mails[0].links[0].starts_with(&format!("{ADMIN_ORIGIN}/admin/invitation/")),
        "{:?}",
        mails[0]
    );
    // The link's path ends at the screen and the token is its fragment.
    invitation_token(&mails[0]);
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::UserInvited);
    let target = entry.target.expect("a target");
    assert_eq!(target.label, "New Person");
    assert_eq!(target.id, Some(output.user.as_uuid()));
    let events = app.events();
    assert_eq!(event_names(&app), ["UserInvited"]);
    assert_eq!(events[0].to_json()["user"], json!(output.user.to_string()));
}

#[laravel::test]
async fn ac_ident_20_an_email_another_user_has_is_taken_whatever_its_case() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch(invite(
            "Paula Again",
            "PAULA@oxleaf.test",
            vec![on_demo("editor")],
        ))
        .await
        .expect_err("paula has the address");

    assert_eq!(
        problems(&error),
        [("email".to_owned(), "users.emailTaken".to_owned(), json!({}))]
    );
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
    assert_eq!(user_count(&app).await, 8);
}

#[laravel::test]
async fn ac_ident_21_an_invitation_needs_an_assignment_and_a_panel_limit_a_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");

    let none = ada
        .dispatch(invite("New Person", "new@oxleaf.test", Vec::new()))
        .await
        .expect_err("no assignment");
    let empty = ada
        .dispatch(invite(
            "New Person",
            "new@oxleaf.test",
            vec![assignment("editor", group("demo"), only(&[]))],
        ))
        .await
        .expect_err("a panel limit without a panel");

    assert_eq!(
        problems(&none),
        [(
            "assignments".to_owned(),
            "users.rolesRequired".to_owned(),
            json!({})
        )]
    );
    assert_eq!(
        problems(&empty),
        [(
            "assignments.0.panels".to_owned(),
            "users.choosePanel".to_owned(),
            json!({})
        )]
    );
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
}

#[laravel::test]
async fn ac_ident_22_an_editor_can_neither_invite_nor_list_users() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = app.as_user("eddie");

    let invited = eddie
        .dispatch(invite(
            "New Person",
            "new@oxleaf.test",
            vec![on_demo("viewer")],
        ))
        .await
        .expect_err("eddie does not hold users.manage");
    let listed = eddie
        .read_json("user_list", json!({}))
        .await
        .expect_err("eddie does not hold users.manage");

    assert_eq!(invited.kind, ErrorKind::PermissionDenied, "{invited}");
    assert_eq!(listed.kind, ErrorKind::PermissionDenied, "{listed}");
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
    assert_eq!(user_count(&app).await, 8);
}

#[laravel::test]
async fn ac_ident_23_accepting_an_invitation_activates_the_user_and_writes_its_audit_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ivy = user_id(&app, "ivy");

    let started = invitation_accept(&app, FIXTURE_IVY_INVITATION_TOKEN, NEW_PASSWORD)
        .await
        .expect("ivy accepts");

    assert_eq!(started.user, ivy);
    assert_eq!(user_detail(&app, ivy).await["status"], "active");
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::UserUpdated);
    assert_eq!(entry.action, "invitation_accept");
    assert_eq!(entry.source, Source::Admin);
    assert_eq!(entry.actor.kind, ActorKind::User);
    assert_eq!(entry.actor.user, Some(ivy));
    assert_eq!(entry.actor.name.as_deref(), Some("Ivy Invited"));
    assert_eq!(
        entry
            .target
            .map(|target| (target.kind, target.id, target.label)),
        Some((
            TargetKind::User,
            Some(ivy.as_uuid()),
            "Ivy Invited".to_owned()
        ))
    );
    assert_eq!(entry.details, json!({ "change": "invitation_accepted" }));
    let again = invitation_accept(&app, FIXTURE_IVY_INVITATION_TOKEN, NEW_PASSWORD)
        .await
        .expect_err("the invitation was accepted");
    assert_eq!(conflict_reason(&again), "token_invalid");
    assert_eq!(audit_count(&app).await, 11);
}

#[laravel::test]
async fn ac_ident_26_a_resent_invitation_replaces_the_previous_one() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ivy = user_id(&app, "ivy");

    let output = app
        .as_user("ada")
        .dispatch(ResendInvitation { user: ivy })
        .await
        .expect("ivy is invited");

    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].to, "ivy@oxleaf.test");
    assert_eq!(mails[0].subject, "You're invited to Oxleaf");
    let token = invitation_token(&mails[0]);
    assert_eq!(
        invitation_check(&app, FIXTURE_IVY_INVITATION_TOKEN).await,
        Ok(InvitationState::Invalid)
    );
    assert_eq!(
        invitation_check(&app, &token).await,
        Ok(InvitationState::Pending {
            email: "ivy@oxleaf.test".to_owned(),
            name: "Ivy Invited".to_owned(),
        })
    );
    assert_eq!(
        user_detail(&app, ivy).await["invitation"]["expires_at"],
        "2026-12-08T12:00:00Z"
    );
    assert_eq!(
        (output.user, output.expires_at),
        (ivy, at("2026-12-08T12:00:00Z"))
    );
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::UserInvited);
    assert_eq!(entry.action, "ResendInvitation");
    assert_eq!(entry.details, json!({ "resend": true }));
    assert_eq!(event_names(&app), ["InvitationResent"]);
}

#[laravel::test]
async fn ac_ident_27_only_an_invited_user_gets_an_invitation_again() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch(ResendInvitation {
            user: user_id(&app, "paula"),
        })
        .await
        .expect_err("paula is active");

    assert_eq!(conflict_reason(&error), "not_invited");
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
}

/// `oxleaf::auth::authenticate_token` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on authenticate_token's result, whose error is oxleaf::Error"
)]
async fn authenticate_token(app: &TestApp, secret: &str) -> Result<TokenIdentity, oxleaf::Error> {
    let secret = secret.to_owned();
    app.scope(async move || oxleaf::auth::authenticate_token(&secret).await)
        .await
}

/// The When of AC-IDENT-28: `ada` deactivates `paula`, who is signed in; returns her session.
async fn deactivate_signed_in_paula(app: &TestApp) -> SessionStarted {
    let s = session_of(app, "paula").await;
    app.as_user("ada")
        .dispatch(DeactivateUser {
            user: user_id(app, "paula"),
        })
        .await
        .expect("ada deactivates paula");
    s
}

#[laravel::test]
async fn ac_ident_28_a_deactivated_user_loses_sessions_sign_in_and_agent_tokens() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let s = deactivate_signed_in_paula(&app).await;

    assert_eq!(
        user_detail(&app, user_id(&app, "paula")).await["status"],
        "deactivated"
    );
    assert_unauthenticated(session_get(&app, &s).await);
    let signed_in = sign_in(&app, "paula@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect_err("a deactivated user cannot sign in");
    assert_eq!(signed_in.kind, ErrorKind::Unauthenticated, "{signed_in}");
    let token = authenticate_token(&app, FIXTURE_AGENT_TOKEN)
        .await
        .expect_err("the owner is not active");
    assert_eq!(token.kind, ErrorKind::Unauthenticated, "{token}");
    assert_eq!(newest_audit(&app).await.code, AuditCode::UserDeactivated);
}

#[laravel::test]
async fn ac_ident_29_a_user_cannot_deactivate_themselves() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch(DeactivateUser {
            user: user_id(&app, "ada"),
        })
        .await
        .expect_err("ada is the actor");

    assert_eq!(conflict_reason(&error), "self_deactivation");
    assert_eq!(
        user_detail(&app, user_id(&app, "ada")).await["status"],
        "active"
    );
}

#[laravel::test]
async fn ac_ident_30_reactivating_brings_back_sign_in_and_agent_tokens() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = user_id(&app, "paula");
    // Given AC-IDENT-28 completed.
    deactivate_signed_in_paula(&app).await;
    let ada = app.as_user("ada");

    let back = ada.dispatch(ReactivateUser { user: paula }).await;
    let eddie = ada
        .dispatch(ReactivateUser {
            user: user_id(&app, "eddie"),
        })
        .await
        .expect_err("eddie is not deactivated");

    assert_eq!(
        back.expect("ada reactivates paula").status,
        UserStatus::Active
    );
    assert_eq!(user_detail(&app, paula).await["status"], "active");
    let identity = authenticate_token(&app, FIXTURE_AGENT_TOKEN)
        .await
        .expect("the content agent authenticates again");
    assert_eq!(identity.owner, paula);
    assert_eq!(identity.token.as_uuid(), app.id("token.contentAgent"));
    let started = sign_in(&app, "paula@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("paula signs in again");
    assert_eq!(started.user, paula);
    assert_eq!(conflict_reason(&eddie), "not_deactivated");
}

#[laravel::test]
async fn ac_ident_31_a_change_at_a_stale_version_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = user_id(&app, "paula");
    let v = version_of(&app, paula).await;
    let ada = app.as_user("ada");

    let first = ada
        .dispatch(reassign(paula, v, vec![on_demo("editor")]))
        .await;
    let second = ada
        .dispatch(reassign(paula, v, vec![on_demo("viewer")]))
        .await
        .expect_err("the version moved on");

    assert_eq!(first.expect("the first change").version.get(), v.get() + 1);
    assert_eq!(second.kind, ErrorKind::StaleVersion, "{second}");
    let ErrorData::StaleVersion {
        current_version,
        actor,
        at: when,
    } = &second.data
    else {
        panic!("no stale-version payload: {second:?}");
    };
    assert_eq!(current_version.get(), v.get() + 1);
    assert_eq!(actor.name.as_deref(), Some("Ada Admin"));
    assert_eq!(actor.user, Some(user_id(&app, "ada")));
    assert_eq!(*when, at("2026-12-01T12:00:00Z"));
    assert_eq!(
        assignments_of(&user_detail(&app, paula).await),
        [json!(["editor", { "site_group": "demo" }, "all"])]
    );
}

#[laravel::test]
async fn ac_ident_32_the_last_administrator_keeps_users_manage() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = user_id(&app, "ada");
    let v = version_of(&app, ada).await;

    let error = app
        .as_user("ada")
        .dispatch(reassign(ada, v, vec![on_demo("editor")]))
        .await
        .expect_err("nobody else holds users.manage");

    assert_eq!(conflict_reason(&error), "last_administrator");
    let roles: Vec<Value> = assignments_of(&user_detail(&app, ada).await)
        .into_iter()
        .map(|a| a[0].clone())
        .collect();
    assert_eq!(roles, [json!("administrator"), json!("administrator")]);
}

#[laravel::test]
async fn ac_ident_61_empty_assignments_are_refused_after_the_version_and_administrator_checks() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let as_ada = app.as_user("ada");
    let (paula, ada) = (user_id(&app, "paula"), user_id(&app, "ada"));
    let (paula_v, ada_v) = (version_of(&app, paula).await, version_of(&app, ada).await);

    let regular = as_ada
        .dispatch(reassign(paula, paula_v, Vec::new()))
        .await
        .expect_err("paula needs an assignment");
    let last = as_ada
        .dispatch(reassign(ada, ada_v, Vec::new()))
        .await
        .expect_err("ada is the last administrator");

    assert_eq!(
        problems(&regular),
        [(
            "assignments".to_owned(),
            "users.rolesRequired".to_owned(),
            json!({})
        )]
    );
    assert_eq!(conflict_reason(&last), "last_administrator");

    // A change moves both versions on; the empty assignments at the old version are stale first.
    for (user, version) in [(paula, paula_v), (ada, ada_v)] {
        as_ada
            .dispatch(UpdateUser {
                user,
                base_version: version,
                name: Some("Renamed".to_owned()),
                admin_language: None,
                assignments: None,
            })
            .await
            .expect("ada renames the user");
        let stale = as_ada
            .dispatch(reassign(user, version, Vec::new()))
            .await
            .expect_err("the version moved on");
        assert_eq!(stale.kind, ErrorKind::StaleVersion, "{stale}");
    }
    assert_eq!(
        assignments_of(&user_detail(&app, paula).await),
        [json!(["publisher", { "site_group": "demo" }, "all"])]
    );
    assert_eq!(assignments_of(&user_detail(&app, ada).await).len(), 2);
}

#[laravel::test]
async fn ac_ident_34_update_account_shows_in_the_session_and_a_token_may_not_update_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = user_id(&app, "ada");
    let s = session_of(&app, "ada").await;

    app.with_session(&s)
        .dispatch(UpdateAccount {
            name: Some("Ada Lovelace".to_owned()),
            admin_language: Some(AdminLanguage::Nl),
            theme: Some(Theme::Dark),
        })
        .await
        .expect("ada updates her account");
    let entry = newest_audit(&app).await;
    let agent = app
        .as_token("token.contentAgent")
        .dispatch(UpdateAccount {
            name: Some("Agent".to_owned()),
            ..UpdateAccount::default()
        })
        .await
        .expect_err("a token has no account");

    let view = session_get(&app, &s).await.expect("ada's session");
    assert_eq!(view["user"]["name"], "Ada Lovelace");
    assert_eq!(view["user"]["admin_language"], "nl");
    assert_eq!(view["user"]["theme"], "dark");
    assert_eq!(entry.code, AuditCode::UserUpdated);
    let target = entry.target.expect("a target");
    assert_eq!(
        (target.kind, target.id),
        (TargetKind::User, Some(ada.as_uuid()))
    );
    assert_eq!(agent.kind, ErrorKind::PermissionDenied, "{agent}");
    assert_eq!(newest_audit(&app).await.seq, entry.seq);
}

#[laravel::test]
async fn ac_ident_35_a_password_change_keeps_the_acting_session_only() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let a = session_of(&app, "ada").await;
    let b = session_of(&app, "ada").await;

    let wrong = app
        .with_session(&a)
        .dispatch(ChangePassword {
            current_password: WRONG_PASSWORD.into(),
            new_password: NEW_PASSWORD.into(),
        })
        .await
        .expect_err("a wrong current password");
    app.with_session(&a)
        .dispatch(ChangePassword {
            current_password: FIXTURE_PASSWORD.into(),
            new_password: NEW_PASSWORD.into(),
        })
        .await
        .expect("the password changes");

    assert_eq!(
        problems(&wrong),
        [(
            "current_password".to_owned(),
            "account.currentPasswordWrong".to_owned(),
            json!({})
        )]
    );
    let view = session_get(&app, &a).await.expect("A stays signed in");
    assert_eq!(view["user"]["name"], "Ada Admin");
    assert_unauthenticated(session_get(&app, &b).await);
    let started = sign_in(&app, "ada@oxleaf.test", NEW_PASSWORD)
        .await
        .expect("the new password signs ada in");
    assert_eq!(started.user, user_id(&app, "ada"));
    let write_log = serde_json::to_string(&app.write_log()).expect("serializes");
    let audit = serde_json::to_string(&newest_audit(&app).await).expect("serializes");
    assert!(write_log.contains("ChangePassword"), "{write_log}");
    assert!(audit.contains("ChangePassword"), "{audit}");
    for password in [FIXTURE_PASSWORD, NEW_PASSWORD, WRONG_PASSWORD] {
        assert!(!write_log.contains(password), "{write_log}");
        assert!(!audit.contains(password), "{audit}");
    }
}

#[laravel::test]
async fn ac_ident_42_the_invitation_mail_is_in_the_new_users_language() {
    let app = TestApp::fixture(Fixture::Ux).await;

    app.as_user("ada")
        .dispatch(InviteUser {
            admin_language: AdminLanguage::Nl,
            ..invite(
                "Nieuw Persoon",
                "nieuw@oxleaf.test",
                vec![on_demo("viewer")],
            )
        })
        .await
        .expect("ada invites");

    let mails = app.mailbox();
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert_eq!(mails[0].to, "nieuw@oxleaf.test");
    assert_eq!(mails[0].subject, "Je bent uitgenodigd voor Oxleaf");
}

#[laravel::test]
async fn ac_ident_47_a_failed_mail_hand_off_stores_no_invited_user() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.fail_next_mail();

    let error = app
        .as_user("ada")
        .dispatch(invite(
            "New Person",
            "new@oxleaf.test",
            vec![on_demo("viewer")],
        ))
        .await
        .expect_err("the hand-off fails");

    assert_eq!(error.kind, ErrorKind::Unavailable, "{error}");
    assert_eq!(user_count(&app).await, 8);
    assert_eq!(audit_count(&app).await, 10);
    assert_eq!(app.database().count("oxleaf_invitations").await, 1);
    assert!(app.events().is_empty());
}

#[laravel::test]
async fn ac_ident_48_the_sixth_wrong_current_password_within_a_minute_is_rate_limited() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let s = session_of(&app, "eddie").await;

    let mut results = Vec::new();
    for _ in 0..6 {
        results.push(
            app.with_session(&s)
                .dispatch(ChangePassword {
                    current_password: WRONG_PASSWORD.into(),
                    new_password: NEW_PASSWORD.into(),
                })
                .await
                .expect_err("a wrong current password changes nothing"),
        );
    }

    for wrong in &results[..5] {
        assert_eq!(
            problems(wrong),
            [(
                "current_password".to_owned(),
                "account.currentPasswordWrong".to_owned(),
                json!({})
            )]
        );
    }
    assert_eq!(retry_after(&results[5]), 60);
    // The password stayed.
    sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect_err("the throttle of eddie's email is full");
    app.clock().advance(Duration::from_secs(60));
    sign_in(&app, "eddie@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("the old password still works once the window ended");
}

#[laravel::test]
async fn ac_ident_50_a_deactivated_user_is_not_deactivated_again() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch(DeactivateUser {
            user: user_id(&app, "dirk"),
        })
        .await
        .expect_err("dirk is deactivated");

    assert_eq!(conflict_reason(&error), "already_deactivated");
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn ac_ident_51_a_role_or_panel_that_is_not_registered_is_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = app.as_user("ada");

    let role = ada
        .dispatch(invite(
            "New Person",
            "new@oxleaf.test",
            vec![on_demo("no-such-role")],
        ))
        .await
        .expect_err("no such role");
    let panel = ada
        .dispatch(invite(
            "New Person",
            "new@oxleaf.test",
            vec![assignment(
                "editor",
                group("demo"),
                only(&["no-such-panel"]),
            )],
        ))
        .await
        .expect_err("no such panel in demo");

    assert_eq!(pointer(&role), "/assignments/0/role");
    assert_eq!(pointer(&panel), "/assignments/0/panels/0");
    assert_eq!(user_count(&app).await, 8);
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
}

// What the ACs above stand on (no AC ID).

#[laravel::test]
async fn invite_user_stores_the_invitation_by_its_hash_and_audits_the_seed_form() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .as_user("ada")
        .dispatch(invite(
            "  New Person ",
            " new@oxleaf.test",
            vec![
                assignment("editor", group("demo"), only(&["news", "pages"])),
                assignment("editor", group("demo"), only(&["pages", "news", "news"])),
            ],
        ))
        .await
        .expect("ada invites");

    let token = invitation_token(&app.mailbox()[0]);
    assert_eq!(
        rows(
            &app,
            "SELECT token_hash, created_at, expires_at FROM oxleaf_invitations WHERE user_id = $1",
            &[json!(output.user.to_string())]
        )
        .await,
        [json!({
            "token_hash": sha256_hex(&token),
            "created_at": "2026-12-01T12:00:00.000Z",
            "expires_at": "2026-12-08T12:00:00.000Z",
        })]
    );
    let user = user_detail(&app, output.user).await;
    assert_eq!(user["name"], "New Person");
    assert_eq!(user["email"], "new@oxleaf.test");
    assert_eq!(user["admin_language"], "en");
    assert_eq!(user["last_sign_in_at"], Value::Null);
    // Equal assignments are stored once.
    assert_eq!(
        assignments_of(&user),
        [json!(["editor", { "site_group": "demo" }, ["news", "pages"]])]
    );
    // The inviting actor made the first version.
    assert_eq!(user["updated_by"]["name"], "Ada Admin");
    assert_eq!(user["updated_at"], "2026-12-01T12:00:00Z");
    let entry = newest_audit(&app).await;
    assert_eq!(entry.action, "InviteUser");
    assert_eq!(entry.actor.name.as_deref(), Some("Ada Admin"));
    assert_eq!(
        entry.details,
        json!({
            "email": "new@oxleaf.test",
            "assignments": [{ "role": "editor", "scope": { "site_group": "demo" }, "panels": ["news", "pages"] }],
        })
    );
    assert_eq!(app.write_log().len(), 1);
    // The invitation works: the new user can accept it.
    let started = invitation_accept(&app, &token, NEW_PASSWORD)
        .await
        .expect("the new user accepts");
    assert_eq!(started.user, output.user);
}

#[laravel::test]
async fn an_unknown_user_is_not_found_after_the_capability_check() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nobody = UserId::new();

    let by_eddie = app
        .as_user("eddie")
        .dispatch(DeactivateUser { user: nobody })
        .await
        .expect_err("eddie does not hold users.manage");
    let by_ada = app
        .as_user("ada")
        .dispatch(reassign(nobody, Version::FIRST, vec![on_demo("viewer")]))
        .await
        .expect_err("no such user");

    assert_eq!(by_eddie.kind, ErrorKind::PermissionDenied, "{by_eddie}");
    assert_eq!(by_ada.kind, ErrorKind::NotFound, "{by_ada}");
    assert!(
        matches!(&by_ada.data, ErrorData::NotFound { resource, id } if resource == "user" && id.as_deref() == Some(nobody.to_string().as_str())),
        "{by_ada:?}"
    );
}

#[laravel::test]
async fn update_user_is_a_no_op_when_nothing_differs_and_the_language_keeps_the_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = user_id(&app, "eddie");
    let v = version_of(&app, eddie).await;
    let ada = app.as_user("ada");

    let same = ada
        .dispatch(UpdateUser {
            name: Some(" Eddie Editor ".to_owned()),
            admin_language: Some(AdminLanguage::En),
            ..reassign(eddie, v, vec![on_demo("editor")])
        })
        .await
        .expect("a no-op");
    assert_eq!(same.version, v);
    assert_eq!(audit_count(&app).await, 10);
    assert!(app.events().is_empty());
    assert!(app.write_log().is_empty());

    let language = ada
        .dispatch(UpdateUser {
            user: eddie,
            base_version: v,
            name: None,
            admin_language: Some(AdminLanguage::Nl),
            assignments: None,
        })
        .await
        .expect("the language changes");
    assert_eq!(
        language.version, v,
        "the version does not cover the language"
    );
    let user = user_detail(&app, eddie).await;
    assert_eq!(user["admin_language"], "nl");
    assert_eq!(user["version"], v.get());
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::UserUpdated);
    assert_eq!(entry.details["changed"], json!(["admin_language"]));
    assert_eq!(
        entry.details["assignments_before"],
        entry.details["assignments_after"]
    );
    assert_eq!(event_names(&app), ["UserUpdated"]);

    let renamed = ada
        .dispatch(UpdateUser {
            user: eddie,
            base_version: v,
            name: Some("Eddie Writer".to_owned()),
            admin_language: None,
            assignments: None,
        })
        .await
        .expect("the name changes");
    assert_eq!(renamed.version.get(), v.get() + 1);
    assert_eq!(
        newest_audit(&app).await.target.expect("a target").label,
        "Eddie Writer"
    );
    // A form rule of the name.
    let blank = ada
        .dispatch(UpdateUser {
            user: eddie,
            base_version: renamed.version,
            name: Some("   ".to_owned()),
            admin_language: None,
            assignments: None,
        })
        .await
        .expect_err("a blank name");
    assert_eq!(
        problems(&blank),
        [(
            "name".to_owned(),
            "validation.required".to_owned(),
            json!({})
        )]
    );
}

#[laravel::test]
async fn update_user_keeps_the_identifier_of_an_assignment_that_stays() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let tess = user_id(&app, "tess");
    let v = version_of(&app, tess).await;
    let before = user_detail(&app, tess).await;
    let translator = before["assignments"]
        .as_array()
        .expect("assignments")
        .iter()
        .find(|a| a["role"] == "translator")
        .expect("tess translates")
        .clone();

    app.as_user("ada")
        .dispatch(reassign(
            tess,
            v,
            vec![
                assignment(
                    "translator",
                    Scope::Site("demo-nl".to_owned()),
                    PanelLimit::All,
                ),
                assignment("editor", Scope::Site("demo-en".to_owned()), only(&["news"])),
            ],
        ))
        .await
        .expect("ada reassigns tess");

    let after = user_detail(&app, tess).await;
    assert_eq!(
        assignments_of(&after),
        [
            json!(["editor", { "site": "demo-en" }, ["news"]]),
            json!(["translator", { "site": "demo-nl" }, "all"]),
        ]
    );
    let kept = after["assignments"]
        .as_array()
        .expect("assignments")
        .iter()
        .find(|a| a["role"] == "translator")
        .expect("tess still translates")
        .clone();
    assert_eq!(kept["id"], translator["id"]);
    assert_eq!(after["version"], v.get() + 1);
    assert_eq!(after["updated_by"]["name"], "Ada Admin");
    let entry = newest_audit(&app).await;
    assert_eq!(entry.details["changed"], json!(["assignments"]));
    assert_eq!(
        entry.details["assignments_before"],
        json!([
            { "role": "translator", "scope": { "site": "demo-nl" }, "panels": "all" },
            { "role": "viewer", "scope": { "site": "demo-en" }, "panels": "all" },
        ])
    );
    assert_eq!(
        entry.details["assignments_after"],
        json!([
            { "role": "editor", "scope": { "site": "demo-en" }, "panels": ["news"] },
            { "role": "translator", "scope": { "site": "demo-nl" }, "panels": "all" },
        ])
    );
    // The change applies to the next request.
    let view = app
        .as_user("tess")
        .read_json("schema_describe", json!({}))
        .await
        .expect("any principal");
    assert_eq!(
        view["site_groups"][0]["sites"][0]["can"],
        json!(["view", "edit"])
    );
}

#[laravel::test]
async fn deactivating_ends_every_session_and_reactivating_follows_the_password() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = user_id(&app, "paula");
    let ivy = user_id(&app, "ivy");
    let s = session_of(&app, "paula").await;
    let v = version_of(&app, paula).await;
    let ada = app.as_user("ada");

    let deactivated = ada
        .dispatch(DeactivateUser { user: paula })
        .await
        .expect("ada deactivates paula");
    assert_eq!(
        (deactivated.user, deactivated.status),
        (paula, UserStatus::Deactivated)
    );
    assert_unauthenticated(session_get(&app, &s).await);
    let user = user_detail(&app, paula).await;
    assert_eq!(user["status"], "deactivated");
    assert_eq!(user["version"], v.get() + 1);
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::UserDeactivated);
    assert_eq!(entry.details, json!({}));
    let error = sign_in(&app, "paula@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect_err("a deactivated user cannot sign in");
    assert_eq!(error.kind, ErrorKind::Unauthenticated);

    let reactivated = ada
        .dispatch(ReactivateUser { user: paula })
        .await
        .expect("ada reactivates paula");
    assert_eq!(reactivated.status, UserStatus::Active);
    assert_eq!(newest_audit(&app).await.code, AuditCode::UserReactivated);
    sign_in(&app, "paula@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("paula signs in again");

    // An invited user without a password comes back invited.
    ada.dispatch(DeactivateUser { user: ivy })
        .await
        .expect("ada deactivates ivy");
    let back = ada
        .dispatch(ReactivateUser { user: ivy })
        .await
        .expect("ada reactivates ivy");
    assert_eq!(back.status, UserStatus::Invited);
    let not = ada
        .dispatch(ReactivateUser {
            user: user_id(&app, "eddie"),
        })
        .await
        .expect_err("eddie is active");
    assert_eq!(conflict_reason(&not), "not_deactivated");
    assert_eq!(
        event_names(&app),
        [
            "UserDeactivated",
            "UserReactivated",
            "UserDeactivated",
            "UserReactivated"
        ]
    );
}

#[laravel::test]
async fn update_account_changes_the_users_own_settings_and_only_the_name_grows_the_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = user_id(&app, "eddie");
    let v = version_of(&app, eddie).await;
    let me = app.as_user("eddie");

    let themed = me
        .dispatch(UpdateAccount {
            name: None,
            admin_language: Some(AdminLanguage::Nl),
            theme: Some(Theme::Dark),
        })
        .await
        .expect("eddie changes his settings");
    assert_eq!(themed.user, eddie);
    assert_eq!(version_of(&app, eddie).await, v);
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::UserUpdated);
    assert_eq!(entry.action, "UpdateAccount");
    assert_eq!(
        entry.details,
        json!({ "changed": ["admin_language", "theme"] })
    );

    let unchanged = me
        .dispatch(UpdateAccount {
            name: Some("Eddie Editor".to_owned()),
            admin_language: Some(AdminLanguage::Nl),
            theme: Some(Theme::Dark),
        })
        .await
        .expect("a no-op");
    assert_eq!(unchanged.user, eddie);
    assert_eq!(audit_count(&app).await, 11);

    me.dispatch(UpdateAccount {
        name: Some("Eddie Writer".to_owned()),
        ..UpdateAccount::default()
    })
    .await
    .expect("eddie renames himself");
    let user = user_detail(&app, eddie).await;
    assert_eq!(user["version"], v.get() + 1);
    assert_eq!(user["updated_by"]["name"], "Eddie Writer");
    let entry = newest_audit(&app).await;
    assert_eq!(entry.details, json!({ "changed": ["name"] }));
    assert_eq!(entry.actor.name.as_deref(), Some("Eddie Writer"));
    assert_eq!(event_names(&app), ["AccountUpdated", "AccountUpdated"]);

    let long = me
        .dispatch(UpdateAccount {
            name: Some("x".repeat(121)),
            ..UpdateAccount::default()
        })
        .await
        .expect_err("a name over 120 characters");
    assert_eq!(
        problems(&long),
        [(
            "name".to_owned(),
            "validation.maxLength".to_owned(),
            json!({ "max": 120 })
        )]
    );
}

#[laravel::test]
async fn the_account_actions_need_a_user_actor_and_a_valid_new_password() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let system = app
        .as_system()
        .dispatch(UpdateAccount::default())
        .await
        .expect_err("the system actor has no account");
    assert_eq!(denied_reason(&system), None);
    let short = app
        .as_user("eddie")
        .dispatch(ChangePassword {
            current_password: FIXTURE_PASSWORD.into(),
            new_password: "short".into(),
        })
        .await
        .expect_err("too short");
    assert_eq!(
        problems(&short),
        [(
            "new_password".to_owned(),
            "auth.passwordTooShort".to_owned(),
            json!({ "min": 12 })
        )]
    );
    // Every dispatch counts before the transaction; a right current password clears the count only
    // when the change commits, so this failed one stays counted.
    assert_eq!(
        rows(&app, "SELECT \"key\", \"count\" FROM oxleaf_throttles", &[]).await,
        [json!({ "key": "sign_in:eddie@oxleaf.test", "count": 1 })]
    );
    let both = app
        .as_user("eddie")
        .dispatch(ChangePassword {
            current_password: WRONG_PASSWORD.into(),
            new_password: "x".repeat(129).into(),
        })
        .await
        .expect_err("both are wrong");
    assert_eq!(
        problems(&both),
        [
            (
                "current_password".to_owned(),
                "account.currentPasswordWrong".to_owned(),
                json!({})
            ),
            (
                "new_password".to_owned(),
                "auth.passwordTooLong".to_owned(),
                json!({ "max": 128 })
            ),
        ]
    );
    assert_eq!(
        rows(&app, "SELECT \"key\" FROM oxleaf_throttles", &[]).await,
        [json!({ "key": "sign_in:eddie@oxleaf.test" })]
    );
    assert_eq!(audit_count(&app).await, 10);
    // Without a session context every session of the user is another one.
    let s = session_of(&app, "eddie").await;
    app.as_user("eddie")
        .dispatch(ChangePassword {
            current_password: FIXTURE_PASSWORD.into(),
            new_password: NEW_PASSWORD.into(),
        })
        .await
        .expect("the password changes");
    assert_unauthenticated(session_get(&app, &s).await);
    assert_eq!(
        newest_audit(&app).await.details,
        json!({ "change": "password" })
    );
}

#[laravel::test]
async fn an_agent_token_is_refused_by_every_user_and_account_action_before_anything_else() {
    // The When of AC-ACTION-14 with `paula`'s content agent through the CLI; AC-ACTION-14 itself
    // (a token that `ada` minted with `CreateToken`) is in action.rs.
    let app = TestApp::fixture(Fixture::Ux).await;
    let token = app.as_principal(Principal::cli_token(
        TokenId::from_uuid(app.id("token.contentAgent")).expect("never nil"),
        user_id(&app, "paula"),
    ));
    let ivy = user_id(&app, "ivy");

    let mut errors = vec![
        token
            .dispatch(invite(
                "Mallory",
                "mallory@oxleaf.test",
                vec![on_demo("administrator")],
            ))
            .await
            .expect_err("user only"),
        token
            .dispatch(ResendInvitation { user: ivy })
            .await
            .expect_err("user only"),
        token
            .dispatch(DeactivateUser { user: ivy })
            .await
            .expect_err("user only"),
        token
            .dispatch(ReactivateUser { user: ivy })
            .await
            .expect_err("user only"),
        token
            .dispatch(UpdateAccount::default())
            .await
            .expect_err("user only"),
    ];
    errors.push(
        token
            .dispatch_json(
                "user_update",
                json!({ "user": ivy, "base_version": 1, "name": "Mallory" }),
            )
            .await
            .expect_err("user only"),
    );
    errors.push(
        token
            .dispatch_json(
                "password_change",
                json!({ "current_password": FIXTURE_PASSWORD, "new_password": NEW_PASSWORD }),
            )
            .await
            .expect_err("user only"),
    );

    for error in &errors {
        assert_eq!(
            denied_reason(error).as_deref(),
            Some("user_only"),
            "{error}"
        );
    }
    assert_eq!(user_count(&app).await, 8);
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn the_last_holder_of_users_manage_is_kept_and_an_app_without_one_is_not_blocked() {
    // MiniNote: `mia` is the only user who holds users.manage.
    let app = mini_note::build().await;
    let mia = user_id(&app, "mia");
    let system = app.as_system();

    let deactivated = system
        .dispatch(DeactivateUser { user: mia })
        .await
        .expect_err("mia is the last manager");
    let demoted = system
        .dispatch(reassign(
            mia,
            Version::FIRST,
            vec![assignment("pub-only", group("g"), PanelLimit::All)],
        ))
        .await
        .expect_err("mia is the last manager");
    assert_eq!(conflict_reason(&deactivated), "last_administrator");
    assert_eq!(conflict_reason(&demoted), "last_administrator");
    // Another user's change takes nothing away.
    system
        .dispatch(DeactivateUser {
            user: user_id(&app, "pat"),
        })
        .await
        .expect("pat holds no users.manage");

    // ActionLab: nobody holds users.manage, so a change takes nothing away either.
    let lab = crate::schemas::action_lab::app().await;
    let lab_editor = UserId::from_uuid(lab.id("user.lab")).expect("never nil");
    let renamed = lab
        .as_system()
        .dispatch(UpdateUser {
            user: lab_editor,
            base_version: Version::FIRST,
            name: Some("Lab Writer".to_owned()),
            admin_language: None,
            assignments: None,
        })
        .await
        .expect("nothing is taken away");
    assert_eq!(renamed.version.get(), 2);
}

/// The rows of the auth tables that `auth.prune` removes.
async fn auth_rows(app: &TestApp) -> [u64; 4] {
    let database = app.database();
    [
        database.count("oxleaf_sessions").await,
        database.count("oxleaf_invitations").await,
        database.count("oxleaf_password_resets").await,
        database.count("oxleaf_throttles").await,
    ]
}

#[laravel::test]
async fn ac_ident_43_the_scheduler_prunes_expired_resets_and_ended_throttle_windows() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // AC-IDENT-12: a reset token that expires at 13:00, and the throttle row of its mail.
    password_forgot(&app, "eddie@oxleaf.test")
        .await
        .expect("password_forgot succeeds");
    assert_eq!(app.mailbox().len(), 1);
    assert_eq!(app.database().count("oxleaf_password_resets").await, 1);
    assert_eq!(app.database().count("oxleaf_throttles").await, 1);

    app.clock().set(at("2026-12-02T13:00:01Z"));
    let executed = app.run_scheduler().await;

    assert_eq!(app.database().count("oxleaf_password_resets").await, 0);
    assert_eq!(app.database().count("oxleaf_throttles").await, 0);
    assert!(
        !executed.iter().any(|job| job.job == "auth.prune"),
        "{executed:?}"
    );
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn auth_prune_keeps_a_reset_until_24_hours_after_it_expired_and_a_throttle_until_its_window_ends()
 {
    let app = TestApp::fixture(Fixture::Ux).await;
    password_forgot(&app, "eddie@oxleaf.test")
        .await
        .expect("password_forgot succeeds");
    // The sign-in throttle's window is 60 seconds, the reset mail's 60 minutes.
    let _ = sign_in(&app, "ada@oxleaf.test", "not the password").await;
    assert_eq!(auth_rows(&app).await, [0, 1, 1, 2]);

    app.clock().set(at("2026-12-01T12:00:59Z"));
    assert!(app.run_scheduler().await.is_empty());
    assert_eq!(
        auth_rows(&app).await,
        [0, 1, 1, 2],
        "both windows still run"
    );

    app.clock().set(at("2026-12-01T12:01:00Z"));
    app.run_scheduler().await;
    assert_eq!(
        auth_rows(&app).await,
        [0, 1, 1, 1],
        "the sign-in window ended"
    );

    app.clock().set(at("2026-12-02T13:00:00Z"));
    app.run_scheduler().await;
    assert_eq!(
        auth_rows(&app).await,
        [0, 1, 1, 0],
        "the reset expired exactly 24 hours ago"
    );
}

#[laravel::test]
async fn auth_prune_ends_sessions_that_are_no_longer_valid_and_drops_old_invitations() {
    let app = TestApp::fixture(Fixture::Ux).await;
    sign_in(&app, "ada@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("a session");
    app.clock().set(at("2026-12-01T16:00:00Z"));
    sign_in(&app, "paula@oxleaf.test", FIXTURE_PASSWORD)
        .await
        .expect("a session");
    assert_eq!(auth_rows(&app).await, [2, 1, 0, 0]);

    // ada's session has been idle for 8 hours, paula's for 4.
    app.clock().set(at("2026-12-01T20:00:00Z"));
    app.run_scheduler().await;
    assert_eq!(auth_rows(&app).await, [1, 1, 0, 0]);

    // A session whose user is no longer active is not valid either (written below the
    // dispatcher, since `DeactivateUser` deletes the sessions itself).
    let mut tx = app.storage().begin().await.expect("a transaction");
    framework_execute(
        &mut tx,
        "UPDATE oxleaf_users SET status = 'deactivated' WHERE email_key = $1",
        &[json!("paula@oxleaf.test")],
    )
    .await;
    tx.commit().await.expect("committed");
    app.run_scheduler().await;
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);

    // ivy's invitation expires at 2026-12-07T16:00:00Z and is kept for 30 days after. The first
    // run this late also executes the fixture's two schedules (spring's publish, winterSale's
    // unpublish) and purges its two trash items, each with its audit entry; pruning adds none.
    app.clock().set(at("2027-01-06T16:00:00Z"));
    let scheduled = app.run_scheduler().await;
    assert_eq!(app.database().count("oxleaf_invitations").await, 1);
    let jobs: Vec<&str> = scheduled.iter().map(|job| job.job.as_str()).collect();
    assert_eq!(
        jobs,
        [
            "schedule.run_due",
            "schedule.run_due",
            "trash.purge",
            "trash.purge"
        ],
        "{scheduled:?}"
    );
    app.clock().set(at("2027-01-06T16:00:01Z"));
    let executed = app.run_scheduler().await;
    assert_eq!(app.database().count("oxleaf_invitations").await, 0);
    assert!(executed.is_empty(), "{executed:?}");
    assert_eq!(audit_count(&app).await, 14);
}

#[laravel::test]
async fn ac_ident_58_a_callers_rollback_cannot_bypass_the_password_throttle() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = app.as_user("eddie");
    let mut kinds = Vec::new();

    for _ in 0..6 {
        let rolled_back = app
            .app()
            .scope(async || {
                laravel::db::transaction(async |_| {
                    let error = eddie
                        .dispatch(ChangePassword {
                            current_password: WRONG_PASSWORD.into(),
                            new_password: NEW_PASSWORD.into(),
                        })
                        .await
                        .expect_err("a wrong current password");
                    Err::<(), _>(laravel::Error::from(error))
                })
                .await
            })
            .await;
        let error = rolled_back.expect_err("the transaction rolls back");
        let error = error
            .downcast_ref::<oxleaf::Error>()
            .expect("the dispatch's error")
            .clone();
        kinds.push(error.kind);
        if error.kind == ErrorKind::ValidationFailed {
            assert_eq!(
                problems(&error),
                [(
                    "current_password".to_owned(),
                    "account.currentPasswordWrong".to_owned(),
                    json!({})
                )]
            );
        }
    }

    if app.db() == Db::Sqlite {
        assert_eq!(kinds, [ErrorKind::Unavailable; 6]);
        assert_eq!(app.database().count("oxleaf_throttles").await, 0);
        return;
    }
    assert_eq!(
        kinds,
        [
            ErrorKind::ValidationFailed,
            ErrorKind::ValidationFailed,
            ErrorKind::ValidationFailed,
            ErrorKind::ValidationFailed,
            ErrorKind::ValidationFailed,
            ErrorKind::RateLimited,
        ],
        "each rolled-back transaction kept its counted attempt"
    );
}

/// The caller already holds SQLite's only write lock, even before its first statement.
#[laravel::test]
async fn sqlite_refuses_uncountable_attempts_before_the_busy_timeout() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != Db::Sqlite {
        return;
    }
    let eddie = app.as_user("eddie");
    let email = "eddie@oxleaf.test";
    let started = std::time::Instant::now();
    app.scope(async || {
        laravel::db::transaction(async |_| {
            let change = eddie
                .dispatch(ChangePassword {
                    current_password: FIXTURE_PASSWORD.into(),
                    new_password: NEW_PASSWORD.into(),
                })
                .await
                .expect_err("the current password cannot be checked");
            let login = oxleaf::auth::sign_in(SignIn {
                email: email.to_owned(),
                password: FIXTURE_PASSWORD.into(),
            })
            .await
            .expect_err("the sign-in cannot be counted");
            let reset = oxleaf::auth::password_forgot(email)
                .await
                .expect_err("the reset request cannot be counted");
            for error in [change, login, reset] {
                assert_eq!(error.kind, ErrorKind::Unavailable, "{error}");
            }
            Ok(())
        })
        .await
    })
    .await
    .expect("the caller commits");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(app.mailbox().is_empty());
    assert_eq!(app.database().count("oxleaf_sessions").await, 0);
    sign_in(&app, email, FIXTURE_PASSWORD)
        .await
        .expect("the password is unchanged and the lock is free");
}

/// On Postgres a success clears the sign-in key inside the caller's transaction. The next
/// count has to wait on that row from its own connection, up to the 5 second lock timeout.
#[laravel::test]
async fn postgres_bounds_the_wait_for_a_count_after_a_success_in_the_same_transaction() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != Db::Postgres {
        return;
    }
    let eddie = app.as_user("eddie");
    let started = std::time::Instant::now();

    let second = app
        .app()
        .scope(async || {
            laravel::db::transaction(async |_| {
                eddie
                    .dispatch(ChangePassword {
                        current_password: FIXTURE_PASSWORD.into(),
                        new_password: NEW_PASSWORD.into(),
                    })
                    .await
                    .expect("the password changes");
                let second = eddie
                    .dispatch(ChangePassword {
                        current_password: NEW_PASSWORD.into(),
                        new_password: "another-password-2".into(),
                    })
                    .await;
                Ok::<_, laravel::Error>(second)
            })
            .await
        })
        .await
        .expect("the caller commits");

    let error = second.expect_err("the second count cannot commit beside the cleared key");
    assert_eq!(error.kind, ErrorKind::Unavailable, "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "the count's wait is bounded: {:?}",
        started.elapsed()
    );
    sign_in(&app, "eddie@oxleaf.test", NEW_PASSWORD)
        .await
        .expect("the first change committed with the caller");
}

#[laravel::test]
async fn ac_ident_59_provisioning_and_change_password_store_an_argon2id_hash() {
    let app = mini_note::build().await;
    let mia = UserId::from_uuid(fixture_id("user.mia")).expect("never nil");
    let stored_hash = async || {
        let rows = app
            .database()
            .query(
                "SELECT password_hash FROM oxleaf_users WHERE id = $1",
                &[json!(mia.to_string())],
            )
            .await;
        rows[0]["password_hash"]
            .as_str()
            .expect("mia has a password hash")
            .to_owned()
    };

    let provisioned = stored_hash().await;
    app.as_user("mia")
        .dispatch(ChangePassword {
            current_password: FIXTURE_PASSWORD.into(),
            new_password: "fourteen-chars".into(),
        })
        .await
        .expect("the password changes");
    let changed = stored_hash().await;

    // The hashes stay out of the failure messages.
    assert!(
        provisioned.starts_with("$argon2id$"),
        "the provisioned hash is not an Argon2id PHC string"
    );
    assert!(
        changed.starts_with("$argon2id$"),
        "the changed hash is not an Argon2id PHC string"
    );
    assert!(
        provisioned != changed,
        "the change kept the provisioned hash"
    );
}

/// `oxleaf::auth::provision::first_administrator` inside the app.
async fn first_administrator(app: &TestApp, site_group: &'static str) -> Option<UserId> {
    app.scope(async move || provision::first_administrator(site_group).await)
        .await
        .expect("the read succeeds")
}

/// A user with the role `administrator` on `scope`, without a password.
fn administrator(email: &str, status: UserStatus, scope: Scope) -> ProvisionUser {
    ProvisionUser {
        id: None,
        name: "Another Admin".to_owned(),
        email: email.to_owned(),
        admin_language: AdminLanguage::En,
        password: None,
        status,
        assignments: vec![assignment("administrator", scope, PanelLimit::All)],
        last_sign_in_at: None,
    }
}

#[laravel::test]
async fn ac_ident_60_first_administrator_is_the_earliest_active_administrator() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let audit_before = audit_count(&app).await;

    let first = first_administrator(&app, "demo").await;
    let unknown = first_administrator(&app, "nope").await;
    // Created before `ada` (2026-11-10) and with a lower email: only its status keeps it out.
    app.clock().set(at("2026-11-01T08:00:00Z"));
    provision(
        &app,
        administrator("aaron@oxleaf.test", UserStatus::Deactivated, group("demo")),
    )
    .await
    .expect("provisioned");
    let again = first_administrator(&app, "demo").await;

    assert_eq!(first, Some(user_id(&app, "ada")));
    assert_eq!(unknown, None);
    assert_eq!(again, first);
    assert_eq!(audit_count(&app).await, audit_before);
}

#[laravel::test]
async fn first_administrator_orders_by_creation_then_email_and_skips_site_limits() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock().set(at("2026-11-01T08:00:00Z"));
    provision(
        &app,
        administrator(
            "aaron@oxleaf.test",
            UserStatus::Active,
            Scope::Site("demo-en".to_owned()),
        ),
    )
    .await
    .expect("provisioned");
    app.clock().set(at("2026-11-05T08:00:00Z"));
    let zed = provision(
        &app,
        administrator("zed@oxleaf.test", UserStatus::Active, group("demo")),
    )
    .await
    .expect("provisioned");

    let earlier = first_administrator(&app, "demo").await;
    let abe = provision(
        &app,
        administrator("abe@oxleaf.test", UserStatus::Active, group("demo")),
    )
    .await
    .expect("provisioned");
    let tied = first_administrator(&app, "demo").await;

    assert_eq!(earlier, Some(zed));
    assert_eq!(tied, Some(abe));
    assert_eq!(
        first_administrator(&app, "brand-b").await,
        Some(user_id(&app, "ada"))
    );
}

#[laravel::test]
async fn ac_ident_33_a_changed_assignment_applies_to_the_running_session() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let s = session_of(&app, "paula").await;
    let paula = user_id(&app, "paula");
    let v = version_of(&app, paula).await;
    app.as_user("ada")
        .dispatch(reassign(paula, v, vec![on_demo("editor")]))
        .await
        .expect("ada makes paula an editor");
    let base = crate::publish::version(&app, "leaf.services", "demo-en").await;

    let denied = app
        .with_session(&s)
        .dispatch(crate::publish::publish("leaf.services", "demo-en", base))
        .await
        .expect_err("an editor may not publish");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(
        crate::publish::get(&app, "leaf.services", "demo-en").await["status"],
        "changed"
    );
}
