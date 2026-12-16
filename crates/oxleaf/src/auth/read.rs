//! The reads of users, roles and the session: `user_list` and `user_get` ("Reads"), `role_list` and
//! `role_get`, and `session_get`.
//!
//! The four user and role reads need the install-wide capability `users.manage` and are for users
//! only. The capability does not depend on the target, so it is checked before the target is looked
//! up. They read the auth tables through `storage::Reader` on the default connection: committed
//! state, or the state of a framework transaction their task runs in.
//!
//! `session_get` is the signed-in user's own read: it needs the session context that the
//! transport sets after `oxleaf::auth::authenticate` resolved the request's session (see
//! `ReadCx::session`); without one, or for another user's session, it is `Unauthenticated`.
//!
//! Users are listed by name, compared without case first, then by the name as written, then by
//! `email_key`, in Rust, so the order is the same on both databases.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize, Serializer};

use super::store::{self, UserRecord};
use super::{
    AccessSummary, AdminLanguage, Capability, LeafAction, PanelLimit, RecentLeaf, RoleAssignment,
    Scope, Theme, UserStatus,
};
use crate::action::{Actor, Error, ErrorKind, Handle, Permission, Read, ReadCx, ReadMeta};
use crate::audit::ActorRef;
use crate::id::{LeafId, UserId};
use crate::query::Page;

/// What the user and role reads need to be listed and to run.
const USERS_MANAGE: &[Permission] = &[Permission::Capability(Capability::UsersManage)];

/// The page size of `user_list` when the input leaves it out.
const PER_PAGE: u32 = 50;

/// The largest page size `user_list` takes.
const MAX_PER_PAGE: u32 = 100;

/// The input of `user_list`: one page of users, ordered by name and then by `email_key`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserList {
    /// A case-insensitive substring of the name or the email.
    #[serde(default)]
    pub q: Option<String>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
    /// 50 when absent; at most 100.
    #[serde(default)]
    #[schemars(range(min = 1, max = 100))]
    pub per_page: Option<u32>,
}

/// The input of `user_get`: one user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserGet {
    /// The user's identifier.
    pub user: UserId,
}

/// The input of `role_list`: no fields (`{}`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct RoleList {}

/// The input of `role_get`: one role, by its handle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoleGet {
    /// The role's handle.
    pub role: Handle,
}

/// The input of `session_get`: no fields (`{}`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct SessionGet {}

/// A user as `user_list` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UserSummary {
    /// The user's identifier.
    pub id: UserId,
    /// The user's name.
    pub name: String,
    /// As entered.
    pub email: String,
    /// Where the user stands: `invited`, `active` or `deactivated`.
    pub status: UserStatus,
    /// The language of the admin for the user.
    pub admin_language: AdminLanguage,
    /// The time of the user's last sign-in; `null` for a user who never signed in.
    #[serde(serialize_with = "opt_wire_time")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub last_sign_in_at: Option<Timestamp>,
    /// Covers the name, the status and the role assignments.
    #[schemars(range(min = 1))]
    pub version: u64,
    /// Ordered by role, site group and site handle; a group scope before the sites of the group.
    pub assignments: Vec<RoleAssignment>,
}

/// A user as `user_get` returns it: the members of [`UserSummary`], the last versioned change and,
/// for an invited user, the pending invitation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UserDetail {
    /// The user's identifier.
    pub id: UserId,
    /// The user's name.
    pub name: String,
    /// As entered.
    pub email: String,
    /// Where the user stands: `invited`, `active` or `deactivated`.
    pub status: UserStatus,
    /// The language of the admin for the user.
    pub admin_language: AdminLanguage,
    /// The time of the user's last sign-in; `null` for a user who never signed in.
    #[serde(serialize_with = "opt_wire_time")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub last_sign_in_at: Option<Timestamp>,
    /// Covers the name, the status and the role assignments.
    #[schemars(range(min = 1))]
    pub version: u64,
    /// Ordered by role, site group and site handle; a group scope before the sites of the group.
    pub assignments: Vec<RoleAssignment>,
    /// The time of the last versioned change.
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub updated_at: Timestamp,
    /// Who made the last versioned change, with the names stored then.
    pub updated_by: ActorRef,
    /// The pending invitation of an `invited` user; `null` for every other user.
    pub invitation: Option<InvitationInfo>,
}

