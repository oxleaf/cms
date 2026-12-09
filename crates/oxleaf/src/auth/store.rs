//! The rows of the auth tables, read into the crate-private models of `super::models` and written
//! with the framework's query builder. A write runs inside the scope of the operation's `Tx`
//! (`Tx::scope`), where the builder's statements join its transaction; a read runs on any `Exec`
//! inside that scope, or on the `storage::Reader` for committed state, each asking for the write
//! connection.
//!
//! Two statements stay raw SQL with typed binds, because the builder has no form for them: the
//! throttle's counting upsert that returns its row and the locked read of an invitation or reset
//! with its user (`FOR UPDATE OF`).
//!
//! These functions check nothing: the operations that call them (`provision`, sign-in, the
//! invitation and reset flows, the actions) own the rules.

use laravel::db::{Builder, FromRow, Row, Value, col, values};
use laravel::hash::PasswordHash;
use laravel::model::Model;
use laravel::time::Timestamp;

use super::models;
use super::{
    AdminLanguage, PanelLimit, RecentLeaf, RoleAssignment, Scope, SessionId, Theme, UserStatus,
};
use crate::action::Error;
use crate::audit::{ActorKind, ActorRef};
use crate::clock::truncate_to_millis;
use crate::id::{AssignmentId, UserId};
use crate::storage::{Exec, StorageError, Tx, database_error};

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

/// The trimmed, lowercased form of an email that identifies a user (`email_key`).
pub(crate) fn email_key(email: &str) -> String {
    email.trim().to_lowercase()
}

/// The builder on the table of `M`, on `exec`.
fn table<M: Model>(exec: &Exec<'_>) -> Result<Builder, Error> {
    Ok(exec.table(M::META.table)?)
}

/// The error of a failed statement: `Unavailable` for a busy database, else `Internal`.
fn query_error(error: laravel::Error) -> Error {
    Error::from(database_error(error))
}

/// `Internal` for a stored value that no Oxleaf write produces.
fn corrupt(message: String) -> Error {
    Error::from(StorageError::Database { message })
}

/// A text column of `oxleaf_users` parsed as its value.
fn parsed<T: std::str::FromStr>(column: &str, value: &str) -> Result<T, Error> {
    value.parse().map_err(|_| {
        corrupt(format!(
            "oxleaf_users.{column} holds an unknown value {value:?}"
        ))
    })
}

/// A time as every stored time is kept: to whole milliseconds.
fn ms(at: Timestamp) -> Timestamp {
    truncate_to_millis(at)
}

impl TryFrom<models::User> for UserRecord {
    type Error = Error;

