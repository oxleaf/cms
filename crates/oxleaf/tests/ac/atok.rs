//! ATOK: agent tokens.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: the token store through `oxleaf::auth::provision::token`, the order and the members of
//! `token_list`, the seeded tokens, `TestApp::as_token`, the token actions and what a token holds;
//! they carry no AC ID. The tests that read the table `oxleaf_tokens` may, because the token tests
//! own that table. Every test runs on both databases.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;

use laravel::time::Timestamp;
use oxleaf::action::{Actor, ContentEvent, ErrorData, Principal, Source};
use oxleaf::audit::{AuditCode, AuditEntry, AuditList, AuditLog, TargetKind, TargetState};
use oxleaf::auth::provision::{self, ProvisionToken};
use oxleaf::auth::{
    Access, AssignmentInput, Capability, CreateToken, InviteUser, LeafAction, PanelLimit,
    RevokeToken, Scope, TokenCreated, TokenIdentity, UpdateAccount, ViewFilter,
};
use oxleaf::id::{LeafId, TokenId, UserId};
use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::schemas::action_lab::{self, LAB_TOKEN};

fn at(text: &str) -> Timestamp {
    text.parse().expect("an RFC 3339 time")
}

fn user_id(app: &TestApp, name: &str) -> UserId {
    UserId::from_uuid(app.id(&format!("user.{name}"))).expect("never nil")
}

fn content_agent(app: &TestApp) -> TokenId {
    TokenId::from_uuid(app.id("token.contentAgent")).expect("never nil")
}

/// `oxleaf::auth::authenticate_token` inside the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on authenticate_token's result, whose error is oxleaf::Error"
)]
async fn authenticate(app: &TestApp, secret: &str) -> Result<TokenIdentity, Error> {
    let secret = secret.to_owned();
    app.scope(async move || oxleaf::auth::authenticate_token(&secret).await)
        .await
}

/// `token_list` as a user of the app.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the read's result, whose error is oxleaf::Error"
)]
async fn token_list(app: &TestApp, reader: &str, input: Value) -> Result<Value, Error> {
    app.as_user(reader).read_json("token_list", input).await
}

/// The items of a `token_list` result.
fn items(list: &Value) -> Vec<Value> {
    list["items"].as_array().expect("items").clone()
}

/// The one item of `token_list` with this name.
fn item(list: &Value, name: &str) -> Value {
    let found: Vec<Value> = items(list)
        .into_iter()
        .filter(|item| item["name"] == name)
        .collect();
    assert_eq!(found.len(), 1, "{list:#}");
    found[0].clone()
}

/// `paula`'s token list, read as `paula`.
async fn paulas_tokens(app: &TestApp) -> Value {
    token_list(app, "paula", json!({}))
        .await
        .expect("paula reads her tokens")
}

/// The stored `last_used_at` of a token, read from the table `oxleaf_tokens`.
async fn stored_last_used(app: &TestApp, token: TokenId) -> Value {
    let rows = app
        .database()
        .query(
            "SELECT last_used_at FROM oxleaf_tokens WHERE id = $1",
            &[json!(token.to_string())],
        )
        .await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows[0]["last_used_at"].clone()
}

/// The number of audit entries, through the audit log itself.
async fn audit_count(app: &TestApp) -> u64 {
    app.resolve::<oxleaf::audit::AuditLog>()
        .list(oxleaf::audit::AuditList::default())
        .await
        .expect("a page")
        .total
}

fn assert_unauthenticated<T: std::fmt::Debug>(result: Result<T, Error>) -> Error {
    let error = result.expect_err("not authenticated");
    assert_eq!(error.kind, ErrorKind::Unauthenticated, "{error}");
    error
}

/// A secret of the right form that no token has: `oxl_` and 43 random hex characters.
fn random_secret() -> String {
    let random = format!(
        "{}{}",
        TokenId::new().as_uuid().simple(),
        TokenId::new().as_uuid().simple()
    );
    format!("oxl_{}", &random[..43])
}

fn scopes(value: Value) -> BTreeMap<String, Vec<LeafAction>> {
    serde_json::from_value(value).expect("scopes")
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

/// The names of the events emitted since the app was built, oldest first.
fn event_names(app: &TestApp) -> Vec<&'static str> {
    app.events().iter().map(ContentEvent::name).collect()
}

/// The `PermissionDenied` payload of an error, as `(permission, site, reason)`.
fn denied(error: &Error) -> (Option<String>, Option<String>, Option<String>) {
    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    let ErrorData::PermissionDenied {
        permission,
        site,
        reason,
    } = &error.data
    else {
        panic!("no permission_denied payload: {error:?}");
    };
    (permission.clone(), site.clone(), reason.clone())
}

/// `CreateToken` with the default lifetime.
fn create(name: &str, value: Value) -> CreateToken {
    CreateToken {
        name: name.to_owned(),
        expires_in_days: None,
        scopes: scopes(value),
    }
}

/// The scopes of the token of AC-BIN-10 and AC-ACTION-13: every scope on every site.
fn every_scope() -> Value {
    let all = json!(["view", "edit", "publish", "delete"]);
    json!({ "demo-en": all, "demo-nl": all, "brand-b-en": all })
}

/// `ada` mints the token of AC-BIN-10: "Cleanup bot", every scope on every site.
async fn cleanup_bot(app: &TestApp) -> TokenCreated {
    app.as_user("ada")
        .dispatch(create("Cleanup bot", every_scope()))
        .await
        .expect("ada creates the cleanup bot")
}

#[laravel::test]
async fn ac_atok_01_eddie_creates_a_token_for_demo_nl_with_view_added() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let created = app
        .as_user("eddie")
        .dispatch_json(
            "token_create",
            json!({ "name": "Translator bot", "scopes": { "demo-nl": ["edit"] } }),
        )
        .await
        .expect("eddie holds edit on demo-nl");

    let secret = created["secret"].as_str().expect("a secret");
    let body = secret.strip_prefix("oxl_").expect("oxl_ first");
    assert_eq!(body.len(), 43, "{secret}");
    assert!(
        body.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "{secret}"
    );
    assert_eq!(created["scopes"], json!({ "demo-nl": ["view", "edit"] }));
    assert_eq!(created["expires_at"], "2026-12-31T12:00:00Z");
    assert_eq!(created["name"], "Translator bot");
    let list = token_list(&app, "eddie", json!({})).await.expect("his own");
    assert_eq!(items(&list).len(), 1, "{list:#}");
    let item = item(&list, "Translator bot");
    assert_eq!(item["last_used_at"], Value::Null);
    assert_eq!(item["id"], created["token"]);
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::TokenCreated);
    assert_eq!(
        entry.actor.user.map(|user| user.as_uuid()),
        Some(app.id("user.eddie"))
    );
    assert_eq!(
        serde_json::to_value(&entry.actor).expect("an actor")["kind"],
        "user"
    );
    let target = entry.target.expect("a target");
    assert_eq!(target.kind, TargetKind::Token);
    assert_eq!(target.label, "Translator bot");
    assert_eq!(
        target.id.map(|id| id.to_string()),
        created["token"].as_str().map(str::to_owned)
    );
    assert_eq!(event_names(&app), ["TokenCreated"]);
}