/// The pending invitation of an invited user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct InvitationInfo {
    /// When the invitation (or its last resend) was sent.
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub sent_at: Timestamp,
    /// When the invitation expires.
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub expires_at: Timestamp,
    /// The app clock's now is at or past `expires_at`.
    pub expired: bool,
}

/// What `role_list` returns: `{ items }`, the registered roles in registration order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct RoleItems {
    /// The registered roles, in registration order.
    pub items: Vec<RoleSummary>,
}

/// One role of `role_list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct RoleSummary {
    /// The role's handle.
    pub handle: String,
    /// In the reader's admin language: the declared label, else the English one, else the
    /// humanized handle.
    pub label: String,
    /// In the reader's admin language, else English; `null` when none is declared.
    pub description: Option<String>,
    /// The distinct users, of any status, who hold at least one assignment with the role.
    pub user_count: u64,
}

/// What `role_get` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct RoleDetail {
    /// The role's handle.
    pub handle: String,
    /// In the reader's admin language: the declared label, else the English one, else the
    /// humanized handle.
    pub label: String,
    /// In the reader's admin language, else English; `null` when none is declared.
    pub description: Option<String>,
    /// `view` included when the role allows any leaf action, in declaration order.
    pub leaf_actions: Vec<LeafAction>,
    /// In declaration order.
    pub capabilities: Vec<Capability>,
    /// One entry per assignment with the role, ordered by user name, then `email_key`, then the
    /// scope (site group handle, then site handle).
    pub assigned_to: Vec<RoleHolder>,
}

/// One assignment of a role, as `role_get` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct RoleHolder {
    /// The identifier of the user who holds the assignment.
    pub user: UserId,
    /// The user's name.
    pub name: String,
    /// Where the assignment applies.
    pub scope: Scope,
    /// The panels the assignment's leaf actions are limited to.
    pub panels: PanelLimit,
}

/// What `session_get` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct SessionView {
    /// The signed-in user.
    pub user: SessionUser,
    /// The user's stored admin UI state.
    pub ui_state: UiStateView,
    /// What the user may access.
    pub access: AccessSummary,
}

/// The signed-in user of [`SessionView`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct SessionUser {
    /// The user's identifier.
    pub id: UserId,
    /// The user's name.
    pub name: String,
    /// The user's email address, as entered.
    pub email: String,
    /// The language of the admin for the user.
    pub admin_language: AdminLanguage,
    /// The colour theme of the admin for the user.
    pub theme: Theme,
    /// The handles of the roles the user holds through any assignment, sorted: the roles the
    /// admin's role assignment editor offers.
    pub roles: Vec<String>,
}

/// The UI state of [`SessionView`]: without stored state, no last used site, the sidebar open and
/// no recent leaf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UiStateView {
    /// The handle of the site the user last used; `null` when none is stored.
    pub last_site: Option<String>,
    /// Whether the admin sidebar is collapsed; `false` when nothing is stored.
    pub sidebar_collapsed: bool,
    /// Newest first, at most 5; a leaf in the trash, purged or no longer viewable by the user on
    /// that site is left out.
    pub recent_leaves: Vec<RecentLeaf>,
}

