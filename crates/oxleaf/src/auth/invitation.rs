//! Accepting an invitation: `invitation_check` tells the public invitation screen whether its token
//! is pending, and `invitation_accept` sets the invited user's password, makes the user `active`
//! and signs them in.
//!
//! Neither is an action: no write-log entry; `invitation_accept` writes its own audit entry. Like
//! `sign_in`, they get the app's storage from the app context: call them inside a request handler,
//! a console command, a job or `Application::scope`.

use laravel::hash::Password;

use super::reset::{audit_user_updated, token_expired, token_invalid};
use super::session::{self, SessionStarted};
use super::store::{self, TokenRecord, TokenTable};
use super::{UserStatus, password, secret};
use crate::action::Error;
use crate::storage::Tx;

/// What an invitation token stands for now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum InvitationState {
    /// The invitation waits for its user: the email and name the invitation screen shows.
    Pending {
        /// The invited user's email address.
        email: String,
        /// The invited user's name.
        name: String,
    },
    /// The invitation's `expires_at` has passed.
    Expired,
    /// No pending invitation has this token: unknown, replaced or accepted, or its user is no
    /// longer `invited`.
    Invalid,
}

/// Tells what an invitation token stands for now. It changes nothing.
///
/// # Errors
///
/// `Internal` when the database fails.
///
/// # Panics
///
/// Panics outside an app (a request, a console command, a job or `Application::scope`).
pub async fn invitation_check(token: &str) -> Result<InvitationState, Error> {
    if !secret::is_well_formed(token) {
        return Ok(InvitationState::Invalid);
    }
    let storage = session::storage().await?;
    let mut tx = storage.begin().await?;
    let now = tx.shared().clock.now();
    let invitation = find(&mut tx, token, false).await?;
    tx.rollback().await?;
    Ok(match invitation {
        Some(invitation) if invitation.status == UserStatus::Invited => {
            if now >= invitation.expires_at {
                InvitationState::Expired
            } else {
                InvitationState::Pending {
                    email: invitation.email,
                    name: invitation.name,
                }
            }
        }
        _ => InvitationState::Invalid,
    })
}

/// Accepts an invitation with a password, and starts a session.
///
/// The password rules come first (path `password`). On success the password is set, the user
/// becomes `active` with the version grown by 1, the invitation is deleted, a session starts as
/// in `sign_in` (the user's sign-in throttle is removed and `last_sign_in_at` set), and an audit
/// entry is written (code `user_updated`, the user as actor and target, source `admin`, details
/// `{ "change": "invitation_accepted" }`).
///
/// # Errors
///
/// - `ValidationFailed` for a password shorter than 12 or longer than 128 characters; the token
///   still works.
/// - `Conflict` with reason `token_invalid` for an unknown or replaced token, or a user who is not
///   `invited`; with reason `token_expired` at or past the invitation's `expires_at`.
/// - `Internal` when the database fails.
///
/// # Panics
///
/// As [`invitation_check`].
pub async fn invitation_accept(token: &str, password: Password) -> Result<SessionStarted, Error> {
    password::check(password.as_str(), "password")?;
    if !secret::is_well_formed(token) {
        return Err(token_invalid());
    }
    let storage = session::storage().await?;
    let mut tx = storage.begin().await?;
    let now = tx.shared().clock.now();
    let invitation = match find(&mut tx, token, true).await? {
        Some(invitation) if invitation.status == UserStatus::Invited => invitation,
        _ => {
            tx.rollback().await?;
            return Err(token_invalid());
        }
    };
    if now >= invitation.expires_at {
        tx.rollback().await?;
        return Err(token_expired());
    }

    let hash = password::hash(&password).await?;
    if !store::activate_invited_user(&mut tx, invitation.user, &hash, now).await? {
        tx.rollback().await?;
        return Err(token_invalid());
    }
    store::delete_tokens_of(&mut tx, TokenTable::Invitations, invitation.user).await?;
    let started = session::start_session(&mut tx, invitation.user, &invitation.email_key).await?;
    audit_user_updated(
        &mut tx,
        invitation.user,
        "invitation_accept",
        "invitation_accepted",
        now,
    )
    .await?;
    tx.commit().await?;
    Ok(started)
}

/// The invitation whose token is `token`, with its user.
async fn find(tx: &mut Tx, token: &str, lock: bool) -> Result<Option<TokenRecord>, Error> {
    store::find_token(tx, TokenTable::Invitations, &secret::hash(token), lock).await
}