#[laravel::test]
async fn ac_atok_02_the_secret_is_stored_only_as_its_hash_and_appears_nowhere_else() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = app
        .as_user("eddie")
        .dispatch(create("Translator bot", json!({ "demo-nl": ["edit"] })))
        .await
        .expect("the token of AC-ATOK-01");
    let secret = created.secret.clone();

    let rows = app
        .database()
        .query("SELECT * FROM oxleaf_tokens", &[])
        .await;
    let list = token_list(&app, "eddie", json!({})).await.expect("his own");
    let entry = newest_audit(&app).await;
    let events: Vec<Value> = app.events().iter().map(ContentEvent::to_json).collect();
    let write_log = serde_json::to_string(&app.write_log()).expect("serializes");

    let row = rows
        .iter()
        .find(|row| row["id"] == json!(created.token.to_string()))
        .expect("the new token's row");
    assert_eq!(row["secret_hash"], json!(sha256_hex(&secret)));
    let table = serde_json::to_string(&rows).expect("serializes");
    assert!(!table.contains(&secret), "{table}");
    assert!(table.contains("Translator bot"), "{table}");
    let listed = list.to_string();
    assert!(!listed.contains(&secret), "{listed}");
    assert!(listed.contains("Translator bot"), "{listed}");
    let audit = serde_json::to_string(&entry).expect("serializes");
    assert!(!audit.contains(&secret), "{audit}");
    assert!(audit.contains("token_created"), "{audit}");
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["event"], "TokenCreated");
    assert_eq!(events[0]["token"], json!(created.token.to_string()));
    assert_eq!(events[0]["user"], json!(app.id("user.eddie")));
    assert!(!events[0].to_string().contains(&secret), "{}", events[0]);
    assert!(write_log.contains("CreateToken"), "{write_log}");
    assert!(!write_log.contains(&secret), "{write_log}");
}

#[laravel::test]
async fn ac_atok_03_a_token_lives_7_30_90_or_365_days_and_no_other_number() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = app.as_user("eddie");
    let mut results = Vec::new();

    for (name, days) in [("t7", 7), ("t90", 90), ("t365", 365), ("t60", 60)] {
        results.push(
            eddie
                .dispatch_json(
                    "token_create",
                    json!({
                        "name": name,
                        "scopes": { "demo-en": ["view"] },
                        "expires_in_days": days,
                    }),
                )
                .await,
        );
    }

    let expiries: Vec<Value> = results[..3]
        .iter()
        .map(|result| result.as_ref().expect("a lifetime of the four")["expires_at"].clone())
        .collect();
    assert_eq!(
        expiries,
        [
            json!("2026-12-08T12:00:00Z"),
            json!("2027-03-01T12:00:00Z"),
            json!("2027-12-01T12:00:00Z"),
        ]
    );
    let t60 = results[3].as_ref().expect_err("60 days is not a lifetime");
    assert_eq!(
        issue(t60),
        ("/expires_in_days".to_owned(), "enum".to_owned())
    );
    let list = token_list(&app, "eddie", json!({})).await.expect("his own");
    let names: Vec<Value> = items(&list)
        .iter()
        .map(|item| item["name"].clone())
        .collect();
    assert_eq!(names, [json!("t365"), json!("t90"), json!("t7")]);
}

#[laravel::test]
async fn ac_atok_04_scopes_beyond_what_the_owner_holds_are_denied() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let eddie = app
        .as_user("eddie")
        .dispatch(create(
            "Publisher",
            json!({ "demo-en": ["view", "publish"] }),
        ))
        .await
        .expect_err("eddie does not hold publish");
    let bob = app
        .as_user("bob")
        .dispatch(create("Reader", json!({ "demo-en": ["view"] })))
        .await
        .expect_err("bob holds nothing on demo-en");

    assert_eq!(
        denied(&eddie),
        (Some("publish".to_owned()), Some("demo-en".to_owned()), None)
    );
    assert_eq!(
        denied(&bob),
        (Some("view".to_owned()), Some("demo-en".to_owned()), None)
    );
    for user in ["eddie", "bob"] {
        let list = token_list(&app, user, json!({})).await.expect("their own");
        assert_eq!(list, json!({ "items": [] }), "{user}");
    }
    assert_eq!(app.database().count("oxleaf_tokens").await, 1);
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn ac_atok_05_the_form_rules_answer_validation_failed_per_owner() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = app.as_user("paula");
    let view = json!({ "demo-en": ["view"] });

    let taken = paula
        .dispatch_json(
            "token_create",
            json!({ "name": "Content agent", "scopes": view }),
        )
        .await
        .expect_err("paula has a token of that name");
    let empty = paula
        .dispatch_json("token_create", json!({ "name": "Empty", "scopes": {} }))
        .await
        .expect_err("no scope");
    let blank = paula
        .dispatch_json("token_create", json!({ "name": "   ", "scopes": view }))
        .await
        .expect_err("a blank name");
    let eddies = app
        .as_user("eddie")
        .dispatch_json(
            "token_create",
            json!({ "name": "Content agent", "scopes": view }),
        )
        .await
        .expect("the name is unique per owner");

    assert_eq!(
        problems(&taken),
        [("name".to_owned(), "tokens.nameTaken".to_owned(), json!({}))]
    );
    assert_eq!(
        problems(&empty),
        [(
            "scopes".to_owned(),
            "tokens.scopeRequired".to_owned(),
            json!({})
        )]
    );
    assert_eq!(
        problems(&blank),
        [(
            "name".to_owned(),
            "validation.required".to_owned(),
            json!({})
        )]
    );
    for error in [&taken, &empty, &blank] {
        assert_eq!(
            error.to_json()["error"]["problems"][0]["tier"],
            "save",
            "{error}"
        );
    }
    assert_eq!(eddies["name"], "Content agent");
    assert_eq!(items(&paulas_tokens(&app).await).len(), 1);
}

#[laravel::test]
async fn ac_atok_09_a_revoked_token_no_longer_authenticates() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = content_agent(&app);

    let revoked = app
        .as_user("paula")
        .dispatch(RevokeToken { token: agent })
        .await
        .expect("paula revokes her own token");

    assert_eq!(revoked.token, agent);
    assert_unauthenticated(authenticate(&app, FIXTURE_AGENT_TOKEN).await);
    assert_eq!(paulas_tokens(&app).await, json!({ "items": [] }));
    let entry = newest_audit(&app).await;
    assert_eq!(entry.code, AuditCode::TokenRevoked);
    let target = entry.target.expect("a target");
    assert_eq!(target.kind, TargetKind::Token);
    assert_eq!(target.label, "Content agent");
    assert_eq!(target.id, Some(agent.as_uuid()));
    assert_eq!(target.state, TargetState::Gone);
    assert_eq!(
        entry.details,
        json!({ "owner": user_id(&app, "paula").to_string() })
    );
    assert_eq!(event_names(&app), ["TokenRevoked"]);
    let event = app.events()[0].to_json();
    assert_eq!(event["token"], json!(agent.to_string()));
    assert_eq!(event["user"], json!(user_id(&app, "paula").to_string()));
}

#[laravel::test]
async fn ac_atok_10_only_the_owner_or_tokens_manage_all_revokes_a_token() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = content_agent(&app);

    let by_eddie = app
        .as_user("eddie")
        .dispatch(RevokeToken { token: agent })
        .await
        .expect_err("eddie neither owns it nor holds tokens.manage_all");
    let still_there = authenticate(&app, FIXTURE_AGENT_TOKEN).await;
    let by_ada = app
        .as_user("ada")
        .dispatch(RevokeToken { token: agent })
        .await
        .expect("ada holds tokens.manage_all");

    assert_eq!(
        denied(&by_eddie),
        (Some("tokens.manage_all".to_owned()), None, None)
    );
    assert_eq!(still_there.expect("eddie revoked nothing").token, agent);
    assert_eq!(by_ada.token, agent);
    assert_unauthenticated(authenticate(&app, FIXTURE_AGENT_TOKEN).await);
    assert_eq!(audit_count(&app).await, 11);
}