/// `user_list`: a page of users.
impl Read for UserList {
    type Output = Page<UserSummary>;
    const META: ReadMeta = ReadMeta {
        name: "user_list",
        struct_name: "UserList",
        title: "List users",
        description: "Lists the admin users ordered by name, 50 per page by default, with their \
                      status and role assignments; q matches part of a name or an email. Needs \
                      the capability users.manage.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<Page<UserSummary>, Error> {
        let page = self.page.unwrap_or(1);
        if page == 0 {
            return Err(Error::invalid_input(
                "/page",
                "range",
                "The page starts at 1.",
            ));
        }
        let per_page = self.per_page.unwrap_or(PER_PAGE);
        if per_page == 0 || per_page > MAX_PER_PAGE {
            return Err(Error::invalid_input(
                "/per_page",
                "range",
                format!("per_page is from 1 to {MAX_PER_PAGE}."),
            ));
        }
        users_manage(cx).await?;
        let mut exec = cx.reader().exec();
        let q = self.q.as_deref().map(str::trim).unwrap_or_default();
        let needle = q.to_lowercase();
        let mut users: Vec<UserRecord> = store::users_in(&mut exec)
            .await?
            .into_iter()
            .filter(|user| {
                needle.is_empty()
                    || user.name.to_lowercase().contains(&needle)
                    || user.email.to_lowercase().contains(&needle)
            })
            .collect();
        users.sort_by(|a, b| by_name(&a.name, &a.email_key, &b.name, &b.email_key));
        let total = u64::try_from(users.len()).unwrap_or(u64::MAX);
        let offset =
            usize::try_from(u64::from(page - 1) * u64::from(per_page)).unwrap_or(usize::MAX);
        let mut assignments = assignments_by_user(&mut exec).await?;
        let items = users
            .into_iter()
            .skip(offset)
            .take(usize::try_from(per_page).unwrap_or(usize::MAX))
            .map(|user| {
                let held = assignments.remove(&user.id).unwrap_or_default();
                summary(user, held)
            })
            .collect();
        Ok(Page {
            items,
            total,
            page,
            per_page,
        })
    }
}

/// `user_get`: one user with the last versioned change and the pending invitation.
impl Read for UserGet {
    type Output = UserDetail;
    const META: ReadMeta = ReadMeta {
        name: "user_get",
        struct_name: "UserGet",
        title: "Get a user",
        description: "Returns one admin user with status, version, role assignments, the last \
                      change and, for an invited user, the pending invitation. Needs the \
                      capability users.manage.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<UserDetail, Error> {
        users_manage(cx).await?;
        let mut exec = cx.reader().exec();
        let not_found = || Error::not_found("user", self.user.to_string());
        let user = store::find_user_in(&mut exec, self.user)
            .await?
            .ok_or_else(not_found)?;
        let updated_by = store::updated_by_in(&mut exec, self.user)
            .await?
            .ok_or_else(not_found)?;
        let invitation = if user.status == UserStatus::Invited {
            store::invitation_in(&mut exec, self.user)
                .await?
                .map(|(sent_at, expires_at)| InvitationInfo {
                    sent_at,
                    expires_at,
                    expired: cx.now() >= expires_at,
                })
        } else {
            None
        };
        let held = assignments_by_user(&mut exec)
            .await?
            .remove(&self.user)
            .unwrap_or_default();
        let updated_at = user.updated_at;
        let UserSummary {
            id,
            name,
            email,
            status,
            admin_language,
            last_sign_in_at,
            version,
            assignments,
        } = summary(user, held);
        Ok(UserDetail {
            id,
            name,
            email,
            status,
            admin_language,
            last_sign_in_at,
            version,
            assignments,
            updated_at,
            updated_by,
            invitation,
        })
    }
}

/// `role_list`: the registered roles with their holder counts.
impl Read for RoleList {
    type Output = RoleItems;
    const META: ReadMeta = ReadMeta {
        name: "role_list",
        struct_name: "RoleList",
        title: "List roles",
        description: "Lists the roles defined in code, in registration order, with the number of \
                      users who hold each. Needs the capability users.manage.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<RoleItems, Error> {
        users_manage(cx).await?;
        let language = reader_language(cx).await?;
        let mut holders: BTreeMap<String, HashSet<UserId>> = BTreeMap::new();
        for held in store::all_assignments_in(&mut cx.reader().exec()).await? {
            holders
                .entry(held.assignment.role)
                .or_default()
                .insert(held.user);
        }
        let items = cx
            .reader()
            .shared()
            .roles
            .iter()
            .map(|role| RoleSummary {
                handle: role.handle().to_owned(),
                label: role.label(language),
                description: role.description(language).map(str::to_owned),
                user_count: holders
                    .get(role.handle())
                    .map_or(0, |users| u64::try_from(users.len()).unwrap_or(u64::MAX)),
            })
            .collect();
        Ok(RoleItems { items })
    }
}

