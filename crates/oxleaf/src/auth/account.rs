//! The actions on the acting user's own account (docs/spec/editorial-access.md 11.7,
//! docs/spec/actions.md 6.8): `UpdateAccount` and `ChangePassword`.
//!
//! Both act on the user of the principal and take no `user`. They are for users only: an agent
//! token is refused before anything else (actions.md 2.3 rule 2), and the `system` actor, which
//! has no account, gets `PermissionDenied` too.
//!
//! `ChangePassword` has no CLI command and no MCP tool: a password must not travel through a
//! process argument list or an agent. Every dispatch counts as an attempt on the acting user's
//! throttle `sign_in:{email}` of 11.4 ([`count_change_attempt`]), which the dispatcher calls
//! after the user-only check and before it opens the action's transaction: on SQLite that
//! transaction holds the write lock, and the count must commit whatever the action answers. Over
//! the limit the dispatch is `RateLimited` and the current password is not checked; a right
//! current password clears the throttle inside the action's transaction. Neither password ever
//! appears in an output, an error, an audit entry, an event, the write log or a log line (11.5,
//! actions.md 6.1 rule 4).

use laravel::hash::Password;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::json;

use super::store::{self, UserRecord};
use super::throttle::{self, Attempt, SIGN_IN};
use super::users::{UserResult, changer, meta, target, user_audit, write};
use super::{AdminLanguage, Theme, password, provision, session};
use crate::action::events::{AccountUpdated, PasswordChanged};
use crate::action::{
    Action, ActionCx, ActionMeta, Actor, Error, ErrorData, ErrorKind, Outcome, Permission,
    Principal,
};
use crate::id::UserId;
use crate::schema::{FieldPath, Problem, Tier};
use crate::storage::{Exec, Reader, Version};

/// What the account actions need to be listed (actions.md 6.11): every user actor has it.
const SELF_SERVICE: &[Permission] = &[Permission::SelfService];

/// The message key of a wrong current password (11.7).
const CURRENT_PASSWORD_WRONG: &str = "account.currentPasswordWrong";

// --- Inputs --------------------------------------------------------------------------------------

/// Changes the acting user's name, admin language or theme (11.7).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateAccount {
    /// The new name: 1 to 120 characters after trimming.
    #[serde(default)]
    pub name: Option<String>,
    /// The new admin language.
    #[serde(default)]
    pub admin_language: Option<AdminLanguage>,
    /// The new colour theme of the admin.
    #[serde(default)]
    pub theme: Option<Theme>,
}

/// Replaces the acting user's password (11.7). The passwords' `Debug` forms are redacted; on the
/// wire each is a string.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangePassword {
    /// The password the user has now.
    #[schemars(with = "String")]
    pub current_password: Password,
    /// The new password: 12 to 128 characters.
    #[schemars(with = "String")]
    pub new_password: Password,
}

// --- UpdateAccount -------------------------------------------------------------------------------

impl Action for UpdateAccount {
    type Output = UserResult;
    const META: ActionMeta = ActionMeta {
        name: "UpdateAccount",
        wire_name: "account_update",
        audit_code: "user_updated",
        event: "AccountUpdated",
        title: "Update your account",
        description: "Changes the acting user's own name, admin language or theme. A user \
                      actor only.",
        needs: SELF_SERVICE,
        user_only: true,
        cli: true,
        mcp: true,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        acting_user::<Self>(cx).map(|_| ())
    }