#[laravel::test]
async fn ac_atok_15_a_token_may_not_mint_revoke_manage_users_or_read_user_data() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let bot = cleanup_bot(&app).await;
    let ada = user_id(&app, "ada");
    let invite = InviteUser {
        name: "Mallory".to_owned(),
        email: "mallory@oxleaf.test".to_owned(),
        admin_language: oxleaf::auth::AdminLanguage::En,
        assignments: vec![AssignmentInput {
            role: "viewer".to_owned(),
            scope: Scope::SiteGroup("demo".to_owned()),
            panels: PanelLimit::All,
        }],
    };

    for principal in [
        Principal::mcp(bot.token, ada),
        Principal::cli_token(bot.token, ada),
    ] {
        let token = app.as_principal(principal);
        let errors = [
            token
                .dispatch(create("Second bot", json!({ "demo-en": ["view"] })))
                .await
                .expect_err("CreateToken"),
            token
                .dispatch(RevokeToken { token: bot.token })
                .await
                .expect_err("RevokeToken on itself"),
            token
                .dispatch(invite.clone())
                .await
                .expect_err("InviteUser"),
            token
                .dispatch(UpdateAccount {
                    name: Some("Bot".to_owned()),
                    ..UpdateAccount::default()
                })
                .await
                .expect_err("UpdateAccount"),
            token
                .read_json("audit_list", json!({}))
                .await
                .expect_err("audit_list"),
            token
                .read_json("user_list", json!({}))
                .await
                .expect_err("user_list"),
            token
                .read_json("token_list", json!({}))
                .await
                .expect_err("token_list"),
        ];
        for error in &errors {
            assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
        }
        // The token itself is valid: a read it may run succeeds.
        token
            .read_json("schema_describe", json!({}))
            .await
            .expect("the token reads the schema description");
    }
    // Nothing changed: the bot is still there, and only its creation was audited.
    assert_eq!(
        authenticate(&app, &bot.secret)
            .await
            .expect("the bot still authenticates")
            .token,
        bot.token
    );
    assert_eq!(audit_count(&app).await, 11);
    assert!(app.mailbox().is_empty(), "{:?}", app.mailbox());
}

#[laravel::test]
async fn ac_atok_21_the_system_actor_creates_no_token() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_system()
        .dispatch(create("Orphan", json!({ "demo-en": ["view"] })))
        .await
        .expect_err("the actor must be a user");

    assert_eq!(denied(&error), (None, None, None));
    assert_eq!(app.database().count("oxleaf_tokens").await, 1);
    assert_eq!(audit_count(&app).await, 10);
}

#[laravel::test]
async fn ac_atok_06_the_fixture_token_authenticates_as_paulas_content_agent() {
    let app = TestApp::fixture(Fixture::Ux).await;
    assert_eq!(
        item(&paulas_tokens(&app).await, "Content agent")["last_used_at"],
        "2026-11-27T07:15:00Z"
    );

    let identity = authenticate(&app, FIXTURE_AGENT_TOKEN)
        .await
        .expect("the fixture token authenticates");

    assert_eq!(
        identity,
        TokenIdentity {
            token: content_agent(&app),
            owner: user_id(&app, "paula"),
            name: "Content agent".to_owned(),
            owner_name: "Paula Publisher".to_owned(),
            scopes: scopes(json!({ "demo-en": ["view", "edit"], "demo-nl": ["view", "edit"] })),
        }
    );
    assert_eq!(
        item(&paulas_tokens(&app).await, "Content agent")["last_used_at"],
        "2026-12-01T12:00:00Z"
    );
}

#[laravel::test]
async fn ac_atok_07_an_unknown_secret_and_one_without_the_prefix_do_not_authenticate() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let unknown = random_secret();
    assert_eq!(unknown.len(), FIXTURE_AGENT_TOKEN.len());
    let without_prefix = FIXTURE_AGENT_TOKEN
        .strip_prefix("oxl_")
        .expect("the fixture token starts with oxl_");

    let first = assert_unauthenticated(authenticate(&app, &unknown).await);
    let second = assert_unauthenticated(authenticate(&app, without_prefix).await);

    // The message never says which.
    assert_eq!(first.to_json(), second.to_json());
    assert_eq!(first.data, ErrorData::None);
    // Neither attempt counts as a use of the content agent.
    assert_eq!(
        stored_last_used(&app, content_agent(&app)).await,
        "2026-11-27T07:15:00.000Z"
    );
}

#[laravel::test]
async fn ac_atok_08_a_token_stops_authenticating_at_its_expiry() {
    let app = TestApp::fixture(Fixture::Ux).await;

    app.clock().set(at("2026-12-26T11:59:59Z"));
    let before = authenticate(&app, FIXTURE_AGENT_TOKEN).await;
    app.clock().set(at("2026-12-26T12:00:00Z"));
    let at_expiry = authenticate(&app, FIXTURE_AGENT_TOKEN).await;

    assert_eq!(
        before.expect("one second before its expiry").token,
        content_agent(&app)
    );
    assert_unauthenticated(at_expiry);
    // The refused attempt is no use.
    assert_eq!(
        stored_last_used(&app, content_agent(&app)).await,
        "2026-12-26T11:59:59.000Z"
    );
}

#[laravel::test]
async fn ac_atok_11_another_users_tokens_need_tokens_manage_all() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = json!({ "user": user_id(&app, "paula").to_string() });

    let by_ada = token_list(&app, "ada", paula.clone())
        .await
        .expect("ada holds tokens.manage_all");
    let by_eddie = token_list(&app, "eddie", paula)
        .await
        .expect_err("eddie does not hold tokens.manage_all");

    let names: Vec<Value> = items(&by_ada)
        .iter()
        .map(|item| item["name"].clone())
        .collect();
    assert_eq!(names, [json!("Content agent")]);
    assert_eq!(by_eddie.kind, ErrorKind::PermissionDenied, "{by_eddie}");
    assert_eq!(
        by_eddie.data,
        ErrorData::PermissionDenied {
            permission: Some("tokens.manage_all".to_owned()),
            site: None,
            reason: None,
        }
    );
}

#[laravel::test]
async fn ac_atok_14_the_expiry_state_and_days_left_follow_the_clock() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut seen = Vec::new();

    for now in [
        "2026-12-18T12:00:00Z",
        "2026-12-19T12:00:00Z",
        "2026-12-20T12:00:00Z",
        "2026-12-26T11:59:59Z",
        "2026-12-26T12:00:00Z",
    ] {
        app.clock().set(at(now));
        seen.push(item(&paulas_tokens(&app).await, "Content agent")["expiry"].clone());
    }

    assert_eq!(
        seen,
        [
            json!({ "state": "ok", "days_left": 8 }),
            json!({ "state": "soon", "days_left": 7 }),
            json!({ "state": "soon", "days_left": 6 }),
            json!({ "state": "soon", "days_left": 0 }),
            json!({ "state": "expired", "days_left": 0 }),
        ]
    );
    // An expired token stays listed.
    assert_eq!(items(&paulas_tokens(&app).await).len(), 1);
}

#[laravel::test]
async fn ac_atok_18_last_used_at_is_stored_at_most_once_a_minute() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let agent = content_agent(&app);

    authenticate(&app, FIXTURE_AGENT_TOKEN)
        .await
        .expect("at FIXTURE_NOW");
    let after_first = stored_last_used(&app, agent).await;
    app.clock().set(at("2026-12-01T12:00:30Z"));
    authenticate(&app, FIXTURE_AGENT_TOKEN)
        .await
        .expect("30 seconds later");
    let after_second = stored_last_used(&app, agent).await;
    app.clock().set(at("2026-12-01T12:01:01Z"));
    authenticate(&app, FIXTURE_AGENT_TOKEN)
        .await
        .expect("61 seconds after the first");
    let after_third = stored_last_used(&app, agent).await;

    assert_eq!(after_first, "2026-12-01T12:00:00.000Z");
    assert_eq!(after_second, "2026-12-01T12:00:00.000Z");
    assert_eq!(after_third, "2026-12-01T12:01:01.000Z");
    // Authentication is no action: no audit entry, no event, no write-log entry.
    assert_eq!(audit_count(&app).await, 10);
    assert!(app.events().is_empty(), "{:?}", app.events());
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

