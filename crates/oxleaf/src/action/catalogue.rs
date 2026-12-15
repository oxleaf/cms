//! Oxleaf's own entries of the two registries. A new action or read adds its line here.

use super::{ActionEntry, ReadEntry};

/// Every write action, in catalogue order.
pub(crate) fn actions() -> Vec<Result<ActionEntry, String>> {
    vec![
        ActionEntry::of::<crate::editorial::CreateLeaf>(),
        ActionEntry::of::<crate::editorial::UpdateLeaf>(),
        ActionEntry::of::<crate::editorial::PublishLeaf>(),
        ActionEntry::of::<crate::editorial::UnpublishLeaf>(),
        ActionEntry::of::<crate::editorial::ScheduleLeaf>(),
        ActionEntry::of::<crate::editorial::UnscheduleLeaf>(),
        ActionEntry::of::<crate::editorial::RestoreRevision>(),
        ActionEntry::of::<crate::editorial::MoveLeaf>(),
        ActionEntry::of::<crate::editorial::ReorderLeaf>(),
        ActionEntry::of::<crate::editorial::EnableLeaf>(),
        ActionEntry::of::<crate::editorial::DisableLeaf>(),
        ActionEntry::of::<crate::editorial::TranslateLeaf>(),
        ActionEntry::of::<crate::editorial::DeleteLeaf>(),
        ActionEntry::of::<crate::editorial::RestoreLeaf>(),
        ActionEntry::of::<crate::editorial::EmptyTrash>(),
        ActionEntry::of::<crate::auth::InviteUser>(),
        ActionEntry::of::<crate::auth::ResendInvitation>(),
        ActionEntry::of::<crate::auth::UpdateUser>(),
        ActionEntry::of::<crate::auth::DeactivateUser>(),
        ActionEntry::of::<crate::auth::ReactivateUser>(),
        ActionEntry::of::<crate::auth::UpdateAccount>(),
        ActionEntry::of::<crate::auth::ChangePassword>(),
        ActionEntry::of::<crate::auth::CreateToken>(),
        ActionEntry::of::<crate::auth::RevokeToken>(),
        ActionEntry::of::<crate::asset::CreateAsset>(),
        ActionEntry::of::<crate::asset::UpdateAsset>(),
        ActionEntry::of::<crate::asset::MoveAsset>(),
        ActionEntry::of::<crate::asset::DeleteAsset>(),
        ActionEntry::of::<crate::asset::RestoreAsset>(),
        ActionEntry::of::<crate::asset::CreateFolder>(),
        ActionEntry::of::<crate::asset::DeleteFolder>(),
        ActionEntry::of::<crate::delivery::redirects::CreateRedirect>(),
        ActionEntry::of::<crate::delivery::redirects::UpdateRedirect>(),
        ActionEntry::of::<crate::delivery::redirects::DeleteRedirect>(),
    ]
}

/// Every read operation, in catalogue order.
pub(crate) fn reads() -> Vec<Result<ReadEntry, String>> {
    vec![
        ReadEntry::of::<super::SchemaDescribe>(),
        ReadEntry::of::<crate::site::strings::StringsMissing>(),
        ReadEntry::of::<crate::editorial::LeafGet>(),
        ReadEntry::of::<crate::editorial::LeafSearch>(),
        ReadEntry::of::<crate::editorial::TreeList>(),
        ReadEntry::of::<crate::editorial::LeafList>(),
        ReadEntry::of::<crate::editorial::LeafUsages>(),
        ReadEntry::of::<crate::editorial::MovePreview>(),
        ReadEntry::of::<crate::editorial::RevisionList>(),
        ReadEntry::of::<crate::editorial::RevisionGet>(),
        ReadEntry::of::<crate::editorial::PresencePoll>(),
        ReadEntry::of::<crate::editorial::LeafDeleteCheck>(),
        ReadEntry::of::<crate::auth::UserList>(),
        ReadEntry::of::<crate::auth::UserGet>(),
        ReadEntry::of::<crate::auth::RoleList>(),
        ReadEntry::of::<crate::auth::RoleGet>(),
        ReadEntry::of::<crate::auth::TokenList>(),
        ReadEntry::of::<crate::audit::AuditList>(),
        ReadEntry::of::<crate::audit::AuditGet>(),
        ReadEntry::of::<crate::auth::SessionGet>(),
        ReadEntry::of::<crate::asset::AssetList>(),
        ReadEntry::of::<crate::asset::AssetGet>(),
        ReadEntry::of::<crate::asset::AssetUsages>(),
        ReadEntry::of::<crate::asset::FolderList>(),
        ReadEntry::of::<crate::asset::UploadUrl>(),
        ReadEntry::of::<super::ExtensionList>(),
        ReadEntry::of::<crate::delivery::RefsResolve>(),
        ReadEntry::of::<crate::delivery::PreviewUrl>(),
        ReadEntry::of::<crate::delivery::redirects::RedirectList>(),
        ReadEntry::of::<crate::editorial::TrashList>(),
    ]
}
