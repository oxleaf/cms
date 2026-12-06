//! The user actions (docs/spec/editorial-access.md 11.6, docs/spec/actions.md 6.8): `InviteUser`,
//! `ResendInvitation`, `UpdateUser`, `DeactivateUser` and `ReactivateUser`.
//!
//! All five are for users only (an agent token is refused before anything else, actions.md 2.3
//! rule 2) and need the install-wide capability `users.manage`, which does not depend on the
//! target and is therefore checked before the target is looked up (actions.md 4.4 item 6). The
//! no-escalation rule of 12.8 applies as each action states it: `InviteUser` checks every
//! assignment of its input, `UpdateUser` every assignment it adds or removes, `DeactivateUser`
//! and `ReactivateUser` every assignment the target holds.
//!
//! The steps follow the order of actions.md 4.4: `PermissionDenied` and `NotFound` in
//! `authorize`; then in `validate` `StaleVersion`, `InvalidInput` for handles that are not
//! registered, `ValidationFailed` for the form rules, and the `Conflict`s of the business rules.
//! Mails are handed to the mailer inside the action's transaction, in the recipient's language
//! (11.8); a failed hand-off is `Unavailable` and the dispatcher rolls everything back.
//!
//! The user's version covers the name, the status and the role assignments (11.6): only a change
//! of one of them grows it and records its actor in `updated_by_*`.

use std::collections::HashSet;

use laravel::time::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::mail::{self, Recipient};
use super::provision::{self, ProvisionUser};
use super::store::{self, UserRecord};
use super::{
    AdminLanguage, AssignmentInput, Capability, RoleAssignment, Scope, UserStatus, session,
};
use crate::action::events::{
    InvitationResent, UserDeactivated, UserInvited, UserReactivated, UserUpdated,
};
use crate::action::{
    Action, ActionCx, ActionMeta, Actor, AuditDraft, AuditTargetDraft, ContentEvent, Error,
    ErrorData, ErrorKind, EventMeta, Outcome, Permission, actor_ref, time_text,
};
use crate::audit::{ActorRef, TargetKind};
use crate::id::{AssignmentId, UserId};
use crate::site::SiteRegistry;
use crate::storage::{Tx, Version};

/// What the user actions need to be listed (actions.md 6.11).
const USERS_MANAGE: &[Permission] = &[Permission::Capability(Capability::UsersManage)];

/// An invitation works for 7 days after it was sent (11.6).
pub(crate) const INVITATION_LIFETIME: SignedDuration = SignedDuration::from_hours(7 * 24);

// --- Inputs --------------------------------------------------------------------------------------

/// Invites a new admin user (editorial-access.md 11.6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InviteUser {
    /// The user's name: 1 to 120 characters after trimming.
    pub name: String,
    /// The user's email address; no other user may have it.
    pub email: String,
    /// The language of the admin and of the invitation mail.
    #[serde(default)]
    pub admin_language: AdminLanguage,
    /// The role assignments: at least one.
    pub assignments: Vec<AssignmentInput>,
}

/// Mails a new invitation to an invited user; the previous one stops working (11.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResendInvitation {
    /// The invited user.
    pub user: UserId,
}

/// Changes a user's name, admin language or role assignments (11.6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateUser {
    /// The user to change.
    pub user: UserId,
    /// The user's version this change is based on.
    pub base_version: Version,
    /// The new name: 1 to 120 characters after trimming.
    #[serde(default)]
    pub name: Option<String>,
    /// The new admin language.
    #[serde(default)]
    pub admin_language: Option<AdminLanguage>,
    /// The new role assignments; they replace the whole list.
    #[serde(default)]
    pub assignments: Option<Vec<AssignmentInput>>,
}

/// Deactivates a user: every session ends and the user's agent tokens stop working (11.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeactivateUser {
    /// The user to deactivate.
    pub user: UserId,
}

/// Reactivates a deactivated user (11.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReactivateUser {
    /// The user to reactivate.
    pub user: UserId,
}

// --- Outputs -------------------------------------------------------------------------------------

/// The output of `InviteUser`, `UpdateAccount` and `ChangePassword`: the user the action changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UserResult {
    pub user: UserId,
}

/// The output of `ResendInvitation`: the user and when the new invitation expires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct InvitationResult {
    pub user: UserId,
    #[serde(serialize_with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub expires_at: Timestamp,
}

/// The output of `UpdateUser`: the user and its version after the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UserVersionResult {
    pub user: UserId,
    pub version: Version,
}