/// A token of `paula` to provision on the UX fixture, valid for 30 days.
fn paulas(name: &str, secret: Option<&str>, value: Value) -> ProvisionToken {
    ProvisionToken {
        id: None,
        owner: UserId::from_uuid(fixture_id("user.paula")).expect("never nil"),
        name: name.to_owned(),
        secret: secret.map(str::to_owned),
        scopes: scopes(value),
        expires_at: at("2026-12-31T12:00:00Z"),
        last_used_at: None,
    }
}

/// Provisions a token in a transaction of its own, committed only when it succeeds.
#[allow(
    clippy::result_large_err,
    reason = "it hands on provision's result, whose error is oxleaf::Error"
)]
async fn provision(app: &TestApp, input: ProvisionToken) -> Result<TokenId, Error> {
    let mut tx = app.storage().begin().await.expect("a transaction");
    let result = provision::token(&mut tx, input).await;
    match &result {
        Ok(_) => tx.commit().await.expect("the commit"),
        Err(_) => tx.rollback().await.expect("the rollback"),
    }
    result
}

/// The (path, key, args) of each problem of a `ValidationFailed` error.
fn problems(error: &Error) -> Vec<(String, String, Value)> {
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

/// The pointer and code of the one issue of an `InvalidInput` error.
fn issue(error: &Error) -> (String, String) {
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    let ErrorData::InvalidInput { issues } = &error.data else {
        panic!("no issues: {error:?}");
    };
    assert_eq!(issues.len(), 1, "{issues:?}");
    (issues[0].pointer.clone(), issues[0].code.clone())
}

#[laravel::test]
async fn provision_stores_a_token_by_its_hash_with_view_added_and_no_audit_entry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let secret = random_secret();
    app.clock().set(at("2026-12-02T08:30:00Z"));

    let id = provision(
        &app,
        paulas(
            "  Publisher bot  ",
            Some(&secret),
            json!({ "demo-en": ["publish", "edit"], "demo-nl": [] }),
        ),
    )
    .await
    .expect("provisioned");

    let rows = app
        .database()
        .query(
            "SELECT user_id, name, secret_hash, created_at, expires_at, last_used_at \
             FROM oxleaf_tokens WHERE id = $1",
            &[json!(id.to_string())],
        )
        .await;
    assert_eq!(
        rows.into_iter().map(Value::Object).collect::<Vec<_>>(),
        [json!({
            "user_id": fixture_id("user.paula").to_string(),
            "name": "Publisher bot",
            "secret_hash": sha256_hex(&secret),
            "created_at": "2026-12-02T08:30:00.000Z",
            "expires_at": "2026-12-31T12:00:00.000Z",
            "last_used_at": null,
        })]
    );
    let item = item(&paulas_tokens(&app).await, "Publisher bot");
    assert_eq!(
        item["scopes"],
        json!({ "demo-en": ["view", "edit", "publish"] })
    );
    let identity = authenticate(&app, &secret).await.expect("it authenticates");
    assert_eq!(identity.token, id);
    assert_eq!(audit_count(&app).await, 10);
    assert!(app.events().is_empty(), "{:?}", app.events());
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());

    // Without a fixed secret the token gets a random one that nobody learns.
    let unknown = provision(&app, paulas("Random", None, json!({ "demo-en": ["view"] })))
        .await
        .expect("provisioned");
    let hashes = app
        .database()
        .query(
            "SELECT secret_hash FROM oxleaf_tokens WHERE id = $1",
            &[json!(unknown.to_string())],
        )
        .await;
    let hash = hashes[0]["secret_hash"].as_str().expect("a hash");
    assert_eq!(hash.len(), 64);
    assert!(
        hash.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
}

#[laravel::test]
async fn provision_checks_the_form_rules_and_stores_nothing_when_one_fails() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let view = json!({ "demo-en": ["view"] });

    let blank = provision(&app, paulas("   ", None, view.clone())).await;
    let long = provision(&app, paulas(&"x".repeat(81), None, view.clone())).await;
    let taken = provision(&app, paulas(" Content agent ", None, view.clone())).await;
    let empty = provision(&app, paulas("Empty", None, json!({ "demo-en": [] }))).await;
    let both = provision(&app, paulas("", None, json!({}))).await;
    let site = provision(
        &app,
        paulas("Site", None, json!({ "no-such-site": ["view"] })),
    )
    .await;
    let action = provision(
        &app,
        paulas("Action", None, json!({ "demo-en": ["view", "translate"] })),
    )
    .await;
    let secret = provision(&app, paulas("Secret", Some("oxl_short"), view.clone())).await;
    let mut nobody = paulas("Nobody", None, view.clone());
    nobody.owner = UserId::new();
    let owner = provision(&app, nobody).await;

    let required = (
        "name".to_owned(),
        "validation.required".to_owned(),
        json!({}),
    );
    assert_eq!(
        problems(&blank.expect_err("a blank name")),
        std::slice::from_ref(&required)
    );
    assert_eq!(
        problems(&long.expect_err("81 characters")),
        [(
            "name".to_owned(),
            "validation.maxLength".to_owned(),
            json!({ "max": 80 })
        )]
    );
    assert_eq!(
        problems(&taken.expect_err("paula has a token of that name")),
        [("name".to_owned(), "tokens.nameTaken".to_owned(), json!({}))]
    );
    let scope_required = (
        "scopes".to_owned(),
        "tokens.scopeRequired".to_owned(),
        json!({}),
    );
    assert_eq!(
        problems(&empty.expect_err("no action")),
        std::slice::from_ref(&scope_required)
    );
    assert_eq!(
        problems(&both.expect_err("no name and no scope")),
        [required, scope_required]
    );
    assert_eq!(
        issue(&site.expect_err("an unknown site")),
        ("/scopes/no-such-site".to_owned(), "enum".to_owned())
    );
    assert_eq!(
        issue(&action.expect_err("a token never holds translate")),
        ("/scopes/demo-en/1".to_owned(), "enum".to_owned())
    );
    assert_eq!(
        issue(&secret.expect_err("a secret of the wrong form")),
        ("/secret".to_owned(), "format".to_owned())
    );
    let owner = owner.expect_err("an unknown owner");
    assert_eq!(owner.kind, ErrorKind::NotFound, "{owner}");
    assert_eq!(owner.to_json()["error"]["resource"], "user");
    assert_eq!(app.database().count("oxleaf_tokens").await, 1);
}

#[laravel::test]
async fn token_list_is_newest_first_with_the_insertion_order_as_tiebreak() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // The clock stands still: three tokens share one creation time.
    for name in ["First", "Second", "Third"] {
        provision(&app, paulas(name, None, json!({ "demo-en": ["view"] })))
            .await
            .expect("provisioned");
    }

    let names: Vec<Value> = items(&paulas_tokens(&app).await)
        .iter()
        .map(|item| item["name"].clone())
        .collect();

    assert_eq!(
        names,
        [
            json!("Third"),
            json!("Second"),
            json!("First"),
            json!("Content agent")
        ]
    );
}

#[laravel::test]
async fn token_list_shows_the_members_of_13_5_and_never_a_secret() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let list = paulas_tokens(&app).await;

    assert_eq!(
        list,
        json!({ "items": [{
            "id": content_agent(&app).to_string(),
            "name": "Content agent",
            "owner": { "user": user_id(&app, "paula").to_string(), "name": "Paula Publisher" },
            "scopes": { "demo-en": ["view", "edit"], "demo-nl": ["view", "edit"] },
            "created_at": "2026-11-26T12:00:00Z",
            "expires_at": "2026-12-26T12:00:00Z",
            "last_used_at": "2026-11-27T07:15:00Z",
            "expiry": { "state": "ok", "days_left": 25 },
            "scopes_exceeded": false,
        }] })
    );
    let text = list.to_string();
    assert!(!text.contains(FIXTURE_AGENT_TOKEN), "{text}");
    assert!(!text.contains(&sha256_hex(FIXTURE_AGENT_TOKEN)), "{text}");
    // eddie has no tokens; his own list is empty.
    let eddie = token_list(&app, "eddie", json!({})).await.expect("his own");
    assert_eq!(eddie, json!({ "items": [] }));
    let own = token_list(
        &app,
        "eddie",
        json!({ "user": user_id(&app, "eddie").to_string() }),
    )
    .await
    .expect("naming himself needs nothing more");
    assert_eq!(own, json!({ "items": [] }));
}

