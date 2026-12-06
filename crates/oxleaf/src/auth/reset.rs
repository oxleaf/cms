//! Forgotten passwords (docs/spec/editorial-access.md 11.5): `password_forgot` mails a reset
//! link, `password_reset_check` tells the public reset screen whether its token is still good,
//! and `password_reset` sets the new password.
//!
//! None of them is an action (docs/spec/architecture.md 5.4): no write-log entry, and only
//! `password_reset` writes an audit entry (14.1). Like
//! `sign_in`, they get the app's storage from the app context: call them inside a request
//! handler, a console command, a job or `Application::scope`.

use laravel::hash::Password;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::json;

use super::mail::{self, Recipient};
use super::store::{self, TokenRecord, TokenTable};
use super::throttle::{self, Attempt, FORGOT};
use super::{UserStatus, password, secret, session};
use crate::action::{Actor, Error, ErrorData, ErrorKind, Source};
use crate::audit::{AuditCode, AuditLog, AuditTargetDraft, NewAuditEntry, TargetKind};
use crate::id::UserId;
use crate::storage::Tx;

/// A reset token works for 60 minutes after `password_forgot` stored it (11.5).
const RESET_LIFETIME: SignedDuration = SignedDuration::from_mins(60);

/// Mails a password reset link (11.5, 11.8).
///
/// It first counts the request on the limit `forgot:{email}` (3 within 60 minutes), for every
/// email (trimmed, without case), and commits the count at once. For an `active` user with that
/// email, and while the limit allows, it stores a reset token that expires 60 minutes later and
/// hands the reset mail to the mailer, in one transaction. An unknown email, an `invited` or a
/// `deactivated` user, and a request over the limit get no mail and the same answer, so the
/// result never tells whether an address has an account.
///
/// # Errors
///
/// `Unavailable` when the request cannot be counted, or when the mail cannot be handed to the
/// mailer; no reset token is stored then. `Internal` when the database fails.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub async fn password_forgot(email: &str) -> Result<(), Error> {
    let email_key = store::email_key(email);
    let storage = session::storage().await?;
    let now = crate::clock::now();

    let key = throttle::forgot_key(&email_key);
    let reader = &session::runtime().await?.reader;
    if let Attempt::Limited { .. } = throttle::attempt(reader, &key, FORGOT, now).await? {
        return Ok(());
    }

    let mut tx = storage.begin().await?;
    let user = store::find_user_by_email_key(&mut tx, &email_key).await?;
    let Some(user) = user.filter(|user| user.status == UserStatus::Active) else {
        tx.rollback().await?;
        return Ok(());
    };
    let token = secret::Secret::generate()?;
    store::insert_password_reset(
        &mut tx,
        uuid::Uuid::new_v4(),
        user.id,
        &token.hash,
        now,
        now + RESET_LIFETIME,
    )
    .await?;
    if let Err(error) =
        mail::send_password_reset(&mut tx, Recipient::from(&user), &token.token).await
    {
        tx.rollback().await?;
        return Err(error);
    }
    tx.commit().await?;
    Ok(())
}

/// Whether a reset token would be accepted now (11.5): it was stored, is not used, has not
/// expired, and its user is `active`. It changes nothing.
///
/// # Errors
///
/// `Internal` when the database fails.
///
/// # Panics
///
/// As [`password_forgot`].
pub async fn password_reset_check(token: &str) -> Result<bool, Error> {
    if !secret::is_well_formed(token) {
        return Ok(false);
    }
    let storage = session::storage().await?;
    let mut tx = storage.begin().await?;
    let now = tx.shared().clock.now();
    let reset = find(&mut tx, token, false).await?;
    tx.rollback().await?;
    Ok(reset.is_some_and(|reset| reset.status == UserStatus::Active && now < reset.expires_at))
}

