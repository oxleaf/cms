//! The crate-private models of the auth tables (docs/spec/editorial-access.md 11.1, 13.1;
//! D-FIT-05). No model type is public: an app reads users, sessions and tokens only through the
//! actions and reads of this module, which check permissions.
//!
//! The stores read rows into these models and filter with their typed columns, on the query
//! builder that `Exec::table` starts on the storage connection, inside the operation's `Tx`
//! scope or through the `Reader`. They write with the builder's `values!`, so each column gets
//! exactly the value the operation gives it: the times from the app clock, and the password hash
//! as its Argon2id string (11.5, AC-IDENT-59).
//!
//! The secret hashes are `#[serde(skip)]`, like the password hash, which the framework requires:
//! no model's JSON form carries a secret.

use laravel::db::Json;
use laravel::hash::PasswordHash;
use laravel::model::model;
use laravel::time::Timestamp;

use super::{RecentLeaf, SessionId, TokenScopes};
use crate::id::{AssignmentId, TokenId, UserId};

/// A row of `oxleaf_users`.
#[model(table = "oxleaf_users")]
pub(crate) struct User {
    pub(crate) id: UserId,
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) email_key: String,
    /// The Argon2id PHC string; `None` while the user is invited.
    #[serde(skip)]
    pub(crate) password_hash: Option<PasswordHash>,
    pub(crate) admin_language: String,
    pub(crate) theme: String,
    pub(crate) status: String,
    pub(crate) last_sign_in_at: Option<Timestamp>,
    pub(crate) version: i64,
    pub(crate) created_at: Timestamp,
    pub(crate) updated_at: Timestamp,
    pub(crate) updated_by_kind: String,
    pub(crate) updated_by_user_id: Option<UserId>,
    pub(crate) updated_by_token_id: Option<TokenId>,
    pub(crate) updated_by_name: Option<String>,
    pub(crate) updated_by_token_name: Option<String>,
}

/// A row of `oxleaf_role_assignments`.
#[model(table = "oxleaf_role_assignments")]
pub(crate) struct Assignment {
    pub(crate) id: AssignmentId,
    pub(crate) user_id: UserId,
    pub(crate) role: String,
    pub(crate) site_group: String,
    /// `None` for a site group scope.
    pub(crate) site: Option<String>,
    /// `None` for every panel.
    pub(crate) panels: Option<Json<Vec<String>>>,
    pub(crate) created_at: Timestamp,
}

/// A row of `oxleaf_sessions`.
#[model(table = "oxleaf_sessions")]
pub(crate) struct Session {
    pub(crate) id: SessionId,
    pub(crate) user_id: UserId,
    #[serde(skip)]
    pub(crate) secret_hash: String,
    pub(crate) created_at: Timestamp,
    pub(crate) last_active_at: Timestamp,
}

/// A row of `oxleaf_invitations`: at most one per user.
#[model(table = "oxleaf_invitations")]
pub(crate) struct Invitation {
    pub(crate) id: uuid::Uuid,
    pub(crate) user_id: UserId,
    #[serde(skip)]
    pub(crate) token_hash: String,
    pub(crate) created_at: Timestamp,
    pub(crate) expires_at: Timestamp,
}

/// A row of `oxleaf_password_resets`.
#[model(table = "oxleaf_password_resets")]
pub(crate) struct PasswordReset {
    pub(crate) id: uuid::Uuid,
    pub(crate) user_id: UserId,
    #[serde(skip)]
    pub(crate) token_hash: String,
    pub(crate) created_at: Timestamp,
    pub(crate) expires_at: Timestamp,
}

/// A row of `oxleaf_throttles`. Counting an attempt is one raw statement (11.4,
/// docs/spec/architecture.md section 10); the rest uses the builder.
#[model(table = "oxleaf_throttles")]
pub(crate) struct Throttle {
    #[key]
    #[column("key")]
    pub(crate) throttle_key: String,
    pub(crate) window_started_at: Timestamp,
    #[column("count")]
    pub(crate) hits: i32,
}

/// A row of `oxleaf_ui_state`: at most one per user.
#[model(table = "oxleaf_ui_state")]
pub(crate) struct UiState {
    #[key]
    pub(crate) user_id: UserId,
    pub(crate) last_site: Option<String>,
    pub(crate) sidebar_collapsed: bool,
    /// Newest first, at most 5.
    pub(crate) recent_leaves: Json<Vec<RecentLeaf>>,
}

/// A row of `oxleaf_tokens` (13.1). `seq` is the insertion order and the key; `id` is unique.
#[model(table = "oxleaf_tokens")]
pub(crate) struct Token {
    pub(crate) id: TokenId,
    #[key]
    pub(crate) seq: i64,
    pub(crate) user_id: UserId,
    pub(crate) name: String,
    #[serde(skip)]
    pub(crate) secret_hash: String,
    pub(crate) scopes: Json<TokenScopes>,
    pub(crate) created_at: Timestamp,
    pub(crate) expires_at: Timestamp,
    pub(crate) last_used_at: Option<Timestamp>,
}