#[laravel::test]
async fn token_list_refuses_the_system_actor_and_answers_not_found_for_an_unknown_user() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let unknown = UserId::new();

    let system = app
        .as_system()
        .read_json("token_list", json!({}))
        .await
        .expect_err("the actor must be a user");
    let missing = token_list(&app, "ada", json!({ "user": unknown.to_string() }))
        .await
        .expect_err("no such user");
    let checked_first = token_list(&app, "eddie", json!({ "user": unknown.to_string() }))
        .await
        .expect_err("the capability comes before the lookup");

    assert_eq!(system.kind, ErrorKind::PermissionDenied, "{system}");
    assert_eq!(missing.kind, ErrorKind::NotFound, "{missing}");
    assert_eq!(missing.to_json()["error"]["resource"], "user");
    assert_eq!(
        checked_first.kind,
        ErrorKind::PermissionDenied,
        "{checked_first}"
    );
}

#[laravel::test]
async fn scopes_exceeded_follows_what_the_owner_holds_now_panel_limits_included() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nora = UserId::from_uuid(fixture_id("user.nora")).expect("never nil");
    for (name, value) in [
        ("Within", json!({ "demo-en": ["view", "edit"] })),
        ("Publish", json!({ "demo-en": ["view", "publish"] })),
        ("Elsewhere", json!({ "brand-b-en": ["view"] })),
    ] {
        provision(
            &app,
            ProvisionToken {
                owner: nora,
                ..paulas(name, None, value)
            },
        )
        .await
        .expect("provisioning checks no permission");
    }

    let list = token_list(&app, "nora", json!({})).await.expect("her own");

    // nora is Editor on Oxleaf Demo limited to the News panel: the limit counts as holding.
    assert_eq!(item(&list, "Within")["scopes_exceeded"], false);
    assert_eq!(item(&list, "Publish")["scopes_exceeded"], true);
    assert_eq!(item(&list, "Elsewhere")["scopes_exceeded"], true);
}

#[laravel::test]
async fn a_seeded_token_names_the_stamps_of_its_writes_from_the_token_store() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let secret = random_secret();
    let mut seed = app.seed();
    seed.token(
        "token.helper",
        "user.eddie",
        "Helper bot",
        &secret,
        json!({ "demo-en": ["view", "edit"] }),
        "2027-01-01T00:00:00Z",
        None,
    )
    .await;
    seed.save(
        "leaf.contact",
        "demo-en",
        json!({ "title": "Contact us" }),
        oxleaf::testing::seed::By::Token("token.helper"),
    )
    .await;
    drop(seed);

    let revisions = app
        .storage()
        .revisions(
            oxleaf::id::LeafId::from_uuid(app.id("leaf.contact")).expect("never nil"),
            "demo-en",
        )
        .await
        .expect("revisions");
    let newest = &revisions[0];
    assert_eq!(
        newest.actor,
        oxleaf::storage::StampActor::Token(
            TokenId::from_uuid(app.id("token.helper")).expect("never nil")
        )
    );
    assert_eq!(newest.actor_names.name.as_deref(), Some("Eddie Editor"));
    assert_eq!(newest.actor_names.token_name.as_deref(), Some("Helper bot"));
    assert_eq!(
        newest.actor_names.user,
        Some(UserId::from_uuid(fixture_id("user.eddie")).expect("never nil"))
    );
    assert_eq!(
        authenticate(&app, &secret)
            .await
            .expect("it authenticates")
            .owner,
        UserId::from_uuid(fixture_id("user.eddie")).expect("never nil")
    );
}

#[laravel::test]
async fn as_token_acts_as_a_seeded_token_through_mcp_or_the_cli() {
    let app = action_lab::app().await;
    let token = TokenId::from_uuid(fixture_id("lab.token")).expect("never nil");
    let owner = UserId::from_uuid(fixture_id("user.lab")).expect("never nil");

    let mcp = app.as_token("lab.token");
    let cli = app.as_token("lab.token").source(Source::Cli);

    assert_eq!(*mcp.principal().actor(), Actor::Token { token, owner });
    assert_eq!(mcp.principal().source(), Source::Mcp);
    assert_eq!(*cli.principal().actor(), Actor::Token { token, owner });
    assert_eq!(cli.principal().source(), Source::Cli);
    let identity = authenticate(&app, LAB_TOKEN)
        .await
        .expect("LAB_TOKEN authenticates");
    assert_eq!(
        identity,
        TokenIdentity {
            token,
            owner,
            name: "Lab token".to_owned(),
            owner_name: "Lab Editor".to_owned(),
            scopes: scopes(json!({ "lab-en": ["view", "edit"] })),
        }
    );
    let unknown = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let _ = app.as_token("token.nobody");
    }))
    .expect_err("an unknown token panics");
    let message = unknown
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert_eq!(message, "unknown token: token.nobody");
}

fn leaf(app: &TestApp, name: &str) -> LeafId {
    LeafId::from_uuid(app.id(name)).expect("never nil")
}

/// The principal of a token through MCP.
fn mcp(created: &TokenCreated, owner: UserId) -> Principal {
    Principal::mcp(created.token, owner)
}

/// Whether a `Result` of `Access` allows.
fn allowed<T>(result: Result<T, Error>) -> bool {
    result.is_ok()
}

#[laravel::test]
async fn a_token_holds_the_leaf_actions_its_scopes_and_its_owner_both_allow() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = app.resolve::<Access>();
    let hello = leaf(&app, "leaf.helloOxleaf");
    let about = leaf(&app, "leaf.about");
    let eddie = user_id(&app, "eddie");
    let nora = user_id(&app, "nora");
    let translator = app
        .as_user("eddie")
        .dispatch(create("Translator bot", json!({ "demo-nl": ["edit"] })))
        .await
        .expect("the token of AC-ATOK-01");
    let news = app
        .as_user("nora")
        .dispatch(create("News bot", json!({ "demo-en": ["view", "edit"] })))
        .await
        .expect("the token of AC-ATOK-17");
    let cleanup = cleanup_bot(&app).await;
    let translator = mcp(&translator, eddie);
    let news = mcp(&news, nora);
    let cleanup = mcp(&cleanup, user_id(&app, "ada"));

    // The scope decides per site; the owner's role per action.
    let leaf_answers = [
        access
            .leaf(&translator, LeafAction::Edit, hello, "demo-nl")
            .await,
        access
            .leaf(&translator, LeafAction::View, hello, "demo-nl")
            .await,
        access
            .leaf(&translator, LeafAction::Edit, hello, "demo-en")
            .await,
        access
            .leaf(&translator, LeafAction::View, hello, "demo-en")
            .await,
        access
            .leaf(&translator, LeafAction::Publish, hello, "demo-nl")
            .await,
    ];
    assert_eq!(leaf_answers.map(allowed), [true, true, false, false, false]);
    assert_eq!(
        access
            .leaf(&translator, LeafAction::Edit, hello, "demo-en")
            .await
            .expect_err("no scope on demo-en")
            .to_json()["error"]["site"],
        "demo-en"
    );
    // The owner's panel limit applies: nora edits News only.
    assert!(allowed(
        access.leaf(&news, LeafAction::Edit, hello, "demo-en").await
    ));
    assert!(!allowed(
        access.leaf(&news, LeafAction::Edit, about, "demo-en").await
    ));
    assert!(!allowed(
        access.leaf(&news, LeafAction::View, about, "demo-en").await
    ));
    // Every scope of an administrator: never translate or move.
    assert!(allowed(
        access
            .leaf(&cleanup, LeafAction::Delete, about, "demo-en")
            .await
    ));
    assert!(allowed(
        access.update(&cleanup, about, "demo-en", true).await
    ));
    assert!(!allowed(
        access
            .leaf(&cleanup, LeafAction::Translate, about, "demo-nl")
            .await
    ));
    assert!(!allowed(
        access
            .leaf(&cleanup, LeafAction::Move, about, "demo-en")
            .await
    ));
    assert!(!allowed(access.subtree_move(&cleanup, about, None).await));
    assert!(allowed(
        access
            .subtree_delete(&cleanup, leaf(&app, "leaf.generated05"))
            .await
    ));
    assert!(allowed(
        access
            .leaf_at(
                &cleanup,
                LeafAction::Edit,
                Some(leaf(&app, "leaf.news")),
                "article",
                "demo-nl"
            )
            .await
    ));
    assert!(!allowed(
        access
            .leaf_at(
                &news,
                LeafAction::Edit,
                Some(leaf(&app, "leaf.home")),
                "page",
                "demo-en"
            )
            .await
    ));
    // What list reads return and reference access.
    assert_eq!(
        access.view_filter(&news, "demo-en").await,
        ViewFilter::Panels(vec!["news".to_owned()])
    );
    assert_eq!(
        access.view_filter(&news, "demo-nl").await,
        ViewFilter::Nothing
    );
    assert_eq!(
        access.view_filter(&translator, "demo-nl").await,
        ViewFilter::All
    );
    assert!(access.can_reference(&news, "demo").await);
    assert!(!access.can_reference(&news, "brand-b").await);
    assert!(access.can_reference(&cleanup, "brand-b").await);
}

