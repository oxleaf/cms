//! The rows of the auth tables (docs/spec/editorial-access.md 11.1), read and written inside the
//! `Tx` of an operation through the framework's transaction handle (`Tx::framework`), with the
//! logical types of docs/spec/storage.md 2.2: the framework's typed binds and row decoding, JSON
//! bound as canonical text and cast to `jsonb` on Postgres (`Backend::json_param`).
//!
//! These functions check nothing: the operations that call them (`provision`, sign-in, the
//! invitation and reset flows, the actions of a later slice) own the rules.

use laravel::db::{AnyRow, FromRow};
use laravel::hash::PasswordHash;
use laravel::time::Timestamp;

use super::{
    AdminLanguage, PanelLimit, RecentLeaf, RoleAssignment, Scope, SessionId, Theme, UserStatus,
};
use crate::action::Error;
use crate::audit::{ActorKind, ActorRef};
use crate::id::{AssignmentId, TokenId, UserId};
use crate::storage::{Exec, StorageError, StoredJson, Tx};

/// A user as `oxleaf_users` stores it, without the actor of the last change.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct UserRecord {
    pub(crate) id: UserId,
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) email_key: String,
    /// `None` while the user is invited.
    pub(crate) password_hash: Option<PasswordHash>,
    pub(crate) admin_language: AdminLanguage,
    pub(crate) theme: Theme,
    pub(crate) status: UserStatus,
    pub(crate) last_sign_in_at: Option<Timestamp>,
    pub(crate) version: u64,
    pub(crate) created_at: Timestamp,
    pub(crate) updated_at: Timestamp,
}

/// The trimmed, lowercased form of an email that identifies a user (`email_key`, 11.1).
pub(crate) fn email_key(email: &str) -> String {
    email.trim().to_lowercase()
}

fn database(error: StorageError) -> Error {
    Error::from(error)
}

