//! The rows of the auth tables (docs/spec/editorial-access.md 11.1), read and written inside the
//! `Tx` of an operation through the framework's transaction handle (`Tx::framework`), with the
//! logical types of docs/spec/storage.md 2.2: times bound as their fixed-width text, JSON as
//! canonical text, every SQL form that differs per database from `Backend`.
//!
//! These functions check nothing: the operations that call them (`provision`, sign-in, the
//! invitation and reset flows, the actions of a later slice) own the rules.

use chrono::{DateTime, Utc};

use super::{
    AdminLanguage, PanelLimit, RecentLeaf, RoleAssignment, Scope, SessionId, Theme, UserStatus,
};
use crate::action::Error;
use crate::audit::{ActorKind, ActorRef};
use crate::id::{AssignmentId, TokenId, UserId};
use crate::storage::{Backend, Bind, Exec, Row, StorageError, Tx};

/// A user as `oxleaf_users` stores it, without the actor of the last change.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct UserRecord {
    pub(crate) id: UserId,
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) email_key: String,
    /// `None` while the user is invited.
    pub(crate) password_hash: Option<String>,
    pub(crate) admin_language: AdminLanguage,
    pub(crate) theme: Theme,
    pub(crate) status: UserStatus,
    pub(crate) last_sign_in_at: Option<DateTime<Utc>>,
    pub(crate) version: u64,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) updated_at: DateTime<Utc>,
}

/// The `Debug` form leaves the password hash out (editorial-access.md 11.5).
impl std::fmt::Debug for UserRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserRecord")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("email", &self.email)
            .field("has_password", &self.password_hash.is_some())
            .field("admin_language", &self.admin_language)
            .field("theme", &self.theme)
            .field("status", &self.status)
            .field("last_sign_in_at", &self.last_sign_in_at)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// The trimmed, lowercased form of an email that identifies a user (`email_key`, 11.1).
pub(crate) fn email_key(email: &str) -> String {
    email.trim().to_lowercase()
}