#[laravel::test]
async fn a_token_holds_the_capabilities_its_scopes_justify_and_never_the_others() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = app.resolve::<Access>();
    let ada = user_id(&app, "ada");
    let mut answers = Vec::new();

    for (name, value) in [
        ("View", json!({ "demo-en": ["view"] })),
        ("Edit", json!({ "demo-en": ["view", "edit"] })),
        (
            "All",
            json!({ "demo-en": ["view", "edit", "publish", "delete"] }),
        ),
    ] {
        let created = app
            .as_user("ada")
            .dispatch(create(name, value))
            .await
            .expect("ada holds every scope");
        let token = mcp(&created, ada);
        answers.push([
            allowed(
                access
                    .capability(&token, Capability::AssetsView, None)
                    .await,
            ),
            allowed(
                access
                    .capability(&token, Capability::AssetsUpload, None)
                    .await,
            ),
            allowed(
                access
                    .capability(&token, Capability::AssetsDelete, None)
                    .await,
            ),
            allowed(
                access
                    .capability(&token, Capability::RedirectsManage, Some("demo-en"))
                    .await,
            ),
            allowed(
                access
                    .capability(&token, Capability::RedirectsManage, Some("demo-nl"))
                    .await,
            ),
            allowed(
                access
                    .capability(&token, Capability::TrashEmpty, None)
                    .await,
            ),
        ]);
        for never in [
            Capability::UsersManage,
            Capability::AuditView,
            Capability::TokensManageAll,
        ] {
            assert!(
                !allowed(access.capability(&token, never, None).await),
                "{never:?}"
            );
        }
        assert!(!allowed(
            access
                .assignable(
                    &token,
                    &AssignmentInput {
                        role: "viewer".to_owned(),
                        scope: Scope::Site("demo-en".to_owned()),
                        panels: PanelLimit::All,
                    },
                )
                .await
        ));
    }

    assert_eq!(
        answers,
        [
            [true, false, false, false, false, false],
            [true, true, false, false, false, false],
            [true, true, true, true, false, false],
        ]
    );
}

#[laravel::test]
async fn a_tokens_summary_and_alt_text_follow_its_scopes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = app.resolve::<Access>();
    let translator = app
        .as_user("eddie")
        .dispatch(create("Translator bot", json!({ "demo-nl": ["edit"] })))
        .await
        .expect("eddie holds edit on demo-nl");
    let token = mcp(&translator, user_id(&app, "eddie"));

    let summary = access.summary(&token).await;

    let sites: Vec<(&str, &[LeafAction], &[Capability])> = summary
        .sites
        .iter()
        .map(|site| {
            (
                site.site.as_str(),
                site.leaf_actions.as_slice(),
                site.capabilities.as_slice(),
            )
        })
        .collect();
    assert_eq!(
        sites,
        [(
            "demo-nl",
            &[LeafAction::View, LeafAction::Edit][..],
            &[Capability::RedirectsView][..]
        )]
    );
    assert_eq!(summary.sites[0].panels.len(), 5);
    assert_eq!(
        summary.capabilities,
        [
            Capability::AssetsView,
            Capability::AssetsUpload,
            Capability::AssetsEdit
        ]
    );
    assert!(allowed(access.alt_text(&token, "demo-nl").await));
    assert_eq!(
        access
            .alt_text(&token, "demo-en")
            .await
            .expect_err("no scope on demo-en")
            .to_json()["error"]["permission"],
        "edit"
    );
    // The owner holds more: demo-en and `assets.view` without the token's scopes.
    let owner = access
        .summary(&Principal::admin(user_id(&app, "eddie")))
        .await;
    assert_eq!(owner.sites.len(), 2);
}

#[laravel::test]
async fn a_token_follows_its_owner_at_every_call_and_holds_nothing_once_expired_or_revoked() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = app.resolve::<Access>();
    let agent = app.as_token("token.contentAgent");
    let principal = agent.principal().clone();
    let hello = leaf(&app, "leaf.helloOxleaf");
    assert!(allowed(
        access
            .leaf(&principal, LeafAction::Edit, hello, "demo-en")
            .await
    ));

    // `ada` narrows paula to Viewer on demo: the token loses edit at once, keeps view.
    let paula = app
        .as_user("ada")
        .read_json(
            "user_get",
            json!({ "user": user_id(&app, "paula").to_string() }),
        )
        .await
        .expect("ada reads paula");
    app.as_user("ada")
        .dispatch_json(
            "user_update",
            json!({
                "user": user_id(&app, "paula").to_string(),
                "base_version": paula["version"],
                "assignments": [{ "role": "viewer", "scope": { "site_group": "demo" }, "panels": "all" }],
            }),
        )
        .await
        .expect("ada narrows paula");
    assert!(!allowed(
        access
            .leaf(&principal, LeafAction::Edit, hello, "demo-en")
            .await
    ));
    assert!(allowed(
        access
            .leaf(&principal, LeafAction::View, hello, "demo-en")
            .await
    ));
    assert_eq!(
        item(&paulas_tokens(&app).await, "Content agent")["scopes_exceeded"],
        true
    );
    agent
        .read_json("schema_describe", json!({}))
        .await
        .expect("the token is still valid");

    // At its expiry the token holds nothing and is not authenticated.
    app.clock().set(at("2026-12-26T12:00:00Z"));
    assert!(!allowed(
        access
            .leaf(&principal, LeafAction::View, hello, "demo-en")
            .await
    ));
    assert_eq!(access.summary(&principal).await.sites, Vec::new());
    assert_unauthenticated(agent.read_json("schema_describe", json!({})).await);
    app.clock().set(at("2026-12-01T12:00:00Z"));

    // Once revoked, likewise.
    app.as_user("paula")
        .dispatch(RevokeToken {
            token: content_agent(&app),
        })
        .await
        .expect("paula revokes it");
    assert!(!allowed(
        access
            .leaf(&principal, LeafAction::View, hello, "demo-en")
            .await
    ));
    assert_unauthenticated(agent.read_json("schema_describe", json!({})).await);
    assert_unauthenticated(
        agent
            .dispatch(create("After", json!({ "demo-en": ["view"] })))
            .await,
    );
}