/// `role_get`: one role with its leaf actions, capabilities and holders.
impl Read for RoleGet {
    type Output = RoleDetail;
    const META: ReadMeta = ReadMeta {
        name: "role_get",
        struct_name: "RoleGet",
        title: "Get a role",
        description: "Returns one role defined in code with its leaf actions, its capabilities \
                      and the users who hold it, with scope and panels. Needs the capability \
                      users.manage.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<RoleDetail, Error> {
        users_manage(cx).await?;
        let roles = &cx.reader().shared().roles;
        let role = roles
            .get(&self.role)
            .ok_or_else(|| Error::not_found("role", self.role.as_str()))?;
        let language = reader_language(cx).await?;
        let mut exec = cx.reader().exec();
        let users: HashMap<UserId, UserRecord> = store::users_in(&mut exec)
            .await?
            .into_iter()
            .map(|user| (user.id, user))
            .collect();
        let mut held: Vec<(&UserRecord, store::StoredAssignment)> =
            store::all_assignments_in(&mut exec)
                .await?
                .into_iter()
                .filter(|held| held.assignment.role == role.handle())
                .filter_map(|held| Some((users.get(&held.user)?, held)))
                .collect();
        held.sort_by(|(a, a_held), (b, b_held)| {
            by_name(&a.name, &a.email_key, &b.name, &b.email_key)
                .then_with(|| by_scope(a_held, b_held))
        });
        Ok(RoleDetail {
            handle: role.handle().to_owned(),
            label: role.label(language),
            description: role.description(language).map(str::to_owned),
            leaf_actions: role.leaf_actions().to_vec(),
            capabilities: role.capabilities().to_vec(),
            assigned_to: held
                .into_iter()
                .map(|(user, held)| RoleHolder {
                    user: user.id,
                    name: user.name.clone(),
                    scope: held.assignment.scope,
                    panels: held.assignment.panels,
                })
                .collect(),
        })
    }
}

/// `session_get`: the signed-in user, their UI state and what they may access.
impl Read for SessionGet {
    type Output = SessionView;
    const META: ReadMeta = ReadMeta {
        name: "session_get",
        struct_name: "SessionGet",
        title: "Get the session",
        description: "Returns the signed-in user with admin language and theme, the stored UI \
                      state and the sites, panels, leaf actions and capabilities the user holds.",
        needs: &[Permission::SelfService],
        user_only: true,
        cli: false,
        mcp: false,
    };

    async fn run(self, cx: &ReadCx<'_>) -> Result<SessionView, Error> {
        let principal = cx.principal();
        let Actor::User { user } = *principal.actor() else {
            return Err(super::session::no_session());
        };
        // The principal's own session: the one the transport authenticated for this request.
        if !cx.session().is_some_and(|session| session.user == user) {
            return Err(super::session::no_session());
        }
        let mut exec = cx.reader().exec();
        let Some(record) = store::find_user_in(&mut exec, user).await? else {
            return Err(super::session::no_session());
        };
        let stored = store::ui_state_in(&mut exec, user).await?;
        let (last_site, sidebar_collapsed, recent) = match stored {
            Some(state) => (
                state.last_site,
                state.sidebar_collapsed,
                state.recent_leaves,
            ),
            None => (None, false, Vec::new()),
        };
        let leaves: Vec<LeafId> = recent.iter().map(|entry| entry.leaf).collect();
        let in_tree: HashSet<LeafId> = crate::storage::trash_marks(&mut exec, &leaves)
            .await
            .map_err(Error::from)?
            .into_iter()
            .filter(|(_, trashed_in)| trashed_in.is_none())
            .map(|(leaf, _)| leaf)
            .collect();
        let mut recent_leaves = Vec::with_capacity(recent.len());
        for entry in recent {
            if !in_tree.contains(&entry.leaf) {
                continue;
            }
            match cx
                .access()
                .leaf(principal, LeafAction::View, entry.leaf, &entry.site)
                .await
            {
                Ok(()) => recent_leaves.push(entry),
                Err(error) if error.kind == ErrorKind::PermissionDenied => {}
                Err(error) => return Err(error),
            }
        }
        let mut roles: Vec<String> = store::assignments_in(&mut exec, record.id)
            .await?
            .into_iter()
            .map(|assignment| assignment.role)
            .collect();
        roles.dedup();
        Ok(SessionView {
            user: SessionUser {
                id: record.id,
                name: record.name,
                email: record.email,
                admin_language: record.admin_language,
                theme: record.theme,
                roles,
            },
            ui_state: UiStateView {
                last_site,
                sidebar_collapsed,
                recent_leaves,
            },
            access: cx.access().summary(principal).await,
        })
    }
}