/// Inserts a user with `user.version`; `by` is the actor of that first version (`system` for
/// provisioning, the inviting actor for `InviteUser`).
pub(crate) async fn insert_user(
    tx: &mut Tx,
    user: &UserRecord,
    by: &ActorRef,
) -> Result<(), Error> {
    let version = i64::try_from(user.version).unwrap_or(i64::MAX);
    tx.framework()
        .execute(
            "INSERT INTO oxleaf_users (id, name, email, email_key, password_hash, admin_language, \
             theme, status, last_sign_in_at, version, created_at, updated_at, updated_by_kind, \
             updated_by_user_id, updated_by_token_id, updated_by_name, updated_by_token_name) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
            vec![
                user.id.into(),
                user.name.as_str().into(),
                user.email.as_str().into(),
                user.email_key.as_str().into(),
                user.password_hash.as_ref().map(PasswordHash::as_str).into(),
                user.admin_language.as_str().into(),
                user.theme.as_str().into(),
                user.status.as_str().into(),
                user.last_sign_in_at.into(),
                version.into(),
                user.created_at.into(),
                user.updated_at.into(),
                by.kind.as_str().into(),
                by.user.into(),
                by.token.into(),
                by.name.as_deref().into(),
                by.token_name.as_deref().into(),
            ],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Inserts one role assignment of a user.
pub(crate) async fn insert_assignment(
    tx: &mut Tx,
    user: UserId,
    site_group: &str,
    assignment: &RoleAssignment,
    at: Timestamp,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "INSERT INTO oxleaf_role_assignments (id, user_id, role, site_group, site, panels, created_at) \
         VALUES ($1, $2, $3, $4, $5, {}, $7)",
        exec.backend().json_param(6),
    );
    let site = match &assignment.scope {
        Scope::SiteGroup(_) => None,
        Scope::Site(site) => Some(site.clone()),
    };
    let panels = match &assignment.panels {
        PanelLimit::All => None,
        PanelLimit::Only(panels) => Some(serde_json::Value::from(panels.clone()).to_string()),
    };
    exec.execute(
        &sql,
        vec![
            assignment.id.into(),
            user.into(),
            assignment.role.as_str().into(),
            site_group.into(),
            site.into(),
            panels.into(),
            at.into(),
        ],
    )
    .await
    .map_err(database)?;
    Ok(())
}

/// Writes the name, admin language, theme and status of `user` to its row, when the stored version
/// is still `expected_version`. With `versioned`, the change is a versioned one (11.6): the
/// version grows by 1, `updated_at` becomes the given time and `updated_by_*` name the given
/// actor. Returns false, changing nothing, when the stored version is another one (a concurrent
/// writer committed first); on Postgres the statement waits for such a writer's row lock.
pub(crate) async fn update_user(
    tx: &mut Tx,
    user: &UserRecord,
    expected_version: u64,
    versioned: Option<(&ActorRef, Timestamp)>,
) -> Result<bool, Error> {
    let mut binds = vec![
        user.id.into(),
        user.name.as_str().into(),
        user.admin_language.as_str().into(),
        user.theme.as_str().into(),
        user.status.as_str().into(),
        i64::try_from(expected_version).unwrap_or(i64::MAX).into(),
    ];
    let sql = match versioned {
        None => {
            "UPDATE oxleaf_users SET name = $2, admin_language = $3, theme = $4, status = $5 \
                 WHERE id = $1 AND version = $6"
        }
        Some((by, at)) => {
            binds.extend([
                at.into(),
                by.kind.as_str().into(),
                by.user.into(),
                by.token.into(),
                by.name.as_deref().into(),
                by.token_name.as_deref().into(),
            ]);
            "UPDATE oxleaf_users SET name = $2, admin_language = $3, theme = $4, status = $5, \
             version = version + 1, updated_at = $7, updated_by_kind = $8, \
             updated_by_user_id = $9, updated_by_token_id = $10, updated_by_name = $11, \
             updated_by_token_name = $12 WHERE id = $1 AND version = $6"
        }
    };
    let changed = tx.framework().execute(sql, binds).await.map_err(database)?;
    Ok(changed == 1)
}

/// Deletes one role assignment.
pub(crate) async fn delete_assignment(tx: &mut Tx, id: AssignmentId) -> Result<(), Error> {
    tx.framework()
        .execute(
            "DELETE FROM oxleaf_role_assignments WHERE id = $1",
            vec![id.into()],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Whether a user with this `email_key` exists.
pub(crate) async fn email_key_taken(tx: &mut Tx, key: &str) -> Result<bool, Error> {
    let row = tx
        .framework()
        .fetch_optional::<UserId>(
            "SELECT id FROM oxleaf_users WHERE email_key = $1",
            vec![key.into()],
        )
        .await
        .map_err(database)?;
    Ok(row.is_some())
}

/// The columns of a [`UserRecord`].
const USER_COLUMNS: &str = "id, name, email, email_key, password_hash, admin_language, theme, \
     status, last_sign_in_at, version, created_at, updated_at";

/// A text column of `oxleaf_users` parsed as its value.
fn parsed<T: std::str::FromStr>(row: &AnyRow, column: &str) -> laravel::Result<T> {
    let value = row.try_get::<String>(column)?;
    value.parse().map_err(|_| {
        laravel::Error::msg(format!(
            "oxleaf_users.{column} holds an unknown value {value:?}"
        ))
    })
}

/// A row of [`USER_COLUMNS`].
impl FromRow for UserRecord {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(UserRecord {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            email: row.try_get("email")?,
            email_key: row.try_get("email_key")?,
            password_hash: row
                .try_get::<Option<String>>("password_hash")?
                .map(PasswordHash::from),
            admin_language: parsed(row, "admin_language")?,
            theme: parsed(row, "theme")?,
            status: parsed(row, "status")?,
            last_sign_in_at: row.try_get("last_sign_in_at")?,
            version: u64::try_from(row.try_get::<i64>("version")?).unwrap_or(0),
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}

/// The user with this identifier, if any.
pub(crate) async fn find_user(tx: &mut Tx, id: UserId) -> Result<Option<UserRecord>, Error> {
    find_user_in(&mut tx.framework(), id).await
}

/// [`find_user`] on any `Exec`: inside a `Tx`, or on committed state (`storage::Reader`).
pub(crate) async fn find_user_in(
    exec: &mut Exec<'_>,
    id: UserId,
) -> Result<Option<UserRecord>, Error> {
    let sql = format!("SELECT {USER_COLUMNS} FROM oxleaf_users WHERE id = $1");
    exec.fetch_optional(&sql, vec![id.into()])
        .await
        .map_err(database)
}

/// The user with this `email_key`, if any.
pub(crate) async fn find_user_by_email_key(
    tx: &mut Tx,
    key: &str,
) -> Result<Option<UserRecord>, Error> {
    let sql = format!("SELECT {USER_COLUMNS} FROM oxleaf_users WHERE email_key = $1");
    tx.framework()
        .fetch_optional(&sql, vec![key.into()])
        .await
        .map_err(database)
}

/// The role assignments of a user, ordered by role, site group and site handle (the stored rows
/// have no order of their own), on any `Exec`: inside a `Tx` (`tx.framework()`), or on committed
/// state (`storage::Reader`).
pub(crate) async fn assignments_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Vec<RoleAssignment>, Error> {
    let rows: Vec<AssignmentRow> = exec
        .fetch_all(
            "SELECT id, role, site_group, site, panels FROM oxleaf_role_assignments \
             WHERE user_id = $1 ORDER BY role, site_group, site",
            vec![user.into()],
        )
        .await
        .map_err(database)?;
    Ok(rows.into_iter().map(|row| row.0).collect())
}

/// A row of `oxleaf_role_assignments` with the columns `id`, `role`, `site_group`, `site` and
/// `panels`.
struct AssignmentRow(RoleAssignment);

impl FromRow for AssignmentRow {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        let scope = match row.try_get::<Option<String>>("site")? {
            Some(site) => Scope::Site(site),
            None => Scope::SiteGroup(row.try_get("site_group")?),
        };
        let panels = match row.try_get::<Option<StoredJson>>("panels")? {
            None => PanelLimit::All,
            Some(StoredJson(value)) => serde_json::from_value(value).map_err(|error| {
                laravel::Error::msg(format!("oxleaf_role_assignments.panels: {error}"))
            })?,
        };
        Ok(AssignmentRow(RoleAssignment {
            id: row.try_get::<AssignmentId>("id")?,
            role: row.try_get("role")?,
            scope,
            panels,
        }))
    }
}

/// The status of a user, if the user exists, on any `Exec`: what the dispatcher checks before it
/// runs anything for the user (docs/spec/architecture.md 5.10).
pub(crate) async fn user_status_in(
    exec: &mut Exec<'_>,
    id: UserId,
) -> Result<Option<UserStatus>, Error> {
    let status = exec
        .fetch_optional::<String>(
            "SELECT status FROM oxleaf_users WHERE id = $1",
            vec![id.into()],
        )
        .await
        .map_err(database)?;
    let Some(status) = status else {
        return Ok(None);
    };
    status.parse().map(Some).map_err(|_| {
        Error::from(StorageError::Database {
            message: format!("oxleaf_users.status holds an unknown value {status:?}"),
        })
    })
}

/// The name of a user, if the user exists: what a record written now stores beside its actor.
pub(crate) async fn user_name(tx: &mut Tx, id: UserId) -> Result<Option<String>, Error> {
    tx.framework()
        .fetch_optional(
            "SELECT name FROM oxleaf_users WHERE id = $1",
            vec![id.into()],
        )
        .await
        .map_err(database)
}

/// Stores the pending invitation of a user, replacing an earlier one (one per user, 11.1).
pub(crate) async fn replace_invitation(
    tx: &mut Tx,
    id: uuid::Uuid,
    user: UserId,
    token_hash: &str,
    created_at: Timestamp,
    expires_at: Timestamp,
) -> Result<(), Error> {
    tx.framework()
        .execute(
            "DELETE FROM oxleaf_invitations WHERE user_id = $1",
            vec![user.into()],
        )
        .await
        .map_err(database)?;
    tx.framework()
        .execute(
            "INSERT INTO oxleaf_invitations (id, user_id, token_hash, created_at, expires_at) \
             VALUES ($1, $2, $3, $4, $5)",
            vec![
                id.into(),
                user.into(),
                token_hash.into(),
                created_at.into(),
                expires_at.into(),
            ],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Sets the stored last used site of a user (11.10), creating the user's UI state with the
/// sidebar open and no recent leaf when it has none.
#[cfg(feature = "testing")]
pub(crate) async fn put_last_site(tx: &mut Tx, user: UserId, site: &str) -> Result<(), Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "INSERT INTO oxleaf_ui_state (user_id, last_site, sidebar_collapsed, recent_leaves) \
         VALUES ($1, $2, FALSE, {}) \
         ON CONFLICT (user_id) DO UPDATE SET last_site = excluded.last_site",
        exec.backend().json_param(3),
    );
    exec.execute(&sql, vec![user.into(), site.into(), "[]".into()])
        .await
        .map_err(database)?;
    Ok(())
}

/// The UI state of a user as `oxleaf_ui_state` stores it (11.1, 11.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UiStateRecord {
    pub(crate) last_site: Option<String>,
    pub(crate) sidebar_collapsed: bool,
    /// Newest first, at most 5.
    pub(crate) recent_leaves: Vec<RecentLeaf>,
}

/// A row with the columns `last_site`, `sidebar_collapsed` and `recent_leaves`.
impl FromRow for UiStateRecord {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        let recent = row.try_get::<StoredJson>("recent_leaves")?.0;
        Ok(UiStateRecord {
            last_site: row.try_get("last_site")?,
            sidebar_collapsed: row.try_get("sidebar_collapsed")?,
            recent_leaves: serde_json::from_value(recent).map_err(|error| {
                laravel::Error::msg(format!("oxleaf_ui_state.recent_leaves: {error}"))
            })?,
        })
    }
}

/// Creates the UI state of a user with the defaults, when it has none: no last used site, the
/// sidebar open, no recent leaf.
pub(crate) async fn ensure_ui_state(tx: &mut Tx, user: UserId) -> Result<(), Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "INSERT INTO oxleaf_ui_state (user_id, last_site, sidebar_collapsed, recent_leaves) \
         VALUES ($1, NULL, FALSE, {}) ON CONFLICT (user_id) DO NOTHING",
        exec.backend().json_param(2),
    );
    exec.execute(&sql, vec![user.into(), "[]".into()])
        .await
        .map_err(database)?;
    Ok(())
}