/// The output of `DeactivateUser` and `ReactivateUser`: the user and its status after the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct UserStatusResult {
    pub user: UserId,
    pub status: UserStatus,
}

// --- InviteUser ----------------------------------------------------------------------------------

impl Action for InviteUser {
    type Output = UserResult;
    const META: ActionMeta = ActionMeta {
        name: "InviteUser",
        wire_name: "user_invite",
        audit_code: "user_invited",
        event: "UserInvited",
        title: "Invite a user",
        description: "Creates an admin user with status invited and the given role assignments, \
                      and mails the user an invitation link that works for 7 days. Needs \
                      users.manage, and every assignment must be one the actor holds.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        users_manage(cx).await?;
        for assignment in &self.assignments {
            cx.access().assignable(cx.principal(), assignment).await?;
        }
        Ok(())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let shared = cx.tx().shared();
        provision::resolve(&self.assignments, &shared)?;
        let mut problems = Vec::new();
        problems.extend(provision::name_problem(self.name.trim()));
        if let Err(problem) = provision::email_check(cx.tx(), &self.email).await? {
            problems.push(problem);
        }
        problems.extend(provision::assignment_problems(&self.assignments));
        if problems.is_empty() {
            Ok(())
        } else {
            Err(provision::form_failed(problems))
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<UserResult>, Error> {
        let now = cx.now();
        let actor = *cx.principal().actor();
        let by = actor_ref(cx.tx(), actor).await?;
        let created = provision::create(
            cx.tx(),
            ProvisionUser {
                id: None,
                name: self.name,
                email: self.email,
                admin_language: self.admin_language,
                password: None,
                status: UserStatus::Invited,
                assignments: self.assignments,
                last_sign_in_at: None,
            },
            &by,
            now,
        )
        .await?;
        let token = provision::replace_invitation(
            cx.tx(),
            created.id,
            None,
            now,
            now + INVITATION_LIFETIME,
        )
        .await?;
        mail::send_invitation(
            cx.tx(),
            Recipient {
                email: &created.email,
                name: &created.name,
                language: self.admin_language,
            },
            &token,
        )
        .await?;
        let audit = user_audit(
            created.id,
            &created.name,
            json!({ "email": created.email, "assignments": created.assignments }),
        );
        let event = UserInvited {
            meta: meta::<Self>(cx),
            user: created.id,
        };
        Ok(Outcome::changed(
            UserResult { user: created.id },
            audit,
            vec![Box::new(event)],
        ))
    }
}

// --- ResendInvitation ----------------------------------------------------------------------------

impl Action for ResendInvitation {
    type Output = InvitationResult;
    const META: ActionMeta = ActionMeta {
        name: "ResendInvitation",
        wire_name: "invitation_resend",
        audit_code: "user_invited",
        event: "InvitationResent",
        title: "Resend an invitation",
        description: "Mails an invited user a new invitation link that works for 7 days; the \
                      previous link stops working. Needs users.manage.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        users_manage(cx).await?;
        target(cx.tx(), self.user).await.map(|_| ())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let user = target(cx.tx(), self.user).await?;
        if user.status == UserStatus::Invited {
            Ok(())
        } else {
            Err(conflict("not_invited", "The user is not invited."))
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<InvitationResult>, Error> {
        let now = cx.now();
        let user = target(cx.tx(), self.user).await?;
        let expires_at = now + INVITATION_LIFETIME;
        let token = provision::replace_invitation(cx.tx(), user.id, None, now, expires_at).await?;
        mail::send_invitation(cx.tx(), Recipient::from(&user), &token).await?;
        let audit = user_audit(user.id, &user.name, json!({ "resend": true }));
        let event = InvitationResent {
            meta: meta::<Self>(cx),
            user: user.id,
        };
        Ok(Outcome::changed(
            InvitationResult {
                user: user.id,
                expires_at: crate::clock::truncate_to_millis(expires_at),
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}

// --- UpdateUser ----------------------------------------------------------------------------------

impl Action for UpdateUser {
    type Output = UserVersionResult;
    const META: ActionMeta = ActionMeta {
        name: "UpdateUser",
        wire_name: "user_update",
        audit_code: "user_updated",
        event: "UserUpdated",
        title: "Update a user",
        description: "Changes a user's name, admin language or role assignments at the user's \
                      current version; assignments replace the whole list. Needs users.manage, \
                      and every assignment added or removed must be one the actor holds.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        users_manage(cx).await?;
        let user = target(cx.tx(), self.user).await?;
        if let Some(wanted) = &self.assignments {
            let stored = held(cx.tx(), user.id).await?;
            // Every assignment that is added or removed must be assignable (12.8).
            let added = wanted.iter().filter(|a| !stored.iter().any(|s| same(a, s)));
            let removed = stored.iter().filter(|s| !wanted.iter().any(|a| same(a, s)));
            for assignment in added.chain(removed) {
                cx.access().assignable(cx.principal(), assignment).await?;
            }
        }
        Ok(())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let user = target(cx.tx(), self.user).await?;
        if user.version != self.base_version.get() {
            return Err(stale(cx.tx(), &user, self.base_version).await);
        }
        let shared = cx.tx().shared();
        let resolved = self
            .assignments
            .as_deref()
            .map(|assignments| provision::resolve(assignments, &shared))
            .transpose()?;
        let mut problems = Vec::new();
        if let Some(name) = &self.name {
            problems.extend(provision::name_problem(name.trim()));
        }
        if let Some(assignments) = &self.assignments {
            problems.extend(provision::assignment_problems(assignments));
        }
        if !problems.is_empty() {
            return Err(provision::form_failed(problems));
        }
        let after = match resolved {
            Some(resolved) => resolved.into_iter().map(|(_, a)| a).collect(),
            None => held(cx.tx(), user.id).await?,
        };
        last_administrator(cx.tx(), user.id, user.status, &after).await
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<UserVersionResult>, Error> {
        let mut user = target(cx.tx(), self.user).await?;
        let stored = store::assignments(cx.tx(), user.id).await?;
        let before: Vec<AssignmentInput> = stored.iter().map(input_of).collect();
        let shared = cx.tx().shared();
        let resolved = self
            .assignments
            .as_deref()
            .map(|assignments| provision::resolve(assignments, &shared))
            .transpose()?;

        let mut changed: Vec<&'static str> = Vec::new();
        let new_name = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| *name != user.name);
        if let Some(name) = new_name {
            user.name = name.to_owned();
            changed.push("name");
        }
        if let Some(language) = self.admin_language.filter(|l| *l != user.admin_language) {
            user.admin_language = language;
            changed.push("admin_language");
        }
        let assignments_change = resolved.filter(|resolved| {
            resolved.len() != before.len()
                || resolved
                    .iter()
                    .any(|(_, a)| !before.iter().any(|b| same(a, b)))
        });
        if assignments_change.is_some() {
            changed.push("assignments");
        }
        let version = Version::new(user.version).unwrap_or(Version::FIRST);
        if changed.is_empty() {
            // No given value differs from the stored one (actions.md 6.8).
            return Ok(Outcome::unchanged(UserVersionResult {
                user: user.id,
                version,
            }));
        }

        // The version covers the name and the assignments, not the admin language (11.6).
        let versioned = new_name.is_some() || assignments_change.is_some();
        let now = cx.now();
        let by = changer(cx, &user).await?;
        write(
            cx.tx(),
            &user,
            self.base_version,
            versioned.then_some((&by, now)),
        )
        .await?;
        if let Some(resolved) = assignments_change {
            for kept in &stored {
                if !resolved.iter().any(|(_, a)| same(a, &input_of(kept))) {
                    store::delete_assignment(cx.tx(), kept.id).await?;
                }
            }
            for (site_group, assignment) in resolved {
                if !before.iter().any(|b| same(&assignment, b)) {
                    let added = RoleAssignment {
                        id: AssignmentId::new(),
                        role: assignment.role,
                        scope: assignment.scope,
                        panels: assignment.panels,
                    };
                    store::insert_assignment(cx.tx(), user.id, &site_group, &added, now).await?;
                }
            }
        }
        let sites = &shared.sites;
        let after = held(cx.tx(), user.id).await?;
        let audit = user_audit(
            user.id,
            &user.name,
            json!({
                "changed": changed,
                "assignments_before": ordered(before, sites),
                "assignments_after": ordered(after, sites),
            }),
        );
        let event = UserUpdated {
            meta: meta::<Self>(cx),
            user: user.id,
        };
        let version = if versioned {
            Version::new(user.version + 1).unwrap_or(version)
        } else {
            version
        };
        Ok(Outcome::changed(
            UserVersionResult {
                user: user.id,
                version,
            },
            audit,
            vec![Box::new(event)],
        ))
    }
}

// --- DeactivateUser and ReactivateUser -----------------------------------------------------------

impl Action for DeactivateUser {
    type Output = UserStatusResult;
    const META: ActionMeta = ActionMeta {
        name: "DeactivateUser",
        wire_name: "user_deactivate",
        audit_code: "user_deactivated",
        event: "UserDeactivated",
        title: "Deactivate a user",
        description: "Deactivates a user: every session of the user ends and the user's agent \
                      tokens stop working. Needs users.manage, and the actor must hold every \
                      assignment the user holds.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: true,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        status_change_allowed(cx, self.user).await
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let user = target(cx.tx(), self.user).await?;
        if matches!(*cx.principal().actor(), Actor::User { user: actor } if actor == user.id) {
            return Err(conflict(
                "self_deactivation",
                "A user cannot deactivate themselves.",
            ));
        }
        if user.status == UserStatus::Deactivated {
            return Err(conflict(
                "already_deactivated",
                "The user is deactivated already.",
            ));
        }
        let assignments = held(cx.tx(), user.id).await?;
        last_administrator(cx.tx(), user.id, UserStatus::Deactivated, &assignments).await
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<UserStatusResult>, Error> {
        let mut user = target(cx.tx(), self.user).await?;
        let base = Version::new(user.version).unwrap_or(Version::FIRST);
        user.status = UserStatus::Deactivated;
        let now = cx.now();
        let by = changer(cx, &user).await?;
        write(cx.tx(), &user, base, Some((&by, now))).await?;
        session::end_sessions(cx.tx(), user.id).await?;
        status_outcome::<Self>(cx, &user, |meta, user| {
            Box::new(UserDeactivated { meta, user })
        })
    }
}

impl Action for ReactivateUser {
    type Output = UserStatusResult;
    const META: ActionMeta = ActionMeta {
        name: "ReactivateUser",
        wire_name: "user_reactivate",
        audit_code: "user_reactivated",
        event: "UserReactivated",
        title: "Reactivate a user",
        description: "Reactivates a deactivated user: active again when the user has a password, \
                      else invited. Needs users.manage, and the actor must hold every assignment \
                      the user holds.",
        needs: USERS_MANAGE,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        status_change_allowed(cx, self.user).await
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let user = target(cx.tx(), self.user).await?;
        if user.status == UserStatus::Deactivated {
            Ok(())
        } else {
            Err(conflict("not_deactivated", "The user is not deactivated."))
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<UserStatusResult>, Error> {
        let mut user = target(cx.tx(), self.user).await?;
        let base = Version::new(user.version).unwrap_or(Version::FIRST);
        user.status = if user.password_hash.is_some() {
            UserStatus::Active
        } else {
            UserStatus::Invited
        };
        let now = cx.now();
        let by = changer(cx, &user).await?;
        write(cx.tx(), &user, base, Some((&by, now))).await?;
        status_outcome::<Self>(cx, &user, |meta, user| {
            Box::new(UserReactivated { meta, user })
        })
    }
}

/// The authorization of `DeactivateUser` and `ReactivateUser`: `users.manage`, the user exists,
/// and the actor can assign every assignment the user holds (12.8).
async fn status_change_allowed(cx: &mut ActionCx<'_>, user: UserId) -> Result<(), Error> {
    users_manage(cx).await?;
    let user = target(cx.tx(), user).await?;
    for assignment in held(cx.tx(), user.id).await? {
        cx.access().assignable(cx.principal(), &assignment).await?;
    }
    Ok(())
}

/// The outcome of a status change: the new status, an audit entry without details and the event.
fn status_outcome<A: Action>(
    cx: &ActionCx<'_>,
    user: &UserRecord,
    event: impl FnOnce(EventMeta, UserId) -> Box<dyn ContentEvent>,
) -> Result<Outcome<UserStatusResult>, Error> {
    Ok(Outcome::changed(
        UserStatusResult {
            user: user.id,
            status: user.status,
        },
        user_audit(user.id, &user.name, json!({})),
        vec![event(meta::<A>(cx), user.id)],
    ))
}

// --- Shared steps --------------------------------------------------------------------------------

/// The capability check of the user actions, before any target is looked up.
async fn users_manage(cx: &ActionCx<'_>) -> Result<(), Error> {
    cx.access()
        .capability(cx.principal(), Capability::UsersManage, None)
        .await
}

/// The user an action names; `NotFound` (resource `user`) when there is none.
pub(super) async fn target(tx: &mut Tx, user: UserId) -> Result<UserRecord, Error> {
    store::find_user(tx, user)
        .await?
        .ok_or_else(|| Error::not_found("user", user.to_string()))
}

/// The assignments a user holds, as inputs name them.
async fn held(tx: &mut Tx, user: UserId) -> Result<Vec<AssignmentInput>, Error> {
    Ok(store::assignments(tx, user)
        .await?
        .iter()
        .map(input_of)
        .collect())
}

/// A stored assignment as an input names it.
fn input_of(assignment: &RoleAssignment) -> AssignmentInput {
    AssignmentInput {
        role: assignment.role.clone(),
        scope: assignment.scope.clone(),
        panels: assignment.panels.clone(),
    }
}

/// Whether two assignments are equal in role, scope and panels (11.6).
fn same(a: &AssignmentInput, b: &AssignmentInput) -> bool {
    a.same_as(b)
}

/// Assignments in the order the reads give them: by role, site group and site handle, a group
/// scope before the sites of the group.
fn ordered(mut assignments: Vec<AssignmentInput>, sites: &SiteRegistry) -> Vec<AssignmentInput> {
    let key = |a: &AssignmentInput| {
        let (group, site) = match &a.scope {
            Scope::SiteGroup(group) => (group.clone(), None),
            Scope::Site(site) => (
                sites
                    .group_of(site)
                    .map_or_else(String::new, |group| group.handle().to_owned()),
                Some(site.clone()),
            ),
        };
        (a.role.clone(), group, site)
    };
    assignments.sort_by_key(key);
    assignments
}

/// Rule 4 of `UpdateUser` (11.6), which `DeactivateUser` applies too: after the change, with
/// `user`'s status and assignments as given, at least one `active` user holds `users.manage`,
/// through an assignment of a registered role.
///
/// The rule protects the last holder (its reason is `last_administrator`): a change is refused
/// when it takes `users.manage` from the last active user who holds it. A change in an app where
/// no active user held it before (the test schemas `ActionLab` and `HarnessMini`, whose role with
/// `users.manage` is assigned to nobody) takes nothing away and is not refused.
async fn last_administrator(
    tx: &mut Tx,
    user: UserId,
    status: UserStatus,
    assignments: &[AssignmentInput],
) -> Result<(), Error> {
    let roles = tx.shared().roles.clone();
    let manages = |role: &str| {
        roles
            .get(role)
            .is_some_and(|role| role.holds(Capability::UsersManage))
    };
    if status == UserStatus::Active && assignments.iter().any(|a| manages(&a.role)) {
        return Ok(());
    }
    let (users, stored) = tx
        .scope(async |tx| -> Result<_, Error> {
            let mut exec = tx.framework();
            Ok((
                store::users_in(&mut exec).await?,
                store::all_assignments_in(&mut exec).await?,
            ))
        })
        .await?;
    let active: HashSet<UserId> = users
        .into_iter()
        .filter(|candidate| candidate.status == UserStatus::Active)
        .map(|candidate| candidate.id)
        .collect();
    let holders: HashSet<UserId> = stored
        .into_iter()
        .filter(|held| active.contains(&held.user) && manages(&held.assignment.role))
        .map(|held| held.user)
        .collect();
    // Another active user holds it, or the user did not hold it either: nothing is taken away.
    if holders.iter().any(|holder| *holder != user) || !holders.contains(&user) {
        Ok(())
    } else {
        Err(conflict(
            "last_administrator",
            "After the change no active user would hold users.manage.",
        ))
    }
}

/// The actor of a versioned change as the user's row records it, with the names it has after the
/// change: an actor who renames themselves is recorded with the new name.
pub(super) async fn changer(cx: &mut ActionCx<'_>, user: &UserRecord) -> Result<ActorRef, Error> {
    let actor = *cx.principal().actor();
    let mut by = actor_ref(cx.tx(), actor).await?;
    if by.user == Some(user.id) && matches!(*cx.principal().actor(), Actor::User { .. }) {
        by.name = Some(user.name.clone());
    }
    Ok(by)
}

/// Writes the user's row at `base`, a versioned change when `versioned` is given; `StaleVersion`
/// when a concurrent writer changed the version first.
pub(super) async fn write(
    tx: &mut Tx,
    user: &UserRecord,
    base: Version,
    versioned: Option<(&ActorRef, Timestamp)>,
) -> Result<(), Error> {
    if store::update_user(tx, user, base.get(), versioned).await? {
        Ok(())
    } else {
        let current = target(tx, user.id).await?;
        Err(stale(tx, &current, base).await)
    }
}

/// `StaleVersion` for a user whose version is not `base` (9.2): the user's version as
/// `current_version`, the last writer as `actor`, the time of that write as `at`.
async fn stale(tx: &mut Tx, user: &UserRecord, base: Version) -> Error {
    let actor = match store::updated_by(tx, user.id).await {
        Ok(Some(actor)) => actor,
        Ok(None) => return Error::not_found("user", user.id.to_string()),
        Err(error) => return error,
    };
    Error::new(
        ErrorKind::StaleVersion,
        format!("The user changed since version {base}."),
        ErrorData::StaleVersion {
            current_version: Version::new(user.version).unwrap_or(Version::FIRST),
            actor,
            at: user.updated_at,
        },
    )
}

/// The audit draft of a user action: the user as the target, labelled with the name, no site.
pub(super) fn user_audit(user: UserId, name: &str, details: Value) -> AuditDraft {
    AuditDraft {
        target: Some(AuditTargetDraft {
            kind: TargetKind::User,
            id: Some(user.as_uuid()),
            label: name.to_owned(),
        }),
        site: None,
        site_group: None,
        details,
    }
}

/// The meta of the event of action `A`.
pub(super) fn meta<A: Action>(cx: &ActionCx<'_>) -> EventMeta {
    EventMeta::new(A::META.name, cx.principal(), cx.now())
}

/// A `Conflict` with a reason of 11.6 and no details.
pub(super) fn conflict(reason: &str, message: &str) -> Error {
    Error::new(
        ErrorKind::Conflict,
        message,
        ErrorData::Conflict {
            reason: reason.to_owned(),
            details: json!({}),
        },
    )
}

/// A time as an RFC 3339 UTC string (actions.md 8.2 rule 6).
fn wire_time<S: serde::Serializer>(at: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&time_text(*at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::PanelLimit;

    fn assignment(role: &str, scope: Scope, panels: PanelLimit) -> AssignmentInput {
        AssignmentInput {
            role: role.to_owned(),
            scope,
            panels,
        }
    }

    #[test]
    fn assignments_are_equal_in_role_scope_and_the_set_of_panels() {
        let news_pages = assignment(
            "editor",
            Scope::SiteGroup("demo".to_owned()),
            PanelLimit::Only(vec!["news".to_owned(), "pages".to_owned()]),
        );
        let pages_news = assignment(
            "editor",
            Scope::SiteGroup("demo".to_owned()),
            PanelLimit::Only(vec![
                "pages".to_owned(),
                "news".to_owned(),
                "news".to_owned(),
            ]),
        );

        assert!(same(&news_pages, &pages_news));
        assert!(!same(
            &news_pages,
            &assignment(
                "editor",
                Scope::SiteGroup("demo".to_owned()),
                PanelLimit::All
            )
        ));
        assert!(!same(
            &news_pages,
            &assignment(
                "editor",
                Scope::Site("demo-en".to_owned()),
                news_pages.panels.clone()
            )
        ));
        assert!(!same(
            &news_pages,
            &assignment(
                "viewer",
                Scope::SiteGroup("demo".to_owned()),
                news_pages.panels.clone()
            )
        ));
    }

    #[test]
    fn the_user_inputs_reject_unknown_keys_and_default_the_admin_language() {
        let invite: InviteUser = serde_json::from_value(json!({
            "name": "New Person",
            "email": "new@oxleaf.test",
            "assignments": [{ "role": "editor", "scope": { "site_group": "demo" }, "panels": "all" }],
        }))
        .expect("decodes");
        assert_eq!(invite.admin_language, AdminLanguage::En);
        assert!(
            serde_json::from_value::<InviteUser>(json!({
                "name": "New Person",
                "email": "new@oxleaf.test",
                "assignments": [],
                "language": "nl",
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<UpdateUser>(json!({
                "user": "0b7c0000-0000-4000-8000-000000000001",
                "base_version": 1,
                "email": "x@oxleaf.test",
            }))
            .is_err(),
            "the email cannot be changed"
        );
        assert!(
            serde_json::from_value::<AssignmentInput>(json!({
                "role": "editor", "scope": { "site_group": "demo" }, "panels": "all", "extra": 1,
            }))
            .is_err()
        );
    }
}