/// Sets a new password with a reset token (11.5).
///
/// The password rules come first (path `password`). On success the user's password hash is
/// replaced, every reset token and every session of the user is deleted, the user's sign-in
/// throttle is removed, and an audit entry is written (code `user_updated`, the user as actor and
/// target, source `admin`, details `{ "change": "password_reset" }`); no session is started.
///
/// # Errors
///
/// - `ValidationFailed` for a password shorter than 12 or longer than 128 characters; the token
///   still works.
/// - `Conflict` with reason `token_invalid` for an unknown or used token, or one whose user is not
///   `active`; with reason `token_expired` at or past the token's `expires_at`.
/// - `Internal` when the database fails.
///
/// # Panics
///
/// As [`password_forgot`].
pub async fn password_reset(token: &str, password: Password) -> Result<(), Error> {
    password::check(password.as_str(), "password")?;
    if !secret::is_well_formed(token) {
        return Err(token_invalid());
    }
    let storage = session::storage().await?;
    let mut tx = storage.begin().await?;
    let now = tx.shared().clock.now();
    let reset = match find(&mut tx, token, true).await? {
        Some(reset) if reset.status == UserStatus::Active => reset,
        _ => {
            tx.rollback().await?;
            return Err(token_invalid());
        }
    };
    if now >= reset.expires_at {
        tx.rollback().await?;
        return Err(token_expired());
    }

    let hash = password::hash(&password).await?;
    store::set_password_hash(&mut tx, reset.user, &hash).await?;
    store::delete_tokens_of(&mut tx, TokenTable::PasswordResets, reset.user).await?;
    session::end_sessions(&mut tx, reset.user).await?;
    throttle::clear(&mut tx, &throttle::sign_in_key(&reset.email_key)).await?;
    audit_user_updated(&mut tx, reset.user, "password_reset", "password_reset", now).await?;
    tx.commit().await?;
    Ok(())
}

/// The reset whose token is `token`, with its user.
async fn find(tx: &mut Tx, token: &str, lock: bool) -> Result<Option<TokenRecord>, Error> {
    store::find_token(tx, TokenTable::PasswordResets, &secret::hash(token), lock).await
}

/// The audit entry of a password set through a token: code `user_updated`, the user as actor and
/// target, source `admin`, details `{ "change": <change> }` (11.5, 11.6, 14.1; architecture.md
/// 5.4). `action` is the operation's name (`password_reset`, `invitation_accept`), `at` its now.
/// It is appended inside the operation's transaction, so it exists exactly when the operation
/// committed.
///
/// # Errors
///
/// `Internal` when the app has no audit log or the database fails.
pub(super) async fn audit_user_updated(
    tx: &mut Tx,
    user: UserId,
    action: &'static str,
    change: &'static str,
    at: Timestamp,
) -> Result<(), Error> {
    let audit = laravel::resolve::<AuditLog>().await.map_err(|error| {
        Error::new(
            ErrorKind::Internal,
            format!(
                "oxleaf::auth found no audit log; add OxleafServiceProvider to the app: {error}"
            ),
            ErrorData::None,
        )
    })?;
    let actor = crate::action::actor_ref(tx, Actor::User { user }).await?;
    let label = actor.name.clone().unwrap_or_default();
    audit
        .append(
            tx,
            NewAuditEntry {
                at,
                actor,
                source: Source::Admin,
                code: AuditCode::UserUpdated,
                action: action.to_owned(),
                target: Some(AuditTargetDraft {
                    kind: TargetKind::User,
                    id: Some(user.as_uuid()),
                    label,
                }),
                site: None,
                site_group: None,
                details: json!({ "change": change }),
            },
        )
        .await?;
    Ok(())
}

pub(super) fn token_invalid() -> Error {
    conflict("token_invalid", "The token is unknown, used or replaced.")
}

pub(super) fn token_expired() -> Error {
    conflict("token_expired", "The token has expired.")
}

fn conflict(reason: &str, message: &str) -> Error {
    Error::new(
        ErrorKind::Conflict,
        message,
        ErrorData::Conflict {
            reason: reason.to_owned(),
            details: json!({}),
        },
    )
}