/// The UI state of a user, if stored; its row stays locked until the transaction ends (on
/// SQLite the transaction holds the write lock already).
pub(crate) async fn ui_state_for_update(
    tx: &mut Tx,
    user: UserId,
) -> Result<Option<UiStateRecord>, Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "SELECT u.last_site, u.sidebar_collapsed, u.recent_leaves FROM oxleaf_ui_state u \
         WHERE u.user_id = $1{}",
        exec.backend().for_update_of("u"),
    );
    exec.fetch_optional(&sql, vec![user.into()])
        .await
        .map_err(database)
}

/// Stores the UI state of a user whose row exists.
pub(crate) async fn put_ui_state(
    tx: &mut Tx,
    user: UserId,
    state: &UiStateRecord,
) -> Result<(), Error> {
    let recent = serde_json::to_string(&state.recent_leaves).map_err(|error| {
        Error::from(StorageError::Database {
            message: format!("oxleaf_ui_state.recent_leaves: {error}"),
        })
    })?;
    let mut exec = tx.framework();
    let sql = format!(
        "UPDATE oxleaf_ui_state SET last_site = $2, sidebar_collapsed = $4, recent_leaves = {} \
         WHERE user_id = $1",
        exec.backend().json_param(3),
    );
    exec.execute(
        &sql,
        vec![
            user.into(),
            state.last_site.as_deref().into(),
            recent.into(),
            state.sidebar_collapsed.into(),
        ],
    )
    .await
    .map_err(database)?;
    Ok(())
}