#[laravel::test]
async fn create_token_checks_input_permission_and_form_in_the_order_of_actions_4_4() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = app.as_user("eddie");

    // An unknown site, and an action a token never holds, are InvalidInput before the subset.
    let site = eddie
        .dispatch_json(
            "token_create",
            json!({ "name": "", "scopes": { "no-such-site": ["view"], "demo-en": ["publish"] } }),
        )
        .await
        .expect_err("an unknown site");
    let translate = eddie
        .dispatch(create("", json!({ "demo-en": ["translate"] })))
        .await
        .expect_err("translate is no scope");
    let unknown_action = eddie
        .dispatch_json(
            "token_create",
            json!({ "name": "x", "scopes": { "demo-en": ["fly"] } }),
        )
        .await
        .expect_err("not a leaf action");
    // The subset check before the form rules.
    let subset = eddie
        .dispatch(create("", json!({ "demo-en": ["publish"] })))
        .await
        .expect_err("eddie does not hold publish");
    // A typed lifetime outside the four is refused too.
    let typed = eddie
        .dispatch(CreateToken {
            expires_in_days: Some(60),
            ..create("t60", json!({ "demo-en": ["view"] }))
        })
        .await
        .expect_err("60 days");
    // A name over 80 characters.
    let long = eddie
        .dispatch(create(&"x".repeat(81), json!({ "demo-en": ["view"] })))
        .await
        .expect_err("81 characters");
    // A token of nora with only her panel-limited assignment: it counts as holding.
    let nora = app
        .as_user("nora")
        .dispatch_json(
            "token_create",
            json!({ "name": " News bot ", "expires_in_days": 7, "scopes": { "demo-nl": ["view", "edit"] } }),
        )
        .await
        .expect("a panel-limited assignment counts");

    assert_eq!(
        issue(&site),
        ("/scopes/no-such-site".to_owned(), "enum".to_owned())
    );
    assert_eq!(
        issue(&translate),
        ("/scopes/demo-en/0".to_owned(), "enum".to_owned())
    );
    assert_eq!(first_issue_code(&unknown_action), "enum");
    assert_eq!(
        denied(&subset),
        (Some("publish".to_owned()), Some("demo-en".to_owned()), None)
    );
    assert_eq!(
        issue(&typed),
        ("/expires_in_days".to_owned(), "enum".to_owned())
    );
    assert_eq!(
        problems(&long),
        [(
            "name".to_owned(),
            "validation.maxLength".to_owned(),
            json!({ "max": 80 })
        )]
    );
    assert_eq!(nora["name"], "News bot");
    assert_eq!(nora["expires_at"], "2026-12-08T12:00:00Z");
    assert_eq!(nora["created_at"], "2026-12-01T12:00:00Z");
    assert_eq!(audit_count(&app).await, 11);
    let entry = newest_audit(&app).await;
    assert_eq!(
        entry.details,
        json!({ "scopes": { "demo-nl": ["view", "edit"] }, "expires_at": "2026-12-08T12:00:00Z" })
    );
    assert_eq!(entry.site, None);
    assert_eq!(entry.source, Source::Admin);
}

#[laravel::test]
async fn revoke_token_answers_not_found_before_permission_and_refuses_the_system_actor() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let unknown = TokenId::new();

    let missing = app
        .as_user("eddie")
        .dispatch(RevokeToken { token: unknown })
        .await
        .expect_err("no such token");
    let system = app
        .as_system()
        .dispatch(RevokeToken {
            token: content_agent(&app),
        })
        .await
        .expect_err("the actor must be a user");

    assert_eq!(missing.kind, ErrorKind::NotFound, "{missing}");
    assert_eq!(missing.to_json()["error"]["resource"], "token");
    assert_eq!(missing.to_json()["error"]["id"], json!(unknown.to_string()));
    assert_eq!(denied(&system), (None, None, None));
    assert_eq!(app.database().count("oxleaf_tokens").await, 1);
}

/// The code of the first issue of an `InvalidInput` error.
fn first_issue_code(error: &Error) -> String {
    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    let ErrorData::InvalidInput { issues } = &error.data else {
        panic!("no issues: {error:?}");
    };
    issues[0].code.clone()
}

/// The lowercase hex SHA-256 of a text: how a secret is stored.
fn sha256_hex(text: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The working-draft version of a leaf on a site, as a principal reads it with `leaf_get`.
async fn version_as(app: &TestApp, principal: Principal, name: &str, site: &str) -> Value {
    app.as_principal(principal)
        .read_json(
            "leaf_get",
            json!({ "leaf": app.id(name).to_string(), "site": site }),
        )
        .await
        .unwrap_or_else(|error| panic!("{name} on {site}: {error}"))["version"]
        .clone()
}

/// `UpdateLeaf` of a leaf on a site with `fields` as a principal, based on `version`.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn update_as(
    app: &TestApp,
    principal: Principal,
    name: &str,
    site: &str,
    version: Value,
    fields: Value,
) -> Result<Value, Error> {
    app.as_principal(principal)
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": app.id(name).to_string(), "site": site,
                "base_version": version, "fields": fields,
            }),
        )
        .await
}

#[laravel::test]
async fn ac_atok_12_a_token_saves_only_on_its_sites_and_names_itself_on_the_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let eddie = user_id(&app, "eddie");
    let created = app
        .as_user("eddie")
        .dispatch(create("Translator bot", json!({ "demo-nl": ["edit"] })))
        .await
        .expect("eddie creates Translator bot");
    let bot = mcp(&created, eddie);
    let hello = leaf(&app, "leaf.helloOxleaf");
    let en_revisions = app
        .storage()
        .revisions(hello, "demo-en")
        .await
        .expect("revisions")
        .len();
    // The token may not read demo-en, so its version there is read as eddie.
    let en_version = version_as(
        &app,
        user_principal(&app, "eddie"),
        "leaf.helloOxleaf",
        "demo-en",
    )
    .await;

    let on_en = update_as(
        &app,
        bot.clone(),
        "leaf.helloOxleaf",
        "demo-en",
        en_version,
        json!({ "summary": "Bot" }),
    )
    .await;
    let nl_version = version_as(&app, bot.clone(), "leaf.helloOxleaf", "demo-nl").await;
    let on_nl = update_as(
        &app,
        bot,
        "leaf.helloOxleaf",
        "demo-nl",
        nl_version,
        json!({ "summary": "Bot" }),
    )
    .await;

    let denied = on_en.expect_err("the token has no scope on demo-en");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(
        app.storage()
            .revisions(hello, "demo-en")
            .await
            .expect("revisions")
            .len(),
        en_revisions
    );
    let saved = on_nl.expect("the token edits demo-nl");
    let revisions = app
        .storage()
        .revisions(hello, "demo-nl")
        .await
        .expect("revisions");
    let newest = &revisions[0];
    assert_eq!(json!(newest.number), saved["revision"]);
    assert_eq!(
        newest.actor,
        oxleaf::storage::StampActor::Token(created.token)
    );
    assert_eq!(newest.actor_names.user, Some(eddie));
    assert_eq!(newest.actor_names.name.as_deref(), Some("Eddie Editor"));
    assert_eq!(
        newest.actor_names.token_name.as_deref(),
        Some("Translator bot")
    );
}

#[laravel::test]
async fn ac_atok_13_a_token_loses_what_its_owner_loses() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = user_id(&app, "paula");
    let version: oxleaf::storage::Version = serde_json::from_value(
        app.as_user("ada")
            .read_json("user_get", json!({ "user": paula }))
            .await
            .expect("ada reads paula")["version"]
            .clone(),
    )
    .expect("a version");
    app.as_user("ada")
        .dispatch(oxleaf::auth::UpdateUser {
            user: paula,
            base_version: version,
            name: None,
            admin_language: None,
            assignments: Some(vec![AssignmentInput {
                role: "viewer".to_owned(),
                scope: Scope::SiteGroup("demo".to_owned()),
                panels: PanelLimit::All,
            }]),
        })
        .await
        .expect("ada makes paula a viewer");
    let agent = Principal::mcp(content_agent(&app), paula);

    let current = version_as(&app, agent.clone(), "leaf.helloOxleaf", "demo-en").await;
    let write = update_as(
        &app,
        agent.clone(),
        "leaf.helloOxleaf",
        "demo-en",
        current,
        json!({ "summary": "Agent" }),
    )
    .await;
    let read = app
        .as_principal(agent)
        .read_json(
            "leaf_get",
            json!({ "leaf": app.id("leaf.helloOxleaf").to_string(), "site": "demo-en" }),
        )
        .await;

    let denied = write.expect_err("the owner only views");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    read.expect("viewing is still held");
    let list = paulas_tokens(&app).await;
    assert_eq!(
        item(&list, "Content agent")["scopes_exceeded"],
        true,
        "{list:#}"
    );
}

