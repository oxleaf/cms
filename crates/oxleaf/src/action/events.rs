//! The events of the actions and system operations.
//!
//! Each event is a public struct named after what happened, with a public `meta`
//! ([`EventMeta`](super::EventMeta)) and one public field per payload member. It implements
//! [`ContentEvent`](super::ContentEvent) and derives the framework's `Event` and `Queueable`, so an
//! app listens to one on the framework's event bus by its type, inline or on a queue worker:
//!
//! ```ignore
//! #[listener(queued)]
//! pub async fn purge_cache(event: Event<oxleaf::action::events::LeafUpdated>) -> laravel::Result<()> {
//!     // purge a cache, call a webhook, …
//! }
//! ```
//!
//! A queued listener's job stores the event's `serde` form: `meta` and the payload fields under
//! their names. That form is a compatibility contract: a payload field added later carries
//! `#[serde(default)]`, and a renamed one keeps its old name with `#[serde(alias = "…")]`.
//!
//! An event arrives with its action. So far: the events of creating a leaf, of saving its working
//! draft and of restoring a revision into it, of publishing and unpublishing it on a site and of
//! scheduling and unscheduling that, of moving and reordering it in its tree, of enabling and
//! disabling it on a site, of copying content into it from another site, of moving it to the
//! trash, restoring it and purging it, of emptying the trash, the events of the
//! user and account actions, each with the user it is about, of the token actions, each with the
//! token and its owner, of finalizing an upload into the asset library, of changing and moving an
//! asset, of moving an asset to the trash, restoring it and purging it, of creating and deleting
//! an asset folder, and of creating, changing and deleting a
//! redirect.

use laravel::time::Timestamp;

use crate::asset::AssetKind;
use crate::delivery::redirects::RedirectOrigin;
use crate::id::{AssetId, LeafId, RedirectId, TokenId, UserId};
use crate::site::StartFrom;
use crate::site::translate::TranslateMode;
use crate::storage::Version;