/// Sets the time of a user's last sign-in. The user's version, `updated_at` and `updated_by_*`
/// stay: a sign-in is not a versioned change (11.6).
pub(crate) async fn set_last_sign_in(
    tx: &mut Tx,
    user: UserId,
    at: Timestamp,
) -> Result<(), Error> {
    tx.framework()
        .execute(
            "UPDATE oxleaf_users SET last_sign_in_at = $2 WHERE id = $1",
            vec![user.into(), at.into()],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Replaces a user's password hash. The user's version, `updated_at` and `updated_by_*` stay: a
/// password change is not a versioned change (11.6).
pub(crate) async fn set_password_hash(
    tx: &mut Tx,
    user: UserId,
    password_hash: &PasswordHash,
) -> Result<(), Error> {
    tx.framework()
        .execute(
            "UPDATE oxleaf_users SET password_hash = $2 WHERE id = $1",
            vec![user.into(), password_hash.as_str().into()],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Makes an invited user `active` with a password, as a change of the user themselves: the
/// version grows by 1, `updated_at` becomes `at`, and `updated_by_*` name the user (11.6,
/// `invitation_accept`). Returns false when the user is no longer `invited`, and then changes
/// nothing.
pub(crate) async fn activate_invited_user(
    tx: &mut Tx,
    user: UserId,
    password_hash: &PasswordHash,
    at: Timestamp,
) -> Result<bool, Error> {
    let changed = tx
        .framework()
        .execute(
            "UPDATE oxleaf_users SET password_hash = $2, status = 'active', version = version + 1, \
             updated_at = $3, updated_by_kind = 'user', updated_by_user_id = id, \
             updated_by_token_id = NULL, updated_by_name = name, updated_by_token_name = NULL \
             WHERE id = $1 AND status = 'invited'",
            vec![user.into(), password_hash.as_str().into(), at.into()],
        )
        .await
        .map_err(database)?;
    Ok(changed == 1)
}

// --- What the reads of users, roles and the session return (actions.md 8.3, 11.6, 11.10, 12.12) ---

/// Every user, in no particular order, on any `Exec`; the reads order them.
pub(crate) async fn users_in(exec: &mut Exec<'_>) -> Result<Vec<UserRecord>, Error> {
    exec.fetch_all(
        &format!("SELECT {USER_COLUMNS} FROM oxleaf_users"),
        Vec::new(),
    )
    .await
    .map_err(database)
}

/// A stored role assignment with its user and the site group its scope lies in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoredAssignment {
    pub(crate) user: UserId,
    /// The group of the scope: the scope itself, or the group of its site.
    pub(crate) site_group: String,
    pub(crate) assignment: RoleAssignment,
}

/// Every role assignment with its user, in no particular order, on any `Exec`.
pub(crate) async fn all_assignments_in(
    exec: &mut Exec<'_>,
) -> Result<Vec<StoredAssignment>, Error> {
    exec.fetch_all(
        "SELECT id, user_id, role, site_group, site, panels FROM oxleaf_role_assignments",
        Vec::new(),
    )
    .await
    .map_err(database)
}

/// A row of `oxleaf_role_assignments` with the columns of [`AssignmentRow`] and `user_id`.
impl FromRow for StoredAssignment {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(StoredAssignment {
            user: row.try_get("user_id")?,
            site_group: row.try_get("site_group")?,
            assignment: AssignmentRow::from_row(row)?.0,
        })
    }
}

/// The actor of the last versioned change of a user (`updated_by_*`, 11.1), with the names it had
/// then; `None` for an unknown user.
pub(crate) async fn updated_by_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<ActorRef>, Error> {
    let row = exec
        .fetch_optional::<(
            String,
            Option<UserId>,
            Option<TokenId>,
            Option<String>,
            Option<String>,
        )>(
            "SELECT updated_by_kind, updated_by_user_id, updated_by_token_id, updated_by_name, \
             updated_by_token_name FROM oxleaf_users WHERE id = $1",
            vec![user.into()],
        )
        .await
        .map_err(database)?;
    let Some((kind, user, token, name, token_name)) = row else {
        return Ok(None);
    };
    Ok(Some(ActorRef {
        kind: ActorKind::from_wire(&kind).ok_or_else(|| {
            Error::from(StorageError::Database {
                message: format!("oxleaf_users.updated_by_kind holds an unknown value {kind:?}"),
            })
        })?,
        user,
        name,
        token,
        token_name,
    }))
}

/// The pending invitation of a user, `(created_at, expires_at)`, if one is stored.
pub(crate) async fn invitation_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<(Timestamp, Timestamp)>, Error> {
    exec.fetch_optional(
        "SELECT created_at, expires_at FROM oxleaf_invitations WHERE user_id = $1",
        vec![user.into()],
    )
    .await
    .map_err(database)
}

/// The stored UI state of a user, if any, on any `Exec`, without a lock.
pub(crate) async fn ui_state_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<UiStateRecord>, Error> {
    exec.fetch_optional(
        "SELECT last_site, sidebar_collapsed, recent_leaves FROM oxleaf_ui_state \
         WHERE user_id = $1",
        vec![user.into()],
    )
    .await
    .map_err(database)
}

// --- Invitations and password resets (11.5, 11.6) -------------------------------------------------

/// A pending invitation or password reset with what its flow needs of its user.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TokenRecord {
    pub(crate) user: UserId,
    pub(crate) expires_at: Timestamp,
    pub(crate) status: UserStatus,
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) email_key: String,
}