#[laravel::test]
async fn ac_atok_17_a_token_keeps_its_owners_panel_limit() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nora = user_id(&app, "nora");
    let created = app
        .as_user("nora")
        .dispatch(create("News bot", json!({ "demo-en": ["view", "edit"] })))
        .await
        .expect("nora creates a token");
    let bot = mcp(&created, nora);

    let hello_version = version_as(&app, bot.clone(), "leaf.helloOxleaf", "demo-en").await;
    let hello = update_as(
        &app,
        bot.clone(),
        "leaf.helloOxleaf",
        "demo-en",
        hello_version,
        json!({ "title": "Hello from the bot" }),
    )
    .await;
    // The token may not read About us (outside nora's News panel), so its version is read as ada.
    let about_version =
        version_as(&app, user_principal(&app, "ada"), "leaf.about", "demo-en").await;
    let about = update_as(
        &app,
        bot,
        "leaf.about",
        "demo-en",
        about_version,
        json!({ "title": "About the bot" }),
    )
    .await;

    hello.expect("News includes the article");
    let denied = about.expect_err("News does not include About us");
    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
}

/// The admin principal of a user of the UX fixture.
fn user_principal(app: &TestApp, name: &str) -> Principal {
    Principal::admin(user_id(app, name))
}

#[laravel::test]
async fn ac_atok_19_a_read_only_token_reads_its_site_and_is_denied_the_other() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = app
        .as_user("ada")
        .dispatch(create("Read only", json!({ "demo-en": ["view"] })))
        .await
        .expect("ada creates Read only");
    let about = |site: &str| json!({ "leaf": app.id("leaf.about").to_string(), "site": site });

    let on_en = crate::mcp::call_tool(&app, &created.secret, "leaf_get", about("demo-en")).await;
    let on_nl = crate::mcp::call_tool(&app, &created.secret, "leaf_get", about("demo-nl")).await;

    assert_eq!(
        crate::mcp::result(&on_en)["isError"],
        false,
        "{:#}",
        on_en.message
    );
    let document = crate::mcp::structured(&on_en);
    assert_eq!(document["leaf"], app.id("leaf.about").to_string());
    assert_eq!(document["site"], "demo-en");
    assert!(document["fields"].is_object(), "{document:#}");
    let error = crate::mcp::tool_error(&on_nl);
    assert_eq!(error["kind"], "permission_denied", "{error:#}");
}

#[laravel::test]
async fn ac_atok_20_a_save_through_the_cli_with_a_token_names_the_token_on_the_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hello = leaf(&app, "leaf.helloOxleaf");
    let token = content_agent(&app);
    // "At the current version": the token reads it, as the command acts.
    let v = version_as(
        &app,
        Principal::cli_token(token, user_id(&app, "paula")),
        "leaf.helloOxleaf",
        "demo-en",
    )
    .await
    .as_u64()
    .expect("a version");
    let before = app
        .storage()
        .revisions(hello, "demo-en")
        .await
        .expect("revisions")
        .len();
    let args = crate::cli::leaf_update_args(
        &app,
        None,
        "leaf.helloOxleaf",
        "demo-en",
        v,
        r#"{"summary":"CLI agent edit"}"#,
    );

    let output = crate::cli::starter(&app, &args, &[("OXLEAF_TOKEN", FIXTURE_AGENT_TOKEN)]).await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let saved = crate::cli::one_json_line(&output.stdout);
    let revisions = app
        .storage()
        .revisions(hello, "demo-en")
        .await
        .expect("revisions");
    assert_eq!(revisions.len(), before + 1);
    let newest = &revisions[0];
    assert_eq!(json!(newest.number), saved["revision"]);
    assert_eq!(newest.source, oxleaf::storage::StampSource::Cli);
    assert_eq!(newest.actor, oxleaf::storage::StampActor::Token(token));
    assert_eq!(
        newest.actor_names.token_name.as_deref(),
        Some("Content agent")
    );
}

#[laravel::test]
async fn ac_atok_22_a_token_carries_an_extension_capability_only_by_its_declared_scope() {
    use crate::schemas::mini_note_ext::{
        self, PAGES_PUBLISH, REPORTS_MANAGE, REPORTS_VIEW, SECRETS,
    };

    let app = mini_note_ext::build().await;
    let access = app.resolve::<Access>();
    let mint = async |owner: &str, name: &str, value: Value| {
        let created = app
            .as_user(owner)
            .dispatch(create(name, value))
            .await
            .unwrap_or_else(|error| panic!("{owner} creates {name}: {error}"));
        mcp(&created, user_id(&app, owner))
    };
    let first = mint("mia", "View", json!({ "g-en": ["view"] })).await;
    let second = mint("mia", "Edit", json!({ "g-en": ["view", "edit"] })).await;
    let pats = mint(
        "pat",
        "Publish",
        json!({ "g-en": ["view", "edit", "publish"] }),
    )
    .await;

    let answers = [
        allowed(access.capability(&first, REPORTS_VIEW.into(), None).await),
        allowed(access.capability(&first, REPORTS_MANAGE.into(), None).await),
        allowed(access.capability(&first, SECRETS.into(), None).await),
        allowed(
            access
                .capability(&second, REPORTS_MANAGE.into(), None)
                .await,
        ),
        allowed(access.capability(&second, SECRETS.into(), None).await),
        allowed(
            access
                .capability(&pats, PAGES_PUBLISH.into(), Some("g-en"))
                .await,
        ),
        allowed(
            access
                .capability(&pats, PAGES_PUBLISH.into(), Some("g-nl"))
                .await,
        ),
    ];

    assert_eq!(answers, [true, false, false, true, false, true, false]);
}

#[laravel::test]
async fn ac_atok_16_a_token_carries_the_capabilities_its_scopes_justify() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let access = app.resolve::<oxleaf::auth::Access>();
    let ada = UserId::from_uuid(app.id("user.ada")).expect("never nil");
    let mut tokens = Vec::new();
    for (name, scopes) in [
        ("View", json!(["view"])),
        ("Edit", json!(["view", "edit"])),
        ("All", json!(["view", "edit", "publish", "delete"])),
    ] {
        let created = app
            .as_user("ada")
            .dispatch_json(
                "token_create",
                json!({ "name": name, "scopes": { "demo-en": scopes } }),
            )
            .await
            .expect("ada creates a token");
        let token: TokenId = created["token"]
            .as_str()
            .expect("a token")
            .parse()
            .expect("a token id");
        tokens.push(Principal::mcp(token, ada));
    }

    let mut answers = Vec::new();
    for token in &tokens {
        let mut row = Vec::new();
        for (capability, site) in [
            (Capability::AssetsView, None),
            (Capability::AssetsUpload, None),
            (Capability::AssetsDelete, None),
            (Capability::RedirectsManage, Some("demo-en")),
            (Capability::RedirectsManage, Some("demo-nl")),
            (Capability::TrashEmpty, None),
        ] {
            row.push(access.capability(token, capability, site).await.is_ok());
        }
        answers.push(row);
    }

    assert_eq!(
        answers,
        [
            [true, false, false, false, false, false],
            [true, true, false, false, false, false],
            [true, true, true, true, false, false],
        ]
    );
}