fn uuid(id: uuid::Uuid) -> Bind {
    Bind::Uuid(Some(id))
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
    let mut exec = tx.framework();
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_users (id, name, email, email_key, password_hash, admin_language, theme, \
         status, last_sign_in_at, version, created_at, updated_at, updated_by_kind, \
         updated_by_user_id, updated_by_token_id, updated_by_name, updated_by_token_name) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, {}, $10, {}, {}, $13, $14, $15, $16, $17)",
        b.time_param(9),
        b.time_param(11),
        b.time_param(12),
    );
    let version = i64::try_from(user.version).unwrap_or(i64::MAX);
    exec.execute(
        &sql,
        vec![
            uuid(user.id.as_uuid()),
            Bind::from(user.name.as_str()),
            Bind::from(user.email.as_str()),
            Bind::from(user.email_key.as_str()),
            Bind::from(user.password_hash.clone()),
            Bind::from(user.admin_language.as_str()),
            Bind::from(user.theme.as_str()),
            Bind::from(user.status.as_str()),
            Bind::Time(user.last_sign_in_at),
            Bind::from(version),
            Bind::Time(Some(user.created_at)),
            Bind::Time(Some(user.updated_at)),
            Bind::from(by.kind.as_str()),
            Bind::Uuid(by.user.map(|user| user.as_uuid())),
            Bind::Uuid(by.token.map(|token| token.as_uuid())),
            Bind::Text(by.name.clone()),
            Bind::Text(by.token_name.clone()),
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
    at: DateTime<Utc>,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_role_assignments (id, user_id, role, site_group, site, panels, created_at) \
         VALUES ($1, $2, $3, $4, $5, {}, {})",
        b.json_param(6),
        b.time_param(7),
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
            uuid(assignment.id.as_uuid()),
            uuid(user.as_uuid()),
            Bind::from(assignment.role.as_str()),
            Bind::from(site_group),
            Bind::Text(site),
            Bind::Json(panels),
            Bind::Time(Some(at)),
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
    versioned: Option<(&ActorRef, DateTime<Utc>)>,
) -> Result<bool, Error> {
    let mut exec = tx.framework();
    let b = exec.backend();
    let mut binds = vec![
        uuid(user.id.as_uuid()),
        Bind::from(user.name.as_str()),
        Bind::from(user.admin_language.as_str()),
        Bind::from(user.theme.as_str()),
        Bind::from(user.status.as_str()),
        Bind::from(i64::try_from(expected_version).unwrap_or(i64::MAX)),
    ];
    let sql = match versioned {
        None => "UPDATE oxleaf_users SET name = $2, admin_language = $3, theme = $4, status = $5 \
                 WHERE id = $1 AND version = $6"
            .to_owned(),
        Some((by, at)) => {
            binds.extend([
                Bind::Time(Some(at)),
                Bind::from(by.kind.as_str()),
                Bind::Uuid(by.user.map(|user| user.as_uuid())),
                Bind::Uuid(by.token.map(|token| token.as_uuid())),
                Bind::Text(by.name.clone()),
                Bind::Text(by.token_name.clone()),
            ]);
            format!(
                "UPDATE oxleaf_users SET name = $2, admin_language = $3, theme = $4, status = $5, \
                 version = version + 1, updated_at = {}, updated_by_kind = $8, \
                 updated_by_user_id = $9, updated_by_token_id = $10, updated_by_name = $11, \
                 updated_by_token_name = $12 WHERE id = $1 AND version = $6",
                b.time_param(7)
            )
        }
    };
    let changed = exec.execute(&sql, binds).await.map_err(database)?;
    Ok(changed == 1)
}

/// Deletes one role assignment.
pub(crate) async fn delete_assignment(tx: &mut Tx, id: AssignmentId) -> Result<(), Error> {
    tx.framework()
        .execute(
            "DELETE FROM oxleaf_role_assignments WHERE id = $1",
            vec![uuid(id.as_uuid())],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Whether a user with this `email_key` exists.
pub(crate) async fn email_key_taken(tx: &mut Tx, key: &str) -> Result<bool, Error> {
    let row = tx
        .framework()
        .fetch_optional(
            "SELECT id FROM oxleaf_users WHERE email_key = $1",
            vec![Bind::from(key)],
        )
        .await
        .map_err(database)?;
    Ok(row.is_some())
}

/// The columns of a [`UserRecord`], times as their fixed-width text.
fn user_columns(b: Backend) -> String {
    format!(
        "id, name, email, email_key, password_hash, admin_language, theme, status, {}, version, {}, {}",
        b.time_column("last_sign_in_at"),
        b.time_column("created_at"),
        b.time_column("updated_at"),
    )
}

fn user_record(row: &Row) -> Result<UserRecord, Error> {
    let text = |column: &str| row.text(column).map_err(database);
    let parse = |column: &str, value: String| {
        Error::from(StorageError::Database {
            message: format!("oxleaf_users.{column} holds an unknown value {value:?}"),
        })
    };
    let admin_language = text("admin_language")?;
    let theme = text("theme")?;
    let status = text("status")?;
    Ok(UserRecord {
        id: UserId::from_uuid(row.uuid("id").map_err(database)?).map_err(|_| {
            Error::from(StorageError::Database {
                message: "oxleaf_users.id holds the nil UUID".to_owned(),
            })
        })?,
        name: text("name")?,
        email: text("email")?,
        email_key: text("email_key")?,
        password_hash: row.opt_text("password_hash").map_err(database)?,
        admin_language: admin_language
            .parse()
            .map_err(|_| parse("admin_language", admin_language.clone()))?,
        theme: theme.parse().map_err(|_| parse("theme", theme.clone()))?,
        status: status
            .parse()
            .map_err(|_| parse("status", status.clone()))?,
        last_sign_in_at: row.opt_time("last_sign_in_at").map_err(database)?,
        version: u64::try_from(row.int("version").map_err(database)?).unwrap_or(0),
        created_at: row.time("created_at").map_err(database)?,
        updated_at: row.time("updated_at").map_err(database)?,
    })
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
    let sql = format!(
        "SELECT {} FROM oxleaf_users WHERE id = $1",
        user_columns(exec.backend())
    );
    let row = exec
        .fetch_optional(&sql, vec![uuid(id.as_uuid())])
        .await
        .map_err(database)?;
    row.as_ref().map(user_record).transpose()
}

/// The user with this `email_key`, if any.
pub(crate) async fn find_user_by_email_key(
    tx: &mut Tx,
    key: &str,
) -> Result<Option<UserRecord>, Error> {
    let sql = format!(
        "SELECT {} FROM oxleaf_users WHERE email_key = $1",
        user_columns(tx.framework().backend())
    );
    let row = tx
        .framework()
        .fetch_optional(&sql, vec![Bind::from(key)])
        .await
        .map_err(database)?;
    row.as_ref().map(user_record).transpose()
}

/// The role assignments of a user, ordered by role, site group and site handle (the stored rows
/// have no order of their own), on any `Exec`: inside a `Tx` (`tx.framework()`), or on committed
/// state (`storage::Reader`).
pub(crate) async fn assignments_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Vec<RoleAssignment>, Error> {
    let sql = format!(
        "SELECT id, role, site_group, site, {} FROM oxleaf_role_assignments WHERE user_id = $1 \
         ORDER BY role, site_group, site",
        exec.backend().json_column("panels"),
    );
    let rows = exec
        .fetch_all(&sql, vec![uuid(user.as_uuid())])
        .await
        .map_err(database)?;
    rows.iter().map(assignment_record).collect()
}

/// A row of `oxleaf_role_assignments` with the columns `id`, `role`, `site_group`, `site` and
/// `panels`.
fn assignment_record(row: &Row) -> Result<RoleAssignment, Error> {
    let id = AssignmentId::from_uuid(row.uuid("id").map_err(database)?).map_err(|_| {
        Error::from(StorageError::Database {
            message: "oxleaf_role_assignments.id holds the nil UUID".to_owned(),
        })
    })?;
    let scope = match row.opt_text("site").map_err(database)? {
        Some(site) => Scope::Site(site),
        None => Scope::SiteGroup(row.text("site_group").map_err(database)?),
    };
    let panels = match row.opt_json("panels").map_err(database)? {
        None => PanelLimit::All,
        Some(value) => serde_json::from_value(value).map_err(|error| {
            Error::from(StorageError::Database {
                message: format!("oxleaf_role_assignments.panels: {error}"),
            })
        })?,
    };
    Ok(RoleAssignment {
        id,
        role: row.text("role").map_err(database)?,
        scope,
        panels,
    })
}

/// The status of a user, if the user exists, on any `Exec`: what the dispatcher checks before it
/// runs anything for the user (docs/spec/architecture.md 5.10).
pub(crate) async fn user_status_in(
    exec: &mut Exec<'_>,
    id: UserId,
) -> Result<Option<UserStatus>, Error> {
    let row = exec
        .fetch_optional(
            "SELECT status FROM oxleaf_users WHERE id = $1",
            vec![uuid(id.as_uuid())],
        )
        .await
        .map_err(database)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let status = row.text("status").map_err(database)?;
    status.parse().map(Some).map_err(|_| {
        Error::from(StorageError::Database {
            message: format!("oxleaf_users.status holds an unknown value {status:?}"),
        })
    })
}

/// The name of a user, if the user exists: what a record written now stores beside its actor.
pub(crate) async fn user_name(tx: &mut Tx, id: UserId) -> Result<Option<String>, Error> {
    let row = tx
        .framework()
        .fetch_optional(
            "SELECT name FROM oxleaf_users WHERE id = $1",
            vec![uuid(id.as_uuid())],
        )
        .await
        .map_err(database)?;
    row.map(|row| row.text("name").map_err(database))
        .transpose()
}

/// Stores the pending invitation of a user, replacing an earlier one (one per user, 11.1).
pub(crate) async fn replace_invitation(
    tx: &mut Tx,
    id: uuid::Uuid,
    user: UserId,
    token_hash: &str,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<(), Error> {
    tx.framework()
        .execute(
            "DELETE FROM oxleaf_invitations WHERE user_id = $1",
            vec![uuid(user.as_uuid())],
        )
        .await
        .map_err(database)?;
    let mut exec = tx.framework();
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_invitations (id, user_id, token_hash, created_at, expires_at) \
         VALUES ($1, $2, $3, {}, {})",
        b.time_param(4),
        b.time_param(5),
    );
    exec.execute(
        &sql,
        vec![
            uuid(id),
            uuid(user.as_uuid()),
            Bind::from(token_hash),
            Bind::Time(Some(created_at)),
            Bind::Time(Some(expires_at)),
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
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_ui_state (user_id, last_site, sidebar_collapsed, recent_leaves) \
         VALUES ($1, $2, {}, {}) \
         ON CONFLICT (user_id) DO UPDATE SET last_site = excluded.last_site",
        b.bool_literal(false),
        b.json_param(3),
    );
    exec.execute(
        &sql,
        vec![
            uuid(user.as_uuid()),
            Bind::from(site),
            Bind::Json(Some("[]".to_owned())),
        ],
    )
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

/// Creates the UI state of a user with the defaults, when it has none: no last used site, the
/// sidebar open, no recent leaf.
pub(crate) async fn ensure_ui_state(tx: &mut Tx, user: UserId) -> Result<(), Error> {
    let mut exec = tx.framework();
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_ui_state (user_id, last_site, sidebar_collapsed, recent_leaves) \
         VALUES ($1, NULL, {}, {}) ON CONFLICT (user_id) DO NOTHING",
        b.bool_literal(false),
        b.json_param(2),
    );
    exec.execute(
        &sql,
        vec![uuid(user.as_uuid()), Bind::Json(Some("[]".to_owned()))],
    )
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
    let b = exec.backend();
    let sql = format!(
        "SELECT u.last_site, u.sidebar_collapsed, {} FROM oxleaf_ui_state u \
         WHERE u.user_id = $1{}",
        b.json_column("u.recent_leaves"),
        b.for_update_of("u"),
    );
    let Some(row) = exec
        .fetch_optional(&sql, vec![uuid(user.as_uuid())])
        .await
        .map_err(database)?
    else {
        return Ok(None);
    };
    let recent = row.json("recent_leaves").map_err(database)?;
    let recent_leaves = serde_json::from_value(recent).map_err(|error| {
        Error::from(StorageError::Database {
            message: format!("oxleaf_ui_state.recent_leaves: {error}"),
        })
    })?;
    Ok(Some(UiStateRecord {
        last_site: row.opt_text("last_site").map_err(database)?,
        sidebar_collapsed: row.bool("sidebar_collapsed").map_err(database)?,
        recent_leaves,
    }))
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
    let b = exec.backend();
    let sql = format!(
        "UPDATE oxleaf_ui_state SET last_site = $2, sidebar_collapsed = {}, recent_leaves = {} \
         WHERE user_id = $1",
        b.bool_literal(state.sidebar_collapsed),
        b.json_param(3),
    );
    exec.execute(
        &sql,
        vec![
            uuid(user.as_uuid()),
            Bind::from(state.last_site.clone()),
            Bind::Json(Some(recent)),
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
    at: DateTime<Utc>,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "UPDATE oxleaf_users SET last_sign_in_at = {} WHERE id = $1",
        exec.backend().time_param(2)
    );
    exec.execute(&sql, vec![uuid(user.as_uuid()), Bind::Time(Some(at))])
        .await
        .map_err(database)?;
    Ok(())
}

/// Replaces a user's password hash. The user's version, `updated_at` and `updated_by_*` stay: a
/// password change is not a versioned change (11.6).
pub(crate) async fn set_password_hash(
    tx: &mut Tx,
    user: UserId,
    password_hash: &str,
) -> Result<(), Error> {
    tx.framework()
        .execute(
            "UPDATE oxleaf_users SET password_hash = $2 WHERE id = $1",
            vec![uuid(user.as_uuid()), Bind::from(password_hash)],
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
    password_hash: &str,
    at: DateTime<Utc>,
) -> Result<bool, Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "UPDATE oxleaf_users SET password_hash = $2, status = 'active', version = version + 1, \
         updated_at = {}, updated_by_kind = 'user', updated_by_user_id = id, \
         updated_by_token_id = NULL, updated_by_name = name, updated_by_token_name = NULL \
         WHERE id = $1 AND status = 'invited'",
        exec.backend().time_param(3)
    );
    let changed = exec
        .execute(
            &sql,
            vec![
                uuid(user.as_uuid()),
                Bind::from(password_hash),
                Bind::Time(Some(at)),
            ],
        )
        .await
        .map_err(database)?;
    Ok(changed == 1)
}

// --- What the reads of users, roles and the session return (actions.md 8.3, 11.6, 11.10, 12.12) ---

/// Every user, in no particular order, on any `Exec`; the reads order them.
pub(crate) async fn users_in(exec: &mut Exec<'_>) -> Result<Vec<UserRecord>, Error> {
    let sql = format!("SELECT {} FROM oxleaf_users", user_columns(exec.backend()));
    let rows = exec.fetch_all(&sql, Vec::new()).await.map_err(database)?;
    rows.iter().map(user_record).collect()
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
    let sql = format!(
        "SELECT id, user_id, role, site_group, site, {} FROM oxleaf_role_assignments",
        exec.backend().json_column("panels"),
    );
    let rows = exec.fetch_all(&sql, Vec::new()).await.map_err(database)?;
    rows.iter()
        .map(|row| {
            let user = UserId::from_uuid(row.uuid("user_id").map_err(database)?).map_err(|_| {
                Error::from(StorageError::Database {
                    message: "oxleaf_role_assignments.user_id holds the nil UUID".to_owned(),
                })
            })?;
            Ok(StoredAssignment {
                user,
                site_group: row.text("site_group").map_err(database)?,
                assignment: assignment_record(row)?,
            })
        })
        .collect()
}

/// The actor of the last versioned change of a user (`updated_by_*`, 11.1), with the names it had
/// then; `None` for an unknown user.
pub(crate) async fn updated_by_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<ActorRef>, Error> {
    let row = exec
        .fetch_optional(
            "SELECT updated_by_kind, updated_by_user_id, updated_by_token_id, updated_by_name, \
             updated_by_token_name FROM oxleaf_users WHERE id = $1",
            vec![uuid(user.as_uuid())],
        )
        .await
        .map_err(database)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let corrupt = |message: String| Error::from(StorageError::Database { message });
    let kind = row.text("updated_by_kind").map_err(database)?;
    let id = |column: &str| row.opt_uuid(column).map_err(database);
    Ok(Some(ActorRef {
        kind: ActorKind::from_wire(&kind).ok_or_else(|| {
            corrupt(format!(
                "oxleaf_users.updated_by_kind holds an unknown value {kind:?}"
            ))
        })?,
        user: id("updated_by_user_id")?
            .map(|id| {
                UserId::from_uuid(id).map_err(|_| {
                    corrupt("oxleaf_users.updated_by_user_id holds the nil UUID".to_owned())
                })
            })
            .transpose()?,
        name: row.opt_text("updated_by_name").map_err(database)?,
        token: id("updated_by_token_id")?
            .map(|id| {
                TokenId::from_uuid(id).map_err(|_| {
                    corrupt("oxleaf_users.updated_by_token_id holds the nil UUID".to_owned())
                })
            })
            .transpose()?,
        token_name: row.opt_text("updated_by_token_name").map_err(database)?,
    }))
}

/// The pending invitation of a user, `(created_at, expires_at)`, if one is stored.
pub(crate) async fn invitation_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<(DateTime<Utc>, DateTime<Utc>)>, Error> {
    let b = exec.backend();
    let sql = format!(
        "SELECT {}, {} FROM oxleaf_invitations WHERE user_id = $1",
        b.time_column("created_at"),
        b.time_column("expires_at"),
    );
    let row = exec
        .fetch_optional(&sql, vec![uuid(user.as_uuid())])
        .await
        .map_err(database)?;
    row.map(|row| {
        Ok((
            row.time("created_at").map_err(database)?,
            row.time("expires_at").map_err(database)?,
        ))
    })
    .transpose()
}

/// The stored UI state of a user, if any, on any `Exec`, without a lock.
pub(crate) async fn ui_state_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<UiStateRecord>, Error> {
    let sql = format!(
        "SELECT last_site, sidebar_collapsed, {} FROM oxleaf_ui_state WHERE user_id = $1",
        exec.backend().json_column("recent_leaves"),
    );
    let Some(row) = exec
        .fetch_optional(&sql, vec![uuid(user.as_uuid())])
        .await
        .map_err(database)?
    else {
        return Ok(None);
    };
    let recent = row.json("recent_leaves").map_err(database)?;
    let recent_leaves = serde_json::from_value(recent).map_err(|error| {
        Error::from(StorageError::Database {
            message: format!("oxleaf_ui_state.recent_leaves: {error}"),
        })
    })?;
    Ok(Some(UiStateRecord {
        last_site: row.opt_text("last_site").map_err(database)?,
        sidebar_collapsed: row.bool("sidebar_collapsed").map_err(database)?,
        recent_leaves,
    }))
}

// --- Invitations and password resets (11.5, 11.6) -------------------------------------------------

/// A pending invitation or password reset with what its flow needs of its user.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TokenRecord {
    pub(crate) user: UserId,
    pub(crate) expires_at: DateTime<Utc>,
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
    let b = tx.framework().backend();
    let sql = format!(
        "SELECT t.user_id, {}, u.status, u.name, u.email, u.email_key FROM {} t \
         JOIN oxleaf_users u ON u.id = t.user_id WHERE t.token_hash = $1{}",
        b.time_column("t.expires_at"),
        table.name(),
        if lock {
            b.for_update_of("t")
        } else {
            String::new()
        },
    );
    let row = tx
        .framework()
        .fetch_optional(&sql, vec![Bind::from(token_hash)])
        .await
        .map_err(database)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let corrupt = |message: String| Error::from(StorageError::Database { message });
    let status = row.text("status").map_err(database)?;
    Ok(Some(TokenRecord {
        user: UserId::from_uuid(row.uuid("user_id").map_err(database)?)
            .map_err(|_| corrupt(format!("{}.user_id holds the nil UUID", table.name())))?,
        expires_at: row.time("expires_at").map_err(database)?,
        status: status.parse().map_err(|_| {
            corrupt(format!(
                "oxleaf_users.status holds an unknown value {status:?}"
            ))
        })?,
        name: row.text("name").map_err(database)?,
        email: row.text("email").map_err(database)?,
        email_key: row.text("email_key").map_err(database)?,
    }))
}

/// Stores a password reset token of a user, by its hash.
pub(crate) async fn insert_password_reset(
    tx: &mut Tx,
    id: uuid::Uuid,
    user: UserId,
    token_hash: &str,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_password_resets (id, user_id, token_hash, created_at, expires_at) \
         VALUES ($1, $2, $3, {}, {})",
        b.time_param(4),
        b.time_param(5),
    );
    exec.execute(
        &sql,
        vec![
            uuid(id),
            uuid(user.as_uuid()),
            Bind::from(token_hash),
            Bind::Time(Some(created_at)),
            Bind::Time(Some(expires_at)),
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
            vec![uuid(user.as_uuid())],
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
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) last_active_at: DateTime<Utc>,
    pub(crate) status: UserStatus,
}

/// Stores a new session, started and last active at `at`. The secret is stored only as its hash.
pub(crate) async fn insert_session(
    tx: &mut Tx,
    id: SessionId,
    user: UserId,
    secret_hash: &str,
    at: DateTime<Utc>,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let b = exec.backend();
    let sql = format!(
        "INSERT INTO oxleaf_sessions (id, user_id, secret_hash, created_at, last_active_at) \
         VALUES ($1, $2, $3, {}, {})",
        b.time_param(4),
        b.time_param(5),
    );
    exec.execute(
        &sql,
        vec![
            uuid(id.as_uuid()),
            uuid(user.as_uuid()),
            Bind::from(secret_hash),
            Bind::Time(Some(at)),
            Bind::Time(Some(at)),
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
    let b = tx.framework().backend();
    let sql = format!(
        "SELECT s.id, s.user_id, {}, {}, u.status FROM oxleaf_sessions s \
         JOIN oxleaf_users u ON u.id = s.user_id WHERE s.secret_hash = $1",
        b.time_column("s.created_at"),
        b.time_column("s.last_active_at"),
    );
    let row = tx
        .framework()
        .fetch_optional(&sql, vec![Bind::from(secret_hash)])
        .await
        .map_err(database)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let corrupt = |message: &str| {
        Error::from(StorageError::Database {
            message: message.to_owned(),
        })
    };
    let status = row.text("status").map_err(database)?;
    Ok(Some(SessionRecord {
        id: SessionId::from_uuid(row.uuid("id").map_err(database)?)
            .map_err(|_| corrupt("oxleaf_sessions.id holds the nil UUID"))?,
        user: UserId::from_uuid(row.uuid("user_id").map_err(database)?)
            .map_err(|_| corrupt("oxleaf_sessions.user_id holds the nil UUID"))?,
        created_at: row.time("created_at").map_err(database)?,
        last_active_at: row.time("last_active_at").map_err(database)?,
        status: status.parse().map_err(|_| {
            corrupt(&format!(
                "oxleaf_users.status holds an unknown value {status:?}"
            ))
        })?,
    }))
}

/// Sets the time of a session's last request.
pub(crate) async fn touch_session(
    tx: &mut Tx,
    id: SessionId,
    at: DateTime<Utc>,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "UPDATE oxleaf_sessions SET last_active_at = {} WHERE id = $1",
        exec.backend().time_param(2)
    );
    exec.execute(&sql, vec![uuid(id.as_uuid()), Bind::Time(Some(at))])
        .await
        .map_err(database)?;
    Ok(())
}

/// Deletes one session; returns how many rows went (0 or 1).
pub(crate) async fn delete_session(tx: &mut Tx, id: SessionId) -> Result<u64, Error> {
    tx.framework()
        .execute(
            "DELETE FROM oxleaf_sessions WHERE id = $1",
            vec![uuid(id.as_uuid())],
        )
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
                vec![uuid(user.as_uuid())],
            )
            .await
            .map_err(database),
        Some(keep) => exec
            .execute(
                "DELETE FROM oxleaf_sessions WHERE user_id = $1 AND id <> $2",
                vec![uuid(user.as_uuid()), uuid(keep.as_uuid())],
            )
            .await
            .map_err(database),
    }
}

// --- Throttles (11.4) ----------------------------------------------------------------------------

/// A row of `oxleaf_throttles`: when its window started and how many hits it counted since.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ThrottleRecord {
    pub(crate) window_started_at: DateTime<Utc>,
    pub(crate) count: u32,
}

/// The throttle row of a key, if any. On Postgres the read locks the row until the transaction
/// ends, so two attempts for one key count one after the other; on SQLite the transaction holds
/// the database's write lock already.
pub(crate) async fn throttle(tx: &mut Tx, key: &str) -> Result<Option<ThrottleRecord>, Error> {
    let b = tx.framework().backend();
    let sql = format!(
        "SELECT {}, CAST(t.\"count\" AS BIGINT) AS hits FROM oxleaf_throttles t \
         WHERE t.\"key\" = $1{}",
        b.time_column("t.window_started_at"),
        b.for_update_of("t"),
    );
    let row = tx
        .framework()
        .fetch_optional(&sql, vec![Bind::from(key)])
        .await
        .map_err(database)?;
    row.map(|row| {
        Ok(ThrottleRecord {
            window_started_at: row.time("window_started_at").map_err(database)?,
            count: u32::try_from(row.int("hits").map_err(database)?).unwrap_or(0),
        })
    })
    .transpose()
}

/// Counts the first hit of a key that had no row: a window that starts at `at`. A row that
/// another transaction stored meanwhile counts one hit more instead.
pub(crate) async fn insert_throttle(
    tx: &mut Tx,
    key: &str,
    at: DateTime<Utc>,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "INSERT INTO oxleaf_throttles (\"key\", window_started_at, \"count\") VALUES ($1, {}, 1) \
         ON CONFLICT (\"key\") DO UPDATE SET \"count\" = oxleaf_throttles.\"count\" + 1",
        exec.backend().time_param(2)
    );
    exec.execute(&sql, vec![Bind::from(key), Bind::Time(Some(at))])
        .await
        .map_err(database)?;
    Ok(())
}