/// The `Debug` form names the user by identifier only.
impl std::fmt::Debug for TokenRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenRecord")
            .field("user", &self.user)
            .field("expires_at", &self.expires_at)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// A row with the columns `user_id`, `expires_at`, `status`, `name`, `email` and `email_key`.
impl FromRow for TokenRecord {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(TokenRecord {
            user: row.try_get("user_id")?,
            expires_at: row.try_get("expires_at")?,
            status: parsed(row, "status")?,
            name: row.try_get("name")?,
            email: row.try_get("email")?,
            email_key: row.try_get("email_key")?,
        })
    }
}

/// The table that holds the tokens of one flow.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TokenTable {
    Invitations,
    PasswordResets,
}

impl TokenTable {
    const fn name(self) -> &'static str {
        match self {
            TokenTable::Invitations => "oxleaf_invitations",
            TokenTable::PasswordResets => "oxleaf_password_resets",
        }
    }
}

/// The invitation or reset whose token has this hash, with its user, if any. With `lock`, the
/// row stays locked until the transaction ends on Postgres, so two attempts with one token run
/// one after the other and the second finds the row gone; on SQLite the transaction holds the
/// database's write lock already.
pub(crate) async fn find_token(
    tx: &mut Tx,
    table: TokenTable,
    token_hash: &str,
    lock: bool,
) -> Result<Option<TokenRecord>, Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "SELECT t.user_id, t.expires_at, u.status, u.name, u.email, u.email_key FROM {} t \
         JOIN oxleaf_users u ON u.id = t.user_id WHERE t.token_hash = $1{}",
        table.name(),
        if lock {
            exec.backend().for_update_of("t")
        } else {
            String::new()
        },
    );
    exec.fetch_optional(&sql, vec![token_hash.into()])
        .await
        .map_err(database)
}

