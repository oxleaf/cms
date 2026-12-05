//! Oxleaf's admin users, the guard, sessions, roles and permission evaluation
//! (docs/spec/editorial-access.md 11 and 12).
//!
//! The roles of a site are registered in its `oxleaf.rs` with `ox.role(Role::new(…))` and fixed
//! at boot (12.1); boot check 4 validates them and the container holds them as [`Roles`]. The
//! app wires the guard in its `src/app.rs` (docs/spec/starter-hosting.md 3.3):
//!
//! ```ignore
//! Application::configure()
//!     .with_providers(|providers| providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure)))
//!     .with_auth(|auth, _| oxleaf::auth::register_guard(auth))
//! ```
//!
//! Users live in Oxleaf's own tables (11.1, the migrations of block `30`). A user holds role
//! assignments ([`RoleAssignment`]: a role on a [`Scope`], limited by a [`PanelLimit`]).
//! [`provision`] creates users, invitations and agent tokens without an acting user; passwords
//! are stored as Argon2id hashes, and the secrets of sessions, invitations, resets and tokens
//! only as their SHA-256.
//!
//! [`sign_in`] starts a session and hands its secret out in the cookie `oxleaf_session`;
//! [`authenticate`] resolves a request to its [`CurrentUser`] through that cookie (11.2 to 11.4).
//! [`password_forgot`] mails a reset link and [`password_reset`] sets a new password with it
//! (11.5); [`invitation_accept`] sets an invited user's password and signs them in (11.6). The
//! two mails (11.8) go through the framework's mailer, inside the operation's transaction.
//! [`ui_state_set`] stores the last used site, the sidebar state and the recent leaves (11.10).
//!
//! The user actions ([`InviteUser`], [`ResendInvitation`], [`UpdateUser`], [`DeactivateUser`],
//! [`ReactivateUser`]; 11.6) and the account actions ([`UpdateAccount`], [`ChangePassword`];
//! 11.7) run through the dispatcher of `oxleaf::action`, for users only.
//!
//! The reads of the read registry ([`UserList`], [`UserGet`], [`RoleList`], [`RoleGet`] and
//! [`SessionGet`]; docs/spec/actions.md 8.3) return users, roles and the signed-in session.
//! `session_get` needs the session context that the transport sets after [`authenticate`]
//! resolved the request's session.
//!
//! [`Access`] evaluates permissions (12.3 to 12.11): leaf actions with panel limits, scoped and
//! install-wide capabilities, the subtree rules and the no-escalation rule. It is the one place
//! where a permission rule is implemented.
//!
//! Agent tokens (13) belong to a user and are stored only by the hash of their secret.
//! [`authenticate_token`] resolves a secret to its [`TokenIdentity`], [`TokenList`] is the read
//! `token_list`, and [`provision::token`] creates a token without an acting user. The actions
//! [`CreateToken`] and [`RevokeToken`] (13.4) mint and revoke a user's own tokens; a token may
//! do what its scopes and its owner both allow, which [`Access`] evaluates (13.3).

// Every operation of this module returns `oxleaf::Error`, the one error type of
// docs/spec/actions.md 4.1, whose members the spec fixes.
#![allow(
    clippy::result_large_err,
    reason = "the operations return oxleaf::Error, whose shape docs/spec/actions.md 4.1 fixes"
)]

mod access;
mod account;
mod assignment;
mod invitation;
pub(crate) mod mail;
mod password;
pub mod provision;
pub(crate) mod prune;
mod read;
mod reset;
mod role;
pub(crate) mod secret;
pub(crate) mod session;
pub(crate) mod store;
pub(crate) mod throttle;
pub(crate) mod token;
mod tokens;
mod ui_state;
mod user;
mod users;

