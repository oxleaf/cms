//! The actions on the acting user's own account (docs/spec/editorial-access.md 11.7,
//! docs/spec/actions.md 6.8): `UpdateAccount` and `ChangePassword`.
//!
//! Both act on the user of the principal and take no `user`. They are for users only: an agent
//! token is refused before anything else (actions.md 2.3 rule 2), and the `system` actor, which
//! has no account, gets `PermissionDenied` too.
//!
//! `ChangePassword` has no CLI command and no MCP tool: a password must not travel through a
//! process argument list or an agent. A wrong current password counts as a failed sign-in for the
//! throttle `sign_in:{email}` of 11.4, also though the action fails and stores nothing else: the
//! hit is a write the dispatcher keeps on failure. Neither password ever appears in an output, an
//! error, an audit entry, an event, the write log or a log line (11.5, actions.md 6.1 rule 4).

use std::fmt;

use serde::Deserialize;
use serde_json::json;

use super::store::{self, UserRecord};
use super::throttle::{self, SIGN_IN};
use super::users::{UserResult, changer, meta, target, user_audit, write};
use super::{AdminLanguage, Theme, password, provision, session};
use crate::action::events::{AccountUpdated, PasswordChanged};
use crate::action::{
    Action, ActionCx, ActionMeta, Actor, BoxFuture, Error, ErrorData, ErrorKind, KeptWrite,
    Outcome, Permission,
};
use crate::id::UserId;
use crate::schema::{FieldPath, Problem, Tier};
use crate::storage::{Tx, Version};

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

/// Replaces the acting user's password (11.7). Its `Debug` form leaves both passwords out.
#[derive(Clone, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangePassword {
    /// The password the user has now.
    pub current_password: String,
    /// The new password: 12 to 128 characters.
    pub new_password: String,
}

impl fmt::Debug for ChangePassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangePassword").finish_non_exhaustive()
    }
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
        let now = cx.now();
        let key = throttle::sign_in_key(&user.email_key);
        // After 5 failures within the window every attempt is refused, right or wrong (11.4).
        if let Some(retry_after_seconds) = throttle::exceeded(cx.tx(), &key, SIGN_IN, now).await? {
            return Err(Error::new(
                ErrorKind::RateLimited,
                format!(
                    "Too many wrong passwords for this user; try again in {retry_after_seconds} s."
                ),
                ErrorData::RateLimited {
                    retry_after_seconds,
                },
            ));
        }
        let mut problems = Vec::new();
        if !current_password_matches(&user, &self.current_password) {
            // It counts as a failed sign-in, although the dispatch fails (11.7).
            cx.keep_on_failure(Box::new(ThrottleHit { key }));
            problems.push(Problem::new(
                FieldPath::from("current_password"),
                CURRENT_PASSWORD_WRONG,
                Tier::Save,
            ));
        }
        problems.extend(password::problem(&self.new_password, "new_password"));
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
        let hash = password::hash(&self.new_password)?;
        store::set_password_hash(cx.tx(), id, &hash).await?;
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

/// Whether a password matches the user's stored hash; a user without a password matches nothing.
fn current_password_matches(user: &UserRecord, password: &str) -> bool {
    match user.password_hash.as_deref() {
        Some(hash) => password::verify(password, hash),
        None => password::verify_nobody(password),
    }
}

/// The failed attempt of a wrong current password, counted for the throttle of the user's email.
struct ThrottleHit {
    key: String,
}

impl KeptWrite for ThrottleHit {
    fn run<'t>(
        self: Box<Self>,
        tx: &'t mut Tx,
        now: chrono::DateTime<chrono::Utc>,
    ) -> BoxFuture<'t, Result<(), Error>> {
        Box::pin(async move { throttle::hit(tx, &self.key, SIGN_IN, now).await })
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
            current_password: "oxleaf-fixture-password-1".to_owned(),
            new_password: "correct horse battery 42".to_owned(),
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
        assert!(
            serde_json::from_value::<ChangePassword>(json!({
                "current_password": "a", "new_password": "b", "user": "x",
            }))
            .is_err()
        );
    }
}