/// Stores a password reset token of a user, by its hash.
pub(crate) async fn insert_password_reset(
    tx: &mut Tx,
    id: uuid::Uuid,
    user: UserId,
    token_hash: &str,
    created_at: Timestamp,
    expires_at: Timestamp,
) -> Result<(), Error> {
    tx.framework()
        .execute(
            "INSERT INTO oxleaf_password_resets (id, user_id, token_hash, created_at, expires_at) \
             VALUES ($1, $2, $3, $4, $5)",
            vec![
                id.into(),
                user.into(),
                token_hash.into(),
                created_at.into(),
                expires_at.into(),
            ],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Deletes every token of a user in one table; returns how many rows went.
pub(crate) async fn delete_tokens_of(
    tx: &mut Tx,
    table: TokenTable,
    user: UserId,
) -> Result<u64, Error> {
    tx.framework()
        .execute(
            &format!("DELETE FROM {} WHERE user_id = $1", table.name()),
            vec![user.into()],
        )
        .await
        .map_err(database)
}

// --- Sessions (11.3) -----------------------------------------------------------------------------

/// A row of `oxleaf_sessions` with the status of its user.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SessionRecord {
    pub(crate) id: SessionId,
    pub(crate) user: UserId,
    pub(crate) created_at: Timestamp,
    pub(crate) last_active_at: Timestamp,
    pub(crate) status: UserStatus,
}

/// A row with the columns `id`, `user_id`, `created_at`, `last_active_at` and `status`.
impl FromRow for SessionRecord {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(SessionRecord {
            id: row.try_get("id")?,
            user: row.try_get("user_id")?,
            created_at: row.try_get("created_at")?,
            last_active_at: row.try_get("last_active_at")?,
            status: parsed(row, "status")?,
        })
    }
}