pub(crate) use self::access::with_loaded_token;
pub use self::access::{Access, AccessSummary, PanelAccess, SiteAccess, ViewFilter};
pub use self::account::{ChangePassword, UpdateAccount};
pub use self::assignment::{AssignmentInput, PanelLimit, RoleAssignment, Scope};
pub use self::invitation::{InvitationState, invitation_accept, invitation_check};
pub use self::read::{
    InvitationInfo, RoleDetail, RoleGet, RoleHolder, RoleItems, RoleList, RoleSummary, SessionGet,
    SessionUser, SessionView, UiStateView, UserDetail, UserGet, UserList, UserSummary,
};
pub use self::reset::{password_forgot, password_reset, password_reset_check};
pub(crate) use self::role::validate as validate_roles;
pub use self::role::{
    Capability, LeafAction, RegisteredRole, Role, RoleError, RoleErrors, Roles, UnknownWireForm,
};
pub use self::session::{
    CurrentUser, SessionId, SessionStarted, SignIn, authenticate, check_origin, session_reauth,
    sign_in, sign_out,
};
pub use self::token::{
    ExpiryState, SECRET_PREFIX, TokenExpiry, TokenIdentity, TokenItems, TokenList, TokenOwner,
    TokenScopes, TokenSummary, authenticate_token,
};
pub use self::tokens::{CreateToken, RevokeToken, TokenCreated, TokenResult};
pub use self::ui_state::{RecentLeaf, UiStateSet, ui_state_set};
pub use self::user::{AdminLanguage, Theme, UserStatus};
pub(crate) use self::users::INVITATION_LIFETIME;
pub use self::users::{
    DeactivateUser, InvitationResult, InviteUser, ReactivateUser, ResendInvitation, UpdateUser,
    UserResult, UserStatusResult, UserVersionResult,
};

/// The name of Oxleaf's guard (11.2).
pub const GUARD: &str = "oxleaf";

/// Registers Oxleaf's guard. Called once from the app's `with_auth`, which `oxleaf:install`
/// writes (docs/spec/starter-hosting.md 3.3); boot check 5 stops an app that did not call it.
///
/// The framework's auth configuration holds one session guard per app, and a second one
/// registered next to the app's would take it over or stop the app, so the call leaves the
/// configuration as it is (editorial-access.md "Framework assumptions to verify" #2, fallback):
/// it records that the app called it, and Oxleaf's routes authenticate with Oxleaf's own
/// middleware, which reads the cookie `oxleaf_session` and Oxleaf's tables only. The app's
/// default guard and every other guard stay unchanged (11.2 rule 1).
pub fn register_guard(_auth: &mut laravel::auth::AuthConfig) {
    guard::mark();
}

/// Whether the app being built called [`register_guard`]: one record per app.
///
/// `OxleafServiceProvider::register` opens the record of its app on the thread that builds the
/// app; the app's `with_auth` callback runs next, on that thread, and marks it; the provider
/// closes it from a route file it registers, which the framework collects after every
/// registration callback of that app. The record is open exactly while one app registers, so
/// another app built later on the thread (one without Oxleaf that calls `register_guard`, or one
/// that does not call it) never marks it.
pub(crate) mod guard {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    thread_local! {
        /// The record of the app whose registration runs on this thread.
        static OPEN: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    }

    /// The record of one app: `true` once the app called `register_guard`.
    #[derive(Debug, Default)]
    pub(crate) struct GuardRecord(Arc<AtomicBool>);

    impl GuardRecord {
        /// Makes this record the one `register_guard` marks on this thread.
        pub(crate) fn open(&self) {
            OPEN.with(|open| *open.borrow_mut() = Some(Arc::clone(&self.0)));
        }

        /// Whether the app called `register_guard`.
        pub(crate) fn registered(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// Ends the registration phase that `open` started.
    pub(crate) fn close() {
        OPEN.with(|open| *open.borrow_mut() = None);
    }

    /// Marks the open record, if any: a call outside an Oxleaf app's registration marks nothing.
    pub(super) fn mark() {
        OPEN.with(|open| {
            if let Some(record) = open.borrow().as_ref() {
                record.store(true, Ordering::SeqCst);
            }
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_the_open_record_is_marked() {
            let first = GuardRecord::default();
            let second = GuardRecord::default();

            mark();
            first.open();
            close();
            mark();
            assert!(!first.registered());

            second.open();
            mark();
            close();
            mark();
            assert!(!first.registered());
            assert!(second.registered());
        }
    }
}