/// Starts a new window at `at` with one hit, for a key whose earlier window ended.
pub(crate) async fn restart_throttle(
    tx: &mut Tx,
    key: &str,
    at: DateTime<Utc>,
) -> Result<(), Error> {
    let mut exec = tx.framework();
    let sql = format!(
        "UPDATE oxleaf_throttles SET window_started_at = {}, \"count\" = 1 WHERE \"key\" = $1",
        exec.backend().time_param(2)
    );
    exec.execute(&sql, vec![Bind::from(key), Bind::Time(Some(at))])
        .await
        .map_err(database)?;
    Ok(())
}

/// Counts one more hit in the current window of a key.
pub(crate) async fn count_throttle(tx: &mut Tx, key: &str) -> Result<(), Error> {
    tx.framework()
        .execute(
            "UPDATE oxleaf_throttles SET \"count\" = \"count\" + 1 WHERE \"key\" = $1",
            vec![Bind::from(key)],
        )
        .await
        .map_err(database)?;
    Ok(())
}

/// Removes the row of a key.
pub(crate) async fn delete_throttle(tx: &mut Tx, key: &str) -> Result<(), Error> {
    tx.framework()
        .execute(
            "DELETE FROM oxleaf_throttles WHERE \"key\" = $1",
            vec![Bind::from(key)],
        )
        .await
        .map_err(database)?;
    Ok(())
}