    async fn validate(&self, _cx: &mut ActionCx<'_>) -> Result<(), Error> {
        match self
            .name
            .as_deref()
            .and_then(|name| provision::name_problem(name.trim()))
        {
            None => Ok(()),
            Some(problem) => Err(provision::form_failed(vec![problem])),
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<UserResult>, Error> {
        let id = acting_user::<Self>(cx)?;
        let mut user = target(cx.tx(), id).await?;
        let base = Version::new(user.version).unwrap_or(Version::FIRST);
        let mut changed: Vec<&'static str> = Vec::new();
        let renamed = match self.name.as_deref().map(str::trim) {
            Some(name) if name != user.name => {
                user.name = name.to_owned();
                changed.push("name");
                true
            }
            _ => false,
        };
        if let Some(language) = self.admin_language.filter(|l| *l != user.admin_language) {
            user.admin_language = language;
            changed.push("admin_language");
        }
        if let Some(theme) = self.theme.filter(|t| *t != user.theme) {
            user.theme = theme;
            changed.push("theme");
        }
        if changed.is_empty() {
            // Nothing given differs (actions.md 6.8).
            return Ok(Outcome::unchanged(UserResult { user: id }));
        }
        // A changed name grows the version; the admin language and the theme do not (11.6).
        let now = cx.now();
        let by = changer(cx, &user).await?;
        write(cx.tx(), &user, base, renamed.then_some((&by, now))).await?;
        let event = AccountUpdated {
            meta: meta::<Self>(cx),
            user: id,
        };
        Ok(Outcome::changed(
            UserResult { user: id },
            user_audit(id, &user.name, json!({ "changed": changed })),
            vec![Box::new(event)],
        ))
    }
}

// --- ChangePassword ------------------------------------------------------------------------------

impl Action for ChangePassword {
    type Output = UserResult;
    const META: ActionMeta = ActionMeta {
        name: "ChangePassword",
        wire_name: "password_change",
        audit_code: "user_updated",
        event: "PasswordChanged",
        title: "Change your password",
        description: "Replaces the acting user's password after checking the current one; every \
                      other session of the user ends. A user actor only; no CLI command and no \
                      MCP tool.",
        needs: SELF_SERVICE,
        user_only: true,
        cli: false,
        mcp: false,
        destructive: false,
    };

    async fn authorize(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        acting_user::<Self>(cx).map(|_| ())
    }

    async fn validate(&self, cx: &mut ActionCx<'_>) -> Result<(), Error> {
        let id = acting_user::<Self>(cx)?;
        let user = target(cx.tx(), id).await?;
        let mut problems = Vec::new();
        // The dispatcher counted this attempt before the transaction opened (11.4, 11.7).
        if !current_password_matches(&user, &self.current_password).await {
            problems.push(Problem::new(
                FieldPath::from("current_password"),
                CURRENT_PASSWORD_WRONG,
                Tier::Save,
            ));
        }
        problems.extend(password::problem(
            self.new_password.as_str(),
            "new_password",
        ));
        if problems.is_empty() {
            Ok(())
        } else {
            Err(Error::new(
                ErrorKind::ValidationFailed,
                "The password change breaks a rule.",
                ErrorData::ValidationFailed { problems },
            ))
        }
    }

    async fn execute(self, cx: &mut ActionCx<'_>) -> Result<Outcome<UserResult>, Error> {
        let id = acting_user::<Self>(cx)?;
        let user = target(cx.tx(), id).await?;
        let hash = password::hash(&self.new_password).await?;
        store::set_password_hash(cx.tx(), id, &hash).await?;
        throttle::clear(cx.tx(), &throttle::sign_in_key(&user.email_key)).await?;
        // Every other session ends; the acting session stays (11.3, 11.7). Without a session
        // context (a dispatch that no admin request carried) every session is another one.
        match cx.session().filter(|current| current.user == id) {
            Some(current) => session::end_other_sessions(cx.tx(), id, current.session).await?,
            None => session::end_sessions(cx.tx(), id).await?,
        };
        let event = PasswordChanged {
            meta: meta::<Self>(cx),
            user: id,
        };
        Ok(Outcome::changed(
            UserResult { user: id },
            user_audit(id, &user.name, json!({ "change": "password" })),
            vec![Box::new(event)],
        ))
    }
}

/// Counts a `ChangePassword` dispatch as an attempt on the acting user's sign-in throttle (11.4,
/// 11.7). It reads the user and counts on the throttle's own connection, where the count commits
/// at once (storage.md 5.5 rule 11). The dispatcher calls it before it authenticates the principal,
/// with the dispatch's now, and returns its result after the user-only check; before any read of
/// the dispatch, because on SQLite a count cannot commit beside a caller's transaction that has
/// read or written (actions.md 3.4 "Atomicity"). This is the one write outside an action's
/// transaction. A principal that is not a user, or whose user is not found, counts nothing: the
/// dispatch refuses it later.
///
/// # Errors
///
/// `RateLimited` with `retry_after_seconds` once the window holds 5 attempts; `Unavailable` when
/// the attempt cannot be counted, the user's read included.
pub(crate) async fn count_change_attempt(
    principal: &Principal,
    reader: &Reader,
    now: Timestamp,
) -> Result<(), Error> {
    let Actor::User { user } = *principal.actor() else {
        return Ok(());
    };
    // The user is read on the throttle's connection too, and a failed read refuses the attempt as
    // a failed count does: in an app's SQLite `refresh_database` test that connection is the
    // test's one pooled connection, which a caller's transaction holds (storage.md 5.5 rule 11).
    let connection = throttle::connection(reader);
    let user = store::find_user_in(
        &mut Exec::uncounted_connection(&connection, reader.shared()),
        user,
    )
    .await
    .map_err(|error| throttle::not_counted(&error))?;
    let Some(user) = user else {
        return Ok(());
    };
    let key = throttle::sign_in_key(&user.email_key);
    match throttle::attempt(reader, &key, SIGN_IN, now).await? {
        Attempt::Allowed => Ok(()),
        Attempt::Limited {
            retry_after_seconds,
        } => Err(Error::new(
            ErrorKind::RateLimited,
            format!(
                "Too many wrong passwords for this user; try again in {retry_after_seconds} s."
            ),
            ErrorData::RateLimited {
                retry_after_seconds,
            },
        )),
    }
}

/// Whether a password matches the user's stored hash; a user without a password matches nothing.
async fn current_password_matches(user: &UserRecord, password: &Password) -> bool {
    match user.password_hash.as_ref() {
        Some(hash) => password::verify(password, hash).await,
        None => password::verify_nobody(password).await,
    }
}

/// The user of the principal: an account or token action acts on it. The `system` actor has
/// none; an agent token never gets here (user only).
pub(super) fn acting_user<A: Action>(cx: &ActionCx<'_>) -> Result<UserId, Error> {
    match *cx.principal().actor() {
        Actor::User { user } => Ok(user),
        Actor::Token { .. } | Actor::System => Err(Error::new(
            ErrorKind::PermissionDenied,
            format!(
                "{} acts for the acting user; a user actor only.",
                A::META.name
            ),
            ErrorData::PermissionDenied {
                permission: None,
                site: None,
                reason: None,
            },
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_form_of_change_password_names_no_password() {
        let input = ChangePassword {
            current_password: Password::from("oxleaf-fixture-password-1"),
            new_password: Password::from("correct horse battery 42"),
        };

        let debug = format!("{input:?}");
        assert!(!debug.contains("oxleaf-fixture-password-1"), "{debug}");
        assert!(!debug.contains("correct horse"), "{debug}");
    }

    #[test]
    fn the_account_inputs_reject_unknown_keys() {
        assert_eq!(
            serde_json::from_value::<UpdateAccount>(json!({})).expect("decodes"),
            UpdateAccount::default()
        );
        assert!(serde_json::from_value::<UpdateAccount>(json!({ "user": "x" })).is_err());
        let decoded = serde_json::from_value::<ChangePassword>(json!({
            "current_password": "a", "new_password": "b",
        }))
        .expect("the passwords are strings on the wire");
        assert_eq!(
            (
                decoded.current_password.as_str(),
                decoded.new_password.as_str()
            ),
            ("a", "b")
        );
        assert!(
            serde_json::from_value::<ChangePassword>(json!({
                "current_password": "a", "new_password": "b", "user": "x",
            }))
            .is_err()
        );
    }
}