/// Stores a new session, started and last active at `at`. The secret is stored only as its hash.
pub(crate) async fn insert_session(
    tx: &mut Tx,
    id: SessionId,
    user: UserId,
    secret_hash: &str,
    at: Timestamp,
) -> Result<(), Error> {
    tx.framework()
        .execute(
            "INSERT INTO oxleaf_sessions (id, user_id, secret_hash, created_at, last_active_at) \
             VALUES ($1, $2, $3, $4, $5)",
            vec![
                id.into(),
                user.into(),
                secret_hash.into(),
                at.into(),
                at.into(),
            ],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// The session whose secret has this hash, with its user's status, if any.
pub(crate) async fn find_session(
    tx: &mut Tx,
    secret_hash: &str,
) -> Result<Option<SessionRecord>, Error> {
    tx.framework()
        .fetch_optional(
            "SELECT s.id, s.user_id, s.created_at, s.last_active_at, u.status FROM oxleaf_sessions s \
             JOIN oxleaf_users u ON u.id = s.user_id WHERE s.secret_hash = $1",
            vec![secret_hash.into()],
        )
        .await
        .map_err(database)
}

/// Sets the time of a session's last request.
pub(crate) async fn touch_session(tx: &mut Tx, id: SessionId, at: Timestamp) -> Result<(), Error> {
    tx.framework()
        .execute(
            "UPDATE oxleaf_sessions SET last_active_at = $2 WHERE id = $1",
            vec![id.into(), at.into()],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Deletes one session; returns how many rows went (0 or 1).
pub(crate) async fn delete_session(tx: &mut Tx, id: SessionId) -> Result<u64, Error> {
    tx.framework()
        .execute("DELETE FROM oxleaf_sessions WHERE id = $1", vec![id.into()])
        .await
        .map_err(database)
}

/// Deletes every session of a user except `keep`; returns how many rows went.
pub(crate) async fn delete_sessions_of(
    tx: &mut Tx,
    user: UserId,
    keep: Option<SessionId>,
) -> Result<u64, Error> {
    let mut exec = tx.framework();
    match keep {
        None => exec
            .execute(
                "DELETE FROM oxleaf_sessions WHERE user_id = $1",
                vec![user.into()],
            )
            .await
            .map_err(database),
        Some(keep) => exec
            .execute(
                "DELETE FROM oxleaf_sessions WHERE user_id = $1 AND id <> $2",
                vec![user.into(), keep.into()],
            )
            .await
            .map_err(database),
    }
}

// --- Throttles (11.4) ----------------------------------------------------------------------------

/// A row of `oxleaf_throttles`: when its window started and how many hits it counted since.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ThrottleRecord {
    pub(crate) window_started_at: Timestamp,
    pub(crate) count: u32,
}

/// Counts one attempt for a key at `now` in one statement, and returns the row it leaves: a key
/// without a row gets a window that starts at `now` with one attempt; a window that started at or
/// before `ended_by` (`now` minus the limit's window) has ended and starts again at `now` with one
/// attempt; any other window counts one attempt more. The statement reads and writes the row
/// atomically on both databases, so concurrent attempts each get a count of their own.
pub(crate) async fn count_attempt(
    tx: &mut Tx,
    key: &str,
    now: Timestamp,
    ended_by: Timestamp,
) -> Result<ThrottleRecord, Error> {
    let rows: Vec<(Timestamp, i64)> = tx
        .framework()
        .insert_returning(
            "INSERT INTO oxleaf_throttles (\"key\", window_started_at, \"count\") VALUES ($1, $2, 1) \
             ON CONFLICT (\"key\") DO UPDATE SET \
             window_started_at = CASE WHEN oxleaf_throttles.window_started_at <= $3 \
             THEN excluded.window_started_at ELSE oxleaf_throttles.window_started_at END, \
             \"count\" = CASE WHEN oxleaf_throttles.window_started_at <= $3 \
             THEN 1 ELSE oxleaf_throttles.\"count\" + 1 END \
             RETURNING window_started_at, CAST(\"count\" AS BIGINT) AS hits",
            vec![key.into(), now.into(), ended_by.into()],
        )
        .await
        .map_err(database)?;
    let (window_started_at, hits) = rows.into_iter().next().ok_or_else(|| {
        Error::from(StorageError::Database {
            message: "counting an attempt in oxleaf_throttles returned no row".to_owned(),
        })
    })?;
    Ok(ThrottleRecord {
        window_started_at,
        count: u32::try_from(hits).unwrap_or(u32::MAX),
    })
}

/// Removes the row of a key.
pub(crate) async fn delete_throttle(tx: &mut Tx, key: &str) -> Result<(), Error> {
    tx.framework()
        .execute(
            "DELETE FROM oxleaf_throttles WHERE \"key\" = $1",
            vec![key.into()],
        )
        .await
        .map_err(database)?;
    Ok(())
}