/// Declares an event: a public struct with `meta` and the payload fields that derives the
/// framework's `Event` and `Queueable` and `serde`'s traits, and its [`ContentEvent`]
/// implementation whose JSON form is a flat object (`event`, the meta members, then the payload
/// fields in declaration order, each in its `serde` form).
///
/// [`ContentEvent`]: super::ContentEvent
macro_rules! event {
    (
        $(#[$doc:meta])*
        $name:ident {
            $($(#[$field_doc:meta])* $field:ident: $type:ty,)*
        }
    ) => {
        $(#[$doc])*
        #[derive(
            Clone,
            Debug,
            PartialEq,
            ::serde::Serialize,
            ::serde::Deserialize,
            ::laravel::event::Event,
            ::laravel::queue::Queueable,
        )]
        pub struct $name {
            /// Who acted, through which source, in which action and when.
            pub meta: $crate::action::EventMeta,
            $($(#[$field_doc])* pub $field: $type,)*
        }

        impl $crate::action::ContentEvent for $name {
            fn name(&self) -> &'static str {
                stringify!($name)
            }

            fn meta(&self) -> &$crate::action::EventMeta {
                &self.meta
            }

            fn to_json(&self) -> ::serde_json::Value {
                #[allow(unused_mut, reason = "an event may have no payload")]
                let mut payload = ::serde_json::Map::new();
                $(
                    payload.insert(
                        stringify!($field).to_owned(),
                        ::serde_json::to_value(&self.$field).unwrap_or(::serde_json::Value::Null),
                    );
                )*
                self.meta.json(stringify!($name), ::serde_json::Value::Object(payload))
            }
        }
    };
}

/// The macro by path, for the unit tests of `event.rs`; the events themselves are declared here.
#[cfg(test)]
pub(crate) use event;

event! {
    /// `CreateLeaf` created a leaf with its first localization.
    LeafCreated {
        /// The new leaf.
        leaf: LeafId,
        /// The site of its first localization.
        site: String,
        /// Its content type's handle.
        content_type: String,
        /// The parent leaf; `null` under the root that fits the content type.
        parent: Option<LeafId>,
    }
}

event! {
    /// `UpdateLeaf` saved the working draft of a leaf on a site.
    LeafUpdated {
        /// The leaf.
        leaf: LeafId,
        /// The site of the saved working draft.
        site: String,
        /// The working draft's version after the save.
        version: Version,
        /// The revision the save appended.
        revision: u32,
        /// The save came from the autosave of the preview: the input named an autosave run.
        autosave: bool,
        /// The other sites whose working draft the save changed through a shared field, in group
        /// order.
        synced_sites: Vec<String>,
    }
}

event! {
    /// `RestoreRevision` made the fields of an earlier revision the working draft's again.
    RevisionRestored {
        /// The leaf.
        leaf: LeafId,
        /// The site of the restored working draft.
        site: String,
        /// The number of the revision whose fields were restored.
        from_revision: u32,
        /// The revision the restore appended.
        revision: u32,
        /// The other sites whose working draft the restore changed through a shared field, in
        /// group order.
        synced_sites: Vec<String>,
    }
}

event! {
    /// `PublishLeaf` or the scheduler made the working draft or the scheduled snapshot of a leaf on
    /// a site its live version.
    LeafPublished {
        /// The leaf.
        leaf: LeafId,
        /// The site of the new live version.
        site: String,
        /// The revision the publish appended.
        revision: u32,
        /// The automatic redirects the publish created.
        redirects_created: u32,
        /// The scheduler published it at its scheduled time.
        scheduled: bool,
        /// The time the schedule named; `null` when `scheduled` is false. The meta's `at` is when
        /// the publish ran, which is later on a site nobody visited (D-COST-04).
        #[serde(default)]
        scheduled_for: Option<Timestamp>,
    }
}

event! {
    /// `UnpublishLeaf` or the scheduler removed the live version of a leaf on a site.
    LeafUnpublished {
        /// The leaf.
        leaf: LeafId,
        /// The site whose live version was removed.
        site: String,
        /// The revision the unpublish appended.
        revision: u32,
        /// The scheduler unpublished it at its scheduled time.
        scheduled: bool,
        /// The time the schedule named; `null` when `scheduled` is false. The meta's `at` is when
        /// the unpublish ran, which is later on a site nobody visited (D-COST-04).
        #[serde(default)]
        scheduled_for: Option<Timestamp>,
    }
}

event! {
    /// `ScheduleLeaf` set the schedule of a leaf on a site.
    LeafScheduled {
        /// The leaf.
        leaf: LeafId,
        /// The site of the schedule.
        site: String,
        /// When the scheduled snapshot goes live; `null` without a scheduled publish.
        publish_at: Option<Timestamp>,
        /// When the live version is removed; `null` without a scheduled unpublish.
        unpublish_at: Option<Timestamp>,
    }
}

event! {
    /// `UnscheduleLeaf` cancelled the schedule of a leaf on a site, or the scheduler cancelled a
    /// scheduled publish that no longer passed validation.
    LeafUnscheduled {
        /// The leaf.
        leaf: LeafId,
        /// The site of the cancelled schedule.
        site: String,
        /// `cancelled` for `UnscheduleLeaf`, `validation_failed` for the scheduler.
        reason: String,
    }
}

event! {
    /// `MoveLeaf` moved a leaf with its subtree under another parent, or to another place under
    /// its parent, on every site of its group.
    LeafMoved {
        /// The moved leaf.
        leaf: LeafId,
        /// The parent before the move; `null` for the root that fits the content type.
        from_parent: Option<LeafId>,
        /// The parent after the move; `null` for the root that fits the content type.
        to_parent: Option<LeafId>,
        /// The automatic redirects the move created.
        redirects_created: u32,
    }
}

event! {
    /// `ReorderLeaf` placed a leaf elsewhere among its siblings, on every site of its group.
    LeafReordered {
        /// The leaf.
        leaf: LeafId,
        /// Its parent; `null` for the root that fits the content type.
        parent: Option<LeafId>,
    }
}

event! {
    /// `EnableLeaf` switched a leaf on for a site; the payload is the action's result.
    LeafEnabled {
        /// The leaf.
        leaf: LeafId,
        /// The site it was enabled on.
        site: String,
        /// A localization was created: the leaf had none on the site.
        created_document: bool,
        /// What a created localization started from; `null` when a kept one came back.
        start_from: Option<StartFrom>,
        /// The site a created localization was copied from; `null` otherwise.
        source: Option<String>,
        /// The localization's current slug.
        slug: String,
        /// The localization's current path.
        path: String,
        /// The working draft's version.
        version: Version,
        /// The descendants switched on again with the leaf, depth-first in sibling order.
        cascaded: Vec<LeafId>,
    }
}

event! {
    /// `DisableLeaf` switched a leaf off for a site, with its enabled descendants.
    LeafDisabled {
        /// The leaf.
        leaf: LeafId,
        /// The site it was disabled on.
        site: String,
        /// The descendants switched off with the leaf, depth-first in sibling order.
        cascaded: Vec<LeafId>,
    }
}

event! {
    /// `TranslateLeaf` copied content from one site's document of a leaf into another site's
    /// working draft; the payload is the action's result.
    LeafTranslated {
        /// The leaf.
        leaf: LeafId,
        /// The target site, whose working draft was written.
        site: String,
        /// The site the content was copied from.
        source: String,
        /// `fill_empty` or `replace`.
        mode: TranslateMode,
        /// Always true: a translation that changes nothing emits no event.
        changed: bool,
        /// The target's working draft's version after the write.
        version: Version,
        /// The value fields that took the source's value.
        fields_copied: u32,
        /// The blocks and list items copied from the source.
        blocks_added: u32,
        /// The blocks and list items of the target that were dropped.
        blocks_removed: u32,
    }
}

event! {
    /// `DeleteLeaf` moved a leaf with its subtree to the trash.
    LeafTrashed {
        /// The leaf.
        leaf: LeafId,
        /// The handle of its site group.
        site_group: String,
        /// The other leaves that went to the trash with it.
        child_count: u32,
        /// Those leaves: every descendant of the leaf that went with it.
        #[serde(default)]
        descendants: Vec<LeafId>,
    }
}

event! {
    /// `RestoreLeaf` brought a leaf with its subtree back from the trash.
    LeafRestored {
        /// The leaf.
        leaf: LeafId,
        /// The handle of its site group.
        site_group: String,
        /// The other leaves that came back with it.
        child_count: u32,
        /// Those leaves: every descendant of the leaf that came back with it.
        #[serde(default)]
        descendants: Vec<LeafId>,
    }
}

event! {
    /// `PurgeTrashItem` removed a leaf with its subtree from the trash for good.
    LeafPurged {
        /// The leaf.
        leaf: LeafId,
        /// The handle of its site group.
        site_group: String,
        /// Every descendant of the leaf that was purged with it.
        #[serde(default)]
        descendants: Vec<LeafId>,
    }
}

event! {
    /// `EmptyTrash` removed every item of the trash for good.
    TrashEmptied {
        /// The number of purged trash items.
        count: u32,
        /// The purged trash items.
        items: Vec<crate::editorial::trash::PurgedItem>,
        /// Every leaf purged below a leaf of `items`, which `items` does not name.
        #[serde(default)]
        descendants: Vec<LeafId>,
    }
}

event! {
    /// `InviteUser` invited a user.
    UserInvited {
        /// The invited user.
        user: UserId,
    }
}

event! {
    /// `ResendInvitation` mailed a new invitation.
    InvitationResent {
        /// The invited user.
        user: UserId,
    }
}

event! {
    /// `UpdateUser` changed a user's name, admin language or role assignments.
    UserUpdated {
        /// The changed user.
        user: UserId,
    }
}

event! {
    /// `DeactivateUser` deactivated a user.
    UserDeactivated {
        /// The deactivated user.
        user: UserId,
    }
}

event! {
    /// `ReactivateUser` reactivated a user.
    UserReactivated {
        /// The reactivated user.
        user: UserId,
    }
}

event! {
    /// `UpdateAccount` changed the acting user's name, admin language or theme.
    AccountUpdated {
        /// The acting user.
        user: UserId,
    }
}

event! {
    /// `ChangePassword` replaced the acting user's password. The event carries no password.
    PasswordChanged {
        /// The acting user.
        user: UserId,
    }
}

event! {
    /// `CreateToken` created an agent token. The event carries no secret.
    TokenCreated {
        /// The new token.
        token: TokenId,
        /// The token's owner.
        user: UserId,
    }
}

event! {
    /// `RevokeToken` deleted an agent token.
    TokenRevoked {
        /// The revoked token.
        token: TokenId,
        /// The token's owner.
        user: UserId,
    }
}

event! {
    /// `CreateAsset` finalized an upload into a new asset of the library.
    AssetCreated {
        /// The new asset.
        asset: AssetId,
        /// Its filename, with the suffix it may have got.
        filename: String,
        /// Its folder path; `""` for the root.
        folder: String,
        /// Its kind.
        kind: AssetKind,
    }
}

event! {
    /// `UpdateAsset` changed the metadata of an asset.
    AssetUpdated {
        /// The asset.
        asset: AssetId,
        /// The paths whose stored value changed: `filename`, `credit`, `focal_point`, then
        /// `meta.{site}.alt` and `meta.{site}.title` per site in registration order.
        changed: Vec<String>,
    }
}

event! {
    /// `MoveAsset` moved an asset into another folder.
    AssetMoved {
        /// The asset.
        asset: AssetId,
        /// The folder path before the move; `""` for the root.
        from: String,
        /// The folder path after the move; `""` for the root.
        to: String,
    }
}

event! {
    /// `DeleteAsset` moved an asset to the trash.
    AssetTrashed {
        /// The asset.
        asset: AssetId,
        /// Its filename.
        filename: String,
    }
}

event! {
    /// `RestoreAsset` brought an asset back from the trash.
    AssetRestored {
        /// The asset.
        asset: AssetId,
        /// Its filename after the restore, with a suffix when the name was taken meanwhile.
        filename: String,
    }
}

event! {
    /// `PurgeTrashItem` removed an asset from the trash for good.
    AssetPurged {
        /// The asset.
        asset: AssetId,
    }
}

event! {
    /// `CreateFolder` created an asset folder.
    FolderCreated {
        /// The folder's path as stored.
        folder: String,
    }
}

event! {
    /// `DeleteFolder` deleted an empty asset folder.
    FolderDeleted {
        /// The folder's path as stored.
        folder: String,
    }
}

event! {
    /// `CreateRedirect` created a manual redirect, or an action that changed a published path
    /// wrote an automatic one.
    RedirectCreated {
        /// The redirect.
        redirect: RedirectId,
        /// Its site.
        site: String,
        /// Its path within the site.
        from: String,
        /// `manual` or `automatic`.
        origin: RedirectOrigin,
    }
}

event! {
    /// `UpdateRedirect` changed the path, the target or the type of a manual redirect.
    RedirectUpdated {
        /// The redirect.
        redirect: RedirectId,
        /// Its site.
        site: String,
        /// Its path within the site, after the change.
        from: String,
        /// Its origin: `manual`.
        origin: RedirectOrigin,
    }
}

event! {
    /// `DeleteRedirect` deleted a redirect.
    RedirectDeleted {
        /// The deleted redirect.
        redirect: RedirectId,
        /// Its site.
        site: String,
        /// Its path within the site.
        from: String,
        /// `manual` or `automatic`.
        origin: RedirectOrigin,
    }
}