    fn try_from(row: models::User) -> Result<UserRecord, Error> {
        Ok(UserRecord {
            admin_language: parsed("admin_language", &row.admin_language)?,
            theme: parsed("theme", &row.theme)?,
            status: parsed("status", &row.status)?,
            version: u64::try_from(row.version).unwrap_or(0),
            id: row.id,
            name: row.name,
            email: row.email,
            email_key: row.email_key,
            password_hash: row.password_hash,
            last_sign_in_at: row.last_sign_in_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

/// Inserts a user with `user.version`; `by` is the actor of that first version (`system` for
/// provisioning, the inviting actor for `InviteUser`). The password hash goes in as the Argon2id
/// string it holds.
pub(crate) async fn insert_user(
    tx: &mut Tx,
    user: &UserRecord,
    by: &ActorRef,
) -> Result<(), Error> {
    let row = values! {
        id: user.id,
        name: user.name.as_str(),
        email: user.email.as_str(),
        email_key: user.email_key.as_str(),
        password_hash: user.password_hash.clone(),
        admin_language: user.admin_language.as_str(),
        theme: user.theme.as_str(),
        status: user.status.as_str(),
        last_sign_in_at: user.last_sign_in_at.map(ms),
        version: i64::try_from(user.version).unwrap_or(i64::MAX),
        created_at: ms(user.created_at),
        updated_at: ms(user.updated_at),
        updated_by_kind: by.kind.as_str(),
        updated_by_user_id: by.user,
        updated_by_token_id: by.token,
        updated_by_name: by.name.as_deref(),
        updated_by_token_name: by.token_name.as_deref(),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::User>(&tx.framework())?
            .insert(row)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Inserts one role assignment of a user.
pub(crate) async fn insert_assignment(
    tx: &mut Tx,
    user: UserId,
    site_group: &str,
    assignment: &RoleAssignment,
    at: Timestamp,
) -> Result<(), Error> {
    let site = match &assignment.scope {
        Scope::SiteGroup(_) => None,
        Scope::Site(site) => Some(site.as_str()),
    };
    let panels = match &assignment.panels {
        PanelLimit::All => Value::Json(None),
        PanelLimit::Only(panels) => Value::json(panels),
    };
    let row = values! {
        id: assignment.id,
        user_id: user,
        role: assignment.role.as_str(),
        site_group: site_group,
        site: site,
        panels: panels,
        created_at: ms(at),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::Assignment>(&tx.framework())?
            .insert(row)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Writes the name, admin language, theme and status of `user` to its row, when the stored version
/// is still `expected_version`. With `versioned`, the change is a versioned one: the version grows
/// by 1, `updated_at` becomes the given time and `updated_by_*` name the given actor. Returns
/// false, changing nothing, when the stored version is another one (a concurrent writer committed
/// first); on Postgres the statement waits for such a writer's row lock.
pub(crate) async fn update_user(
    tx: &mut Tx,
    user: &UserRecord,
    expected_version: u64,
    versioned: Option<(&ActorRef, Timestamp)>,
) -> Result<bool, Error> {
    let mut changes = values! {
        name: user.name.as_str(),
        admin_language: user.admin_language.as_str(),
        theme: user.theme.as_str(),
        status: user.status.as_str(),
    };
    if let Some((by, at)) = versioned {
        changes = changes
            .set("version", col("version") + 1)
            .set("updated_at", ms(at))
            .set("updated_by_kind", by.kind.as_str())
            .set("updated_by_user_id", by.user)
            .set("updated_by_token_id", by.token)
            .set("updated_by_name", by.name.as_deref())
            .set("updated_by_token_name", by.token_name.as_deref());
    }
    let expected = i64::try_from(expected_version).unwrap_or(i64::MAX);
    let changed = tx
        .scope(async |tx| -> Result<u64, Error> {
            table::<models::User>(&tx.framework())?
                .filter(models::User::id.eq(user.id) & models::User::version.eq(expected))
                .update(changes)
                .await
                .map_err(query_error)
        })
        .await?;
    Ok(changed == 1)
}

/// Deletes one role assignment.
pub(crate) async fn delete_assignment(tx: &mut Tx, id: AssignmentId) -> Result<(), Error> {
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::Assignment>(&tx.framework())?
            .filter(models::Assignment::id.eq(id))
            .delete()
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Whether a user with this `email_key` exists.
pub(crate) async fn email_key_taken(tx: &mut Tx, key: &str) -> Result<bool, Error> {
    tx.scope(async |tx| -> Result<bool, Error> {
        table::<models::User>(&tx.framework())?
            .filter(models::User::email_key.eq(key))
            .exists()
            .await
            .map_err(query_error)
    })
    .await
}

/// The user with this identifier, if any.
pub(crate) async fn find_user(tx: &mut Tx, id: UserId) -> Result<Option<UserRecord>, Error> {
    tx.scope(async |tx| find_user_in(&mut tx.framework(), id).await)
        .await
}

/// [`find_user`] on any `Exec`: inside a `Tx`'s scope, or through the `storage::Reader`.
pub(crate) async fn find_user_in(
    exec: &mut Exec<'_>,
    id: UserId,
) -> Result<Option<UserRecord>, Error> {
    let row: Option<models::User> = table::<models::User>(exec)?
        .filter(models::User::id.eq(id))
        .first()
        .await
        .map_err(query_error)?;
    row.map(UserRecord::try_from).transpose()
}

/// The user with this `email_key`, if any.
pub(crate) async fn find_user_by_email_key(
    tx: &mut Tx,
    key: &str,
) -> Result<Option<UserRecord>, Error> {
    tx.scope(async |tx| -> Result<Option<UserRecord>, Error> {
        let row: Option<models::User> = table::<models::User>(&tx.framework())?
            .filter(models::User::email_key.eq(key))
            .first()
            .await
            .map_err(query_error)?;
        row.map(UserRecord::try_from).transpose()
    })
    .await
}

/// A stored role assignment as the module's type.
fn assignment(row: models::Assignment) -> RoleAssignment {
    RoleAssignment {
        id: row.id,
        role: row.role,
        scope: match row.site {
            Some(site) => Scope::Site(site),
            None => Scope::SiteGroup(row.site_group),
        },
        panels: match row.panels {
            None => PanelLimit::All,
            Some(panels) => PanelLimit::Only(panels.0),
        },
    }
}

/// [`assignments_in`] inside the scope of `tx`.
pub(crate) async fn assignments(tx: &mut Tx, user: UserId) -> Result<Vec<RoleAssignment>, Error> {
    tx.scope(async |tx| assignments_in(&mut tx.framework(), user).await)
        .await
}

/// The role assignments of a user, ordered by role, site group and site handle (the stored rows
/// have no order of their own), on any `Exec`: inside a `Tx`'s scope (`tx.framework()`), or on
/// committed state (`storage::Reader`).
pub(crate) async fn assignments_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Vec<RoleAssignment>, Error> {
    let rows: Vec<models::Assignment> = table::<models::Assignment>(exec)?
        .filter(models::Assignment::user_id.eq(user))
        .order_by(models::Assignment::role)
        .order_by(models::Assignment::site_group)
        .order_by(models::Assignment::site)
        .get()
        .await
        .map_err(query_error)?;
    Ok(rows.into_iter().map(assignment).collect())
}

/// The status of a user, if the user exists, on any `Exec`: what the dispatcher checks before it
/// runs anything for the user.
pub(crate) async fn user_status_in(
    exec: &mut Exec<'_>,
    id: UserId,
) -> Result<Option<UserStatus>, Error> {
    let status: Option<String> = table::<models::User>(exec)?
        .filter(models::User::id.eq(id))
        .value(models::User::status)
        .await
        .map_err(query_error)?;
    status.map(|status| parsed("status", &status)).transpose()
}

/// The name of a user, if the user exists: what a record written now stores beside its actor.
pub(crate) async fn user_name(tx: &mut Tx, id: UserId) -> Result<Option<String>, Error> {
    tx.scope(async |tx| -> Result<Option<String>, Error> {
        table::<models::User>(&tx.framework())?
            .filter(models::User::id.eq(id))
            .value(models::User::name)
            .await
            .map_err(query_error)
    })
    .await
}

/// Stores the pending invitation of a user, replacing an earlier one (one per user).
pub(crate) async fn replace_invitation(
    tx: &mut Tx,
    id: uuid::Uuid,
    user: UserId,
    token_hash: &str,
    created_at: Timestamp,
    expires_at: Timestamp,
) -> Result<(), Error> {
    let row = values! {
        id: id,
        user_id: user,
        token_hash: token_hash,
        created_at: ms(created_at),
        expires_at: ms(expires_at),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        let exec = tx.framework();
        table::<models::Invitation>(&exec)?
            .filter(models::Invitation::user_id.eq(user))
            .delete()
            .await
            .map_err(query_error)?;
        table::<models::Invitation>(&exec)?
            .insert(row)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The UI state of a user as `oxleaf_ui_state` stores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UiStateRecord {
    pub(crate) last_site: Option<String>,
    pub(crate) sidebar_collapsed: bool,
    /// Newest first, at most 5.
    pub(crate) recent_leaves: Vec<RecentLeaf>,
}

impl From<models::UiState> for UiStateRecord {
    fn from(row: models::UiState) -> UiStateRecord {
        UiStateRecord {
            last_site: row.last_site,
            sidebar_collapsed: row.sidebar_collapsed,
            recent_leaves: row.recent_leaves.0,
        }
    }
}

/// Sets the stored last used site of a user, creating the user's UI state with the sidebar open and
/// no recent leaf when it has none.
#[cfg(feature = "testing")]
pub(crate) async fn put_last_site(tx: &mut Tx, user: UserId, site: &str) -> Result<(), Error> {
    let row = values! {
        user_id: user,
        last_site: site,
        sidebar_collapsed: false,
        recent_leaves: Value::json(Vec::<RecentLeaf>::new()),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::UiState>(&tx.framework())?
            .upsert(row, ["user_id"], ["last_site"])
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Creates the UI state of a user with the defaults, when it has none: no last used site, the
/// sidebar open, no recent leaf.
pub(crate) async fn ensure_ui_state(tx: &mut Tx, user: UserId) -> Result<(), Error> {
    let row = values! {
        user_id: user,
        last_site: None::<&str>,
        sidebar_collapsed: false,
        recent_leaves: Value::json(Vec::<RecentLeaf>::new()),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::UiState>(&tx.framework())?
            .insert_or_ignore(row)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The UI state of a user, if stored; its row stays locked until the transaction ends on
/// Postgres (on SQLite the transaction holds the write lock already, and the builder leaves the
/// lock out).
pub(crate) async fn ui_state_for_update(
    tx: &mut Tx,
    user: UserId,
) -> Result<Option<UiStateRecord>, Error> {
    tx.scope(async |tx| -> Result<Option<UiStateRecord>, Error> {
        let row: Option<models::UiState> = table::<models::UiState>(&tx.framework())?
            .filter(models::UiState::user_id.eq(user))
            .lock_for_update()
            .first()
            .await
            .map_err(query_error)?;
        Ok(row.map(UiStateRecord::from))
    })
    .await
}

/// Stores the UI state of a user whose row exists.
pub(crate) async fn put_ui_state(
    tx: &mut Tx,
    user: UserId,
    state: &UiStateRecord,
) -> Result<(), Error> {
    let changes = values! {
        last_site: state.last_site.as_deref(),
        sidebar_collapsed: state.sidebar_collapsed,
        recent_leaves: Value::json(&state.recent_leaves),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::UiState>(&tx.framework())?
            .filter(models::UiState::user_id.eq(user))
            .update(changes)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Sets the time of a user's last sign-in. The user's version, `updated_at` and `updated_by_*`
/// stay: a sign-in is not a versioned change.
pub(crate) async fn set_last_sign_in(
    tx: &mut Tx,
    user: UserId,
    at: Timestamp,
) -> Result<(), Error> {
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::User>(&tx.framework())?
            .filter(models::User::id.eq(user))
            .update(values! { last_sign_in_at: ms(at) })
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Replaces a user's password hash with the Argon2id string it holds. The user's version,
/// `updated_at` and `updated_by_*` stay: a password change is not a versioned change.
pub(crate) async fn set_password_hash(
    tx: &mut Tx,
    user: UserId,
    password_hash: &PasswordHash,
) -> Result<(), Error> {
    let changes = values! { password_hash: password_hash.clone() };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::User>(&tx.framework())?
            .filter(models::User::id.eq(user))
            .update(changes)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Makes an invited user `active` with a password, as a change of the user themselves: the
/// version grows by 1, `updated_at` becomes `at`, and `updated_by_*` name the user. Returns false
/// when the user is no longer `invited`, and then changes nothing.
pub(crate) async fn activate_invited_user(
    tx: &mut Tx,
    user: UserId,
    password_hash: &PasswordHash,
    at: Timestamp,
) -> Result<bool, Error> {
    let changes = values! {
        password_hash: password_hash.clone(),
        status: UserStatus::Active.as_str(),
        version: col("version") + 1,
        updated_at: ms(at),
        updated_by_kind: ActorKind::User.as_str(),
        updated_by_user_id: col("id"),
        updated_by_token_id: Value::Uuid(None),
        updated_by_name: col("name"),
        updated_by_token_name: None::<&str>,
    };
    let changed = tx
        .scope(async |tx| -> Result<u64, Error> {
            table::<models::User>(&tx.framework())?
                .filter(
                    models::User::id.eq(user)
                        & models::User::status.eq(UserStatus::Invited.as_str()),
                )
                .update(changes)
                .await
                .map_err(query_error)
        })
        .await?;
    Ok(changed == 1)
}

/// Every user, in no particular order, on any `Exec`; the reads order them.
pub(crate) async fn users_in(exec: &mut Exec<'_>) -> Result<Vec<UserRecord>, Error> {
    let rows: Vec<models::User> = table::<models::User>(exec)?
        .get()
        .await
        .map_err(query_error)?;
    rows.into_iter().map(UserRecord::try_from).collect()
}

/// The users with these identifiers that exist, in no particular order, on any `Exec`; the callers
/// order them. An empty list reads nothing.
pub(crate) async fn users_among(
    exec: &mut Exec<'_>,
    ids: &[UserId],
) -> Result<Vec<UserRecord>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<models::User> = table::<models::User>(exec)?
        .filter(models::User::id.is_in(ids.iter().copied()))
        .get()
        .await
        .map_err(query_error)?;
    rows.into_iter().map(UserRecord::try_from).collect()
}

/// The `active` user with the earliest `created_at` who holds the role `administrator` on the site
/// group `site_group` itself (not limited to one of its sites), on equal times the one with the
/// lowest `email_key`, on any `Exec`.
pub(crate) async fn first_administrator_in(
    exec: &mut Exec<'_>,
    site_group: &str,
) -> Result<Option<UserId>, Error> {
    let administrators = table::<models::Assignment>(exec)?
        .select([models::Assignment::user_id])
        .filter(
            models::Assignment::role.eq("administrator")
                & models::Assignment::site_group.eq(site_group)
                & models::Assignment::site.is_null(),
        );
    table::<models::User>(exec)?
        .filter(
            models::User::status.eq(UserStatus::Active.as_str())
                & models::User::id.is_in(administrators),
        )
        .order_by(models::User::created_at)
        .order_by(models::User::email_key)
        .value(models::User::id)
        .await
        .map_err(query_error)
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
    let rows: Vec<models::Assignment> = table::<models::Assignment>(exec)?
        .get()
        .await
        .map_err(query_error)?;
    Ok(rows
        .into_iter()
        .map(|row| StoredAssignment {
            user: row.user_id,
            site_group: row.site_group.clone(),
            assignment: assignment(row),
        })
        .collect())
}

/// The actor of the last versioned change of a user (`updated_by_*`), with the names it had then,
/// read inside the scope of `tx`; `None` for an unknown user.
pub(crate) async fn updated_by(tx: &mut Tx, user: UserId) -> Result<Option<ActorRef>, Error> {
    tx.scope(async |tx| updated_by_in(&mut tx.framework(), user).await)
        .await
}

/// [`updated_by`] on any `Exec`.
pub(crate) async fn updated_by_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<ActorRef>, Error> {
    let row: Option<models::User> = table::<models::User>(exec)?
        .filter(models::User::id.eq(user))
        .first()
        .await
        .map_err(query_error)?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(ActorRef {
        namespace: None,
        kind: ActorKind::from_wire(&row.updated_by_kind).ok_or_else(|| {
            corrupt(format!(
                "oxleaf_users.updated_by_kind holds an unknown value {:?}",
                row.updated_by_kind
            ))
        })?,
        user: row.updated_by_user_id,
        name: row.updated_by_name,
        token: row.updated_by_token_id,
        token_name: row.updated_by_token_name,
    }))
}

/// The pending invitation of a user, `(created_at, expires_at)`, if one is stored.
pub(crate) async fn invitation_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<(Timestamp, Timestamp)>, Error> {
    let row: Option<models::Invitation> = table::<models::Invitation>(exec)?
        .filter(models::Invitation::user_id.eq(user))
        .first()
        .await
        .map_err(query_error)?;
    Ok(row.map(|row| (row.created_at, row.expires_at)))
}

/// The stored UI state of a user, if any, on any `Exec`, without a lock.
pub(crate) async fn ui_state_in(
    exec: &mut Exec<'_>,
    user: UserId,
) -> Result<Option<UiStateRecord>, Error> {
    let row: Option<models::UiState> = table::<models::UiState>(exec)?
        .filter(models::UiState::user_id.eq(user))
        .first()
        .await
        .map_err(query_error)?;
    Ok(row.map(UiStateRecord::from))
}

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
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(TokenRecord {
            user: row.try_get("user_id")?,
            expires_at: row.try_get("expires_at")?,
            status: status_of(row)?,
            name: row.try_get("name")?,
            email: row.try_get("email")?,
            email_key: row.try_get("email_key")?,
        })
    }
}

/// The `status` column of a row that joins `oxleaf_users`.
fn status_of(row: &Row) -> laravel::Result<UserStatus> {
    let status = row.try_get::<String>("status")?;
    status.parse().map_err(|_| {
        laravel::Error::msg(format!(
            "oxleaf_users.status holds an unknown value {status:?}"
        ))
    })
}

/// The table that holds the tokens of one flow.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TokenTable {
    Invitations,
    PasswordResets,
}

impl TokenTable {
    fn name(self) -> &'static str {
        match self {
            TokenTable::Invitations => models::Invitation::META.table,
            TokenTable::PasswordResets => models::PasswordReset::META.table,
        }
    }
}

/// The invitation or reset whose token has this hash, with its user, if any. With `lock`, the row
/// stays locked until the transaction ends on Postgres, so two attempts with one token run one
/// after the other and the second finds the row gone; on SQLite the transaction holds the
/// database's write lock already. The locked read is raw SQL: the builder locks every table of a
/// join and has no `FOR UPDATE OF`.
pub(crate) async fn find_token(
    tx: &mut Tx,
    table: TokenTable,
    token_hash: &str,
    lock: bool,
) -> Result<Option<TokenRecord>, Error> {
    tx.scope(async |tx| -> Result<Option<TokenRecord>, Error> {
        let mut exec = tx.framework();
        if lock {
            let sql = format!(
                "SELECT t.user_id, t.expires_at, u.status, u.name, u.email, u.email_key FROM {} t \
                 JOIN oxleaf_users u ON u.id = t.user_id WHERE t.token_hash = $1{}",
                table.name(),
                exec.backend().for_update_of("t"),
            );
            return exec
                .fetch_optional(&sql, vec![token_hash.into()])
                .await
                .map_err(Error::from);
        }
        exec.table(&format!("{} as t", table.name()))?
            .join(
                format!("{} as u", models::User::META.table),
                col("u.id").eq(col("t.user_id")),
            )
            .select([
                "t.user_id",
                "t.expires_at",
                "u.status",
                "u.name",
                "u.email",
                "u.email_key",
            ])
            .filter(col("t.token_hash").eq(token_hash))
            .first()
            .await
            .map_err(query_error)
    })
    .await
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
    let row = values! {
        id: id,
        user_id: user,
        token_hash: token_hash,
        created_at: ms(created_at),
        expires_at: ms(expires_at),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::PasswordReset>(&tx.framework())?
            .insert(row)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Deletes every token of a user in one table; returns how many rows went.
pub(crate) async fn delete_tokens_of(
    tx: &mut Tx,
    table: TokenTable,
    user: UserId,
) -> Result<u64, Error> {
    tx.scope(async |tx| -> Result<u64, Error> {
        tx.framework()
            .table(table.name())?
            .filter(col("user_id").eq(user))
            .delete()
            .await
            .map_err(query_error)
    })
    .await
}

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
    fn from_row(row: &Row) -> laravel::Result<Self> {
        Ok(SessionRecord {
            id: row.try_get("id")?,
            user: row.try_get("user_id")?,
            created_at: row.try_get("created_at")?,
            last_active_at: row.try_get("last_active_at")?,
            status: status_of(row)?,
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
    let row = values! {
        id: id,
        user_id: user,
        secret_hash: secret_hash,
        created_at: ms(at),
        last_active_at: ms(at),
    };
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::Session>(&tx.framework())?
            .insert(row)
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// The session whose secret has this hash, with its user's status, if any.
pub(crate) async fn find_session(
    tx: &mut Tx,
    secret_hash: &str,
) -> Result<Option<SessionRecord>, Error> {
    tx.scope(async |tx| -> Result<Option<SessionRecord>, Error> {
        tx.framework()
            .table(&format!("{} as s", models::Session::META.table))?
            .join(
                format!("{} as u", models::User::META.table),
                col("u.id").eq(col("s.user_id")),
            )
            .select([
                "s.id",
                "s.user_id",
                "s.created_at",
                "s.last_active_at",
                "u.status",
            ])
            .filter(col("s.secret_hash").eq(secret_hash))
            .first()
            .await
            .map_err(query_error)
    })
    .await
}

/// Sets the time of a session's last request.
pub(crate) async fn touch_session(tx: &mut Tx, id: SessionId, at: Timestamp) -> Result<(), Error> {
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::Session>(&tx.framework())?
            .filter(models::Session::id.eq(id))
            .update(values! { last_active_at: ms(at) })
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}

/// Deletes one session; returns how many rows went (0 or 1).
pub(crate) async fn delete_session(tx: &mut Tx, id: SessionId) -> Result<u64, Error> {
    tx.scope(async |tx| -> Result<u64, Error> {
        table::<models::Session>(&tx.framework())?
            .filter(models::Session::id.eq(id))
            .delete()
            .await
            .map_err(query_error)
    })
    .await
}

/// Deletes every session of a user except `keep`; returns how many rows went.
pub(crate) async fn delete_sessions_of(
    tx: &mut Tx,
    user: UserId,
    keep: Option<SessionId>,
) -> Result<u64, Error> {
    tx.scope(async |tx| -> Result<u64, Error> {
        table::<models::Session>(&tx.framework())?
            .filter(models::Session::user_id.eq(user))
            .when_some(keep, |query, keep| {
                query.filter(models::Session::id.ne(keep))
            })
            .delete()
            .await
            .map_err(query_error)
    })
    .await
}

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
/// atomically on both databases, so concurrent attempts each get a count of their own. It is raw
/// SQL: the builder's upsert returns no row.
pub(crate) async fn count_attempt(
    exec: &mut Exec<'_>,
    key: &str,
    now: Timestamp,
    ended_by: Timestamp,
) -> Result<ThrottleRecord, Error> {
    let rows: Vec<(Timestamp, i64)> = exec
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
        .map_err(Error::from)?;
    let (window_started_at, hits) = rows.into_iter().next().ok_or_else(|| {
        corrupt("counting an attempt in oxleaf_throttles returned no row".to_owned())
    })?;
    Ok(ThrottleRecord {
        window_started_at,
        count: u32::try_from(hits).unwrap_or(u32::MAX),
    })
}

/// Removes the row of a key.
pub(crate) async fn delete_throttle(tx: &mut Tx, key: &str) -> Result<(), Error> {
    tx.scope(async |tx| -> Result<(), Error> {
        table::<models::Throttle>(&tx.framework())?
            .filter(models::Throttle::throttle_key.eq(key))
            .delete()
            .await
            .map_err(query_error)?;
        Ok(())
    })
    .await
}
