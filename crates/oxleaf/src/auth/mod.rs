//! Oxleaf's admin users, the guard, sessions, roles and permission evaluation
//! (docs/spec/editorial-access.md 11 and 12).
//!
//! The roles of a site are registered in its `oxleaf.rs` with `ox.role(Role::new(…))` and fixed
//! at boot (12.1); boot check 4 validates them and the container holds them as [`Roles`].
//!
//! [`AdminSessions`] is the admin's framework request guard (11.2 rule 1). `OxleafServiceProvider`
//! registers it as a container service, so the app adds no auth wiring for Oxleaf and its own
//! session guard stays as it is. A route protects itself with
//! `Authenticate::via::<AdminSessions>()` and reads the user as `Authenticated<CurrentUser>`.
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
//! two mails (11.8), [`InvitationMail`] and [`PasswordResetMail`], are framework mailables, sent
//! inside the operation's transaction; their links carry the token in the URL fragment.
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
mod models;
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
pub(crate) use self::account::count_change_attempt;
pub use self::account::{ChangePassword, UpdateAccount};
pub use self::assignment::{AssignmentInput, PanelLimit, RoleAssignment, Scope};
pub use self::invitation::{InvitationState, invitation_accept, invitation_check};
pub use self::mail::{InvitationMail, PasswordResetMail};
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
    AdminSessions, CurrentUser, SessionId, SessionStarted, SignIn, authenticate, check_origin,
    session_reauth, sign_in, sign_out,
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