/// The capability check of the user and role reads, before any target is looked up.
async fn users_manage(cx: &ReadCx<'_>) -> Result<(), Error> {
    cx.access()
        .capability(cx.principal(), Capability::UsersManage, None)
        .await
}

/// The admin language of the reading user, in which role labels and descriptions are given;
/// English for the `system` actor.
async fn reader_language(cx: &ReadCx<'_>) -> Result<&'static str, Error> {
    let user = match *cx.principal().actor() {
        Actor::User { user } | Actor::Token { owner: user, .. } => user,
        Actor::System | Actor::Extension { .. } => return Ok(AdminLanguage::En.as_str()),
    };
    Ok(store::find_user_in(&mut cx.reader().exec(), user)
        .await?
        .map_or(AdminLanguage::En, |user| user.admin_language)
        .as_str())
}

/// The order of users: by name compared without case, then by the name as written, then by
/// `email_key`.
fn by_name(a_name: &str, a_key: &str, b_name: &str, b_key: &str) -> Ordering {
    a_name
        .to_lowercase()
        .cmp(&b_name.to_lowercase())
        .then_with(|| a_name.cmp(b_name))
        .then_with(|| a_key.cmp(b_key))
}

/// The order of a user's assignments: by site group handle, then site handle (a group scope
/// first).
fn by_scope(a: &store::StoredAssignment, b: &store::StoredAssignment) -> Ordering {
    a.site_group
        .cmp(&b.site_group)
        .then_with(|| site_of(&a.assignment).cmp(&site_of(&b.assignment)))
}

fn site_of(assignment: &RoleAssignment) -> Option<&str> {
    match &assignment.scope {
        Scope::SiteGroup(_) => None,
        Scope::Site(site) => Some(site),
    }
}

/// Every stored assignment by user, each user's ordered by role, site group and site handle.
async fn assignments_by_user(
    exec: &mut crate::storage::Exec<'_>,
) -> Result<HashMap<UserId, Vec<store::StoredAssignment>>, Error> {
    let mut by_user: HashMap<UserId, Vec<store::StoredAssignment>> = HashMap::new();
    for held in store::all_assignments_in(exec).await? {
        by_user.entry(held.user).or_default().push(held);
    }
    for held in by_user.values_mut() {
        held.sort_by(|a, b| {
            a.assignment
                .role
                .cmp(&b.assignment.role)
                .then_with(|| by_scope(a, b))
        });
    }
    Ok(by_user)
}

/// The list item of a user.
fn summary(user: UserRecord, held: Vec<store::StoredAssignment>) -> UserSummary {
    UserSummary {
        id: user.id,
        name: user.name,
        email: user.email,
        status: user.status,
        admin_language: user.admin_language,
        last_sign_in_at: user.last_sign_in_at,
        version: user.version,
        assignments: held.into_iter().map(|held| held.assignment).collect(),
    }
}

/// A time in its JSON form.
pub(super) fn wire_time<S: Serializer>(at: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&crate::time::wire(*at))
}

