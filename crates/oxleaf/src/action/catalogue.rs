//! Oxleaf's own entries of the two registries (docs/spec/actions.md 6 and 8.3). Each slice that
//! builds an action or a read adds its line here.

use super::{ActionEntry, ReadEntry};

/// The write actions of section 6 that exist so far, in catalogue order.
pub(crate) fn actions() -> Vec<Result<ActionEntry, String>> {
    vec![
        ActionEntry::of::<crate::auth::InviteUser>(),
        ActionEntry::of::<crate::auth::ResendInvitation>(),
        ActionEntry::of::<crate::auth::UpdateUser>(),
        ActionEntry::of::<crate::auth::DeactivateUser>(),
        ActionEntry::of::<crate::auth::ReactivateUser>(),
        ActionEntry::of::<crate::auth::UpdateAccount>(),
        ActionEntry::of::<crate::auth::ChangePassword>(),
        ActionEntry::of::<crate::auth::CreateToken>(),
        ActionEntry::of::<crate::auth::RevokeToken>(),
    ]
}

/// The read operations of 8.3 that exist so far, in catalogue order.
pub(crate) fn reads() -> Vec<Result<ReadEntry, String>> {
    vec![
        ReadEntry::of::<super::SchemaDescribe>(),
        ReadEntry::of::<crate::auth::UserList>(),
        ReadEntry::of::<crate::auth::UserGet>(),
        ReadEntry::of::<crate::auth::RoleList>(),
        ReadEntry::of::<crate::auth::RoleGet>(),
        ReadEntry::of::<crate::auth::TokenList>(),
        ReadEntry::of::<crate::audit::AuditList>(),
        ReadEntry::of::<crate::audit::AuditGet>(),
        ReadEntry::of::<crate::auth::SessionGet>(),
    ]
}