/// An optional time as an RFC 3339 UTC string or `null`.
#[allow(
    clippy::ref_option,
    reason = "the signature serde's `serialize_with` attribute calls"
)]
pub(super) fn opt_wire_time<S: Serializer>(
    at: &Option<Timestamp>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match at {
        Some(at) => wire_time(at, serializer),
        None => serializer.serialize_none(),
    }
}

/// The admin language of a user; English when the user is unknown.
///
/// # Errors
///
/// The storage errors of the read.
pub(crate) async fn admin_language_of(
    runtime: &crate::action::Runtime,
    user: UserId,
) -> Result<&'static str, Error> {
    Ok(store::find_user_in(&mut runtime.reader.exec(), user)
        .await?
        .map_or(AdminLanguage::En, |user| user.admin_language)
        .as_str())
}

/// The actors an audit log filters by: every user by name (`kind` `user`, `label` the name), then
/// each user's agent tokens in that order (`kind` `token`, `label` "{token} ({owner})"), newest
/// first per user. Needs the capability `audit.view`. Two queries, whatever the number of users:
/// the users, then every token.
///
/// # Errors
///
/// `PermissionDenied` without `audit.view`; the storage errors of the read.
pub(crate) async fn audit_actors(
    runtime: &crate::action::Runtime,
    principal: &crate::action::Principal,
) -> Result<Vec<serde_json::Value>, Error> {
    runtime
        .access
        .capability(principal, Capability::AuditView, None)
        .await?;
    let mut exec = runtime.reader.exec();
    let mut users = store::users_in(&mut exec).await?;
    users.sort_by(|a, b| by_name(&a.name, &a.email_key, &b.name, &b.email_key));
    let mut items: Vec<serde_json::Value> = users
        .iter()
        .map(|user| serde_json::json!({ "value": user.id, "label": user.name, "kind": "user" }))
        .collect();
    let mut tokens: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
    for token in super::token::list_all_in(&mut exec).await? {
        tokens.entry(token.owner).or_default().push(token);
    }
    for user in &users {
        for token in tokens.remove(&user.id).unwrap_or_default() {
            items.push(serde_json::json!({
                "value": token.id,
                "label": format!("{} ({})", token.name, user.name),
                "kind": "token",
            }));
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn users_are_ordered_by_name_without_case_then_by_email_key() {
        let mut users = vec![
            ("zoe", "zoe@b.test"),
            ("Ada", "ada@b.test"),
            ("ada", "ada@a.test"),
            ("Ada", "ada@a.test"),
            ("Bob", "bob@a.test"),
        ];
        users.sort_by(|a, b| by_name(a.0, a.1, b.0, b.1));
        assert_eq!(
            users,
            [
                ("Ada", "ada@a.test"),
                ("Ada", "ada@b.test"),
                ("ada", "ada@a.test"),
                ("Bob", "bob@a.test"),
                ("zoe", "zoe@b.test"),
            ]
        );
    }

    #[test]
    fn the_inputs_without_fields_take_the_empty_object() {
        assert_eq!(
            serde_json::from_value::<RoleList>(json!({})).ok(),
            Some(RoleList {})
        );
        assert_eq!(
            serde_json::from_value::<SessionGet>(json!({})).ok(),
            Some(SessionGet {})
        );
        assert!(serde_json::from_value::<SessionGet>(json!({ "x": 1 })).is_err());
        assert!(serde_json::from_value::<RoleGet>(json!({ "role": "Not A Handle" })).is_err());
    }

    #[test]
    fn times_are_rfc_3339_utc_strings_and_absent_ones_null() {
        let invitation = InvitationInfo {
            sent_at: "2026-11-30T16:00:00Z".parse().expect("a time"),
            expires_at: "2026-12-07T16:00:00.250Z".parse().expect("a time"),
            expired: false,
        };
        assert_eq!(
            serde_json::to_value(invitation).expect("serializes"),
            json!({
                "sent_at": "2026-11-30T16:00:00Z",
                "expires_at": "2026-12-07T16:00:00.250Z",
                "expired": false
            })
        );
    }
}
