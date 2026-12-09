//! The audit entry and the shapes around it.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ActorRef;
use crate::action::Source;
use crate::id::LeafId;

/// One audit entry as a read returns it.
///
/// The JSON form has every member; `target`, `site` and `site_group` are `null` when absent:
///
/// ```json
/// { "seq": 8, "at": "2026-11-28T14:00:00Z",
///   "actor": { "kind": "user", "user": "…", "name": "Eddie Editor" },
///   "source": "admin", "code": "updated", "action": "UpdateLeaf",
///   "target": { "kind": "leaf", "id": "…", "label": "Services", "state": "exists" },
///   "site": "demo-en", "site_group": "demo",
///   "details": { "changed_fields": ["blocks"], … } }
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AuditEntry {
    /// The sequence number: assigned by the database in insertion order.
    #[schemars(range(min = 1))]
    pub seq: u64,
    /// When the change was made; an RFC 3339 UTC string on the wire.
    #[serde(with = "wire_time")]
    #[schemars(with = "crate::time::WireTime")]
    pub at: Timestamp,
    /// The actor with the names it had when the entry was written.
    pub actor: ActorRef,
    /// The channel the change came through.
    pub source: Source,
    /// The audit code.
    pub code: AuditCode,
    /// The struct name: `"UpdateLeaf"`, `"PublishScheduled"`, or the name of an operation outside
    /// the dispatcher (`"password_reset"`).
    pub action: String,
    /// `None` only for `trash_emptied`.
    pub target: Option<AuditTarget>,
    /// The site of an action on one site's document or localization.
    pub site: Option<String>,
    /// The site group of a leaf target (also when `site` is set).
    pub site_group: Option<String>,
    /// A JSON object; the semantics owner of the action defines its keys. Read back with its keys
    /// in sorted order, the same from both databases.
    pub details: serde_json::Value,
}

/// An entry to append: an [`AuditEntry`] without `seq` (the database assigns it) and without
/// `target.state` (computed when the entry is read).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewAuditEntry {
    /// As [`AuditEntry::at`].
    #[serde(with = "wire_time")]
    pub at: Timestamp,
    /// As [`AuditEntry::actor`].
    pub actor: ActorRef,
    /// As [`AuditEntry::source`].
    pub source: Source,
    /// As [`AuditEntry::code`].
    pub code: AuditCode,
    /// As [`AuditEntry::action`].
    pub action: String,
    /// The target without its state; `None` only for `trash_emptied`.
    pub target: Option<AuditTargetDraft>,
    /// As [`AuditEntry::site`].
    pub site: Option<String>,
    /// As [`AuditEntry::site_group`].
    pub site_group: Option<String>,
    /// As [`AuditEntry::details`]: a JSON object.
    pub details: serde_json::Value,
}

/// The target of an entry as a read returns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AuditTarget {
    /// What the target is: a leaf, an asset, a user and so on.
    pub kind: TargetKind,
    /// `None` for a folder, which has no identifier.
    #[serde(with = "opt_uuid")]
    #[schemars(with = "Option<Uuid>")]
    pub id: Option<Uuid>,
    /// Stored when the entry was written: a leaf's title, an asset's filename, a user's or token's
    /// name, a redirect's from path, a folder's path.
    pub label: String,
    /// Looked up when the entry is read.
    pub state: TargetState,
}

/// The target as it is stored: an [`AuditTarget`] without `state`. The action layer names it
/// `oxleaf::action::AuditTargetDraft`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditTargetDraft {
    /// As [`AuditTarget::kind`].
    pub kind: TargetKind,
    /// `None` for a folder.
    #[serde(with = "opt_uuid")]
    pub id: Option<Uuid>,
    /// As [`AuditTarget::label`].
    pub label: String,
}

/// What an entry is about. Wire form: lowercase for the core kinds, the key for an extension's
/// kind (`shop.variant`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TargetKind {
    /// `leaf`: a leaf of a site tree.
    Leaf,
    /// `asset`: an asset of the asset library.
    Asset,
    /// `folder`: an asset folder.
    Folder,
    /// `redirect`: a redirect.
    Redirect,
    /// `user`: a user.
    User,
    /// `token`: an agent token.
    Token,
    /// A kind an extension declares, or the key of one read back from an entry.
    Extension(ExtensionKey),
}

impl TargetKind {
    /// Every core kind, in a stable order.
    pub const ALL: [TargetKind; 6] = [
        TargetKind::Leaf,
        TargetKind::Asset,
        TargetKind::Folder,
        TargetKind::Redirect,
        TargetKind::User,
        TargetKind::Token,
    ];

    /// An extension's kind, for its `AuditDraft`: `TargetKind::extension("shop.variant")`. The
    /// dispatcher refuses a draft whose kind no registered extension declares.
    #[must_use]
    pub const fn extension(key: &'static str) -> TargetKind {
        TargetKind::Extension(ExtensionKey::new(key))
    }

    /// The wire form: `"leaf"`, `"asset"`, …, or an extension kind's key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            TargetKind::Leaf => "leaf",
            TargetKind::Asset => "asset",
            TargetKind::Folder => "folder",
            TargetKind::Redirect => "redirect",
            TargetKind::User => "user",
            TargetKind::Token => "token",
            TargetKind::Extension(key) => key.as_str(),
        }
    }

    /// The kind of a wire form: a core kind, or a text of the form of an extension key (whether or
    /// not an extension declares it); `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<TargetKind> {
        TargetKind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .or_else(|| ExtensionKey::parse(text).map(TargetKind::Extension))
    }
}

impl Serialize for TargetKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TargetKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        TargetKind::from_wire(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown target kind {text:?}")))
    }
}

impl schemars::JsonSchema for TargetKind {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "TargetKind".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let core: Vec<&str> = TargetKind::ALL.iter().map(TargetKind::as_str).collect();
        schemars::json_schema!({
            "description": "A core target kind, or the key of an extension's target kind.",
            "anyOf": [
                { "type": "string", "enum": core },
                { "type": "string", "pattern": EXTENSION_KEY_PATTERN }
            ]
        })
    }
}

/// The form of an extension's audit code or target kind in the JSON Schemas.
const EXTENSION_KEY_PATTERN: &str = "^[a-z][a-z0-9]{1,23}\\.[a-z][a-z0-9_]*$";

/// The key of an extension's audit code or target kind: `<namespace>.<name>`, as an extension
/// registered it or as it was read back from an entry (also when no registered extension declares
/// it any more).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExtensionKey(Cow<'static, str>);

impl ExtensionKey {
    pub(crate) const fn new(key: &'static str) -> ExtensionKey {
        ExtensionKey(Cow::Borrowed(key))
    }

    /// The key of a text of the form `<namespace>.<name>`: a namespace of 2 to 24 lowercase letters
    /// and digits that starts with a letter, a name of lowercase letters, digits and `_` that
    /// starts with a letter.
    pub(crate) fn parse(text: &str) -> Option<ExtensionKey> {
        is_extension_key(text).then(|| ExtensionKey(Cow::Owned(text.to_owned())))
    }

    /// The key: `shop.variant_created`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The namespace the key starts with: `shop`.
    #[must_use]
    pub fn namespace(&self) -> &str {
        self.0
            .split_once('.')
            .map_or(&*self.0, |(namespace, _)| namespace)
    }
}

impl fmt::Display for ExtensionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether a text has the form of an extension's audit code or target kind.
pub(crate) fn is_extension_key(text: &str) -> bool {
    let Some((namespace, name)) = text.split_once('.') else {
        return false;
    };
    crate::action::is_namespace_form(namespace) && crate::action::is_key_segment(name)
}

/// Whether an entry's target still exists, computed when the entry is read: `trashed` for a leaf
/// or asset in the trash, `gone` for one that no longer exists (purged, revoked, deleted), else
/// `exists`. Wire form: lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TargetState {
    /// `exists`: the target still exists.
    Exists,
    /// `trashed`: the target is in the trash.
    Trashed,
    /// `gone`: the target no longer exists.
    Gone,
}

/// The actor filter of `audit_list`: `person` is actor kind `user`, `agent` is actor kind `token`;
/// entries of the `system` actor match neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ActorType {
    /// `person`: entries whose actor kind is `user`.
    Person,
    /// `agent`: entries whose actor kind is `token`.
    Agent,
}

/// The filter of `AuditLog::list` and the input of `audit_list`. Filters combine with "and"; a
/// missing one matches everything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AuditList {
    /// A `UserId` (entries whose actor kind is `user` and whose user is that one; the entries of
    /// that user's tokens do not match) or a `TokenId` (entries whose actor is that token).
    #[serde(default, with = "opt_uuid")]
    #[schemars(with = "Option<Uuid>")]
    pub actor: Option<Uuid>,
    /// `person`: actor kind `user`; `agent`: actor kind `token`.
    #[serde(default)]
    pub actor_type: Option<ActorType>,
    /// The audit code.
    #[serde(default)]
    pub action: Option<AuditCode>,
    /// A site handle. An unknown handle is `InvalidInput`.
    #[serde(default)]
    #[schemars(with = "Option<crate::action::Handle>")]
    pub site: Option<String>,
    /// Entries whose target is that leaf.
    #[serde(default)]
    pub leaf: Option<LeafId>,
    /// Inclusive.
    #[serde(default, with = "opt_wire_time")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub from: Option<Timestamp>,
    /// Exclusive.
    #[serde(default, with = "opt_wire_time")]
    #[schemars(with = "Option<crate::time::WireTime>")]
    pub to: Option<Timestamp>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
}

/// An optional UUID in its JSON form: the 36 lowercase characters with hyphens, or `null`. The
/// crate builds `uuid` without its `serde` feature.
mod opt_uuid {
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};
    use uuid::Uuid;

    #[allow(
        clippy::ref_option,
        reason = "the signature serde's `with` attribute calls"
    )]
    pub(super) fn serialize<S: Serializer>(
        id: &Option<Uuid>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match id {
            Some(id) => serializer.collect_str(&id.hyphenated()),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Uuid>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            None => Ok(None),
            Some(text) => crate::id::parse_uuid(&text)
                .map(Some)
                .ok_or_else(|| D::Error::custom("not a UUID of 36 characters with hyphens")),
        }
    }
}

/// A time in its JSON form: an RFC 3339 UTC string with the `Z` suffix, without a fraction for a
/// whole second and with three fraction digits otherwise. Any RFC 3339 offset reads, as UTC.
mod wire_time {
    use laravel::time::Timestamp;
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        at: &Timestamp,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&crate::time::wire(*at))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Timestamp, D::Error> {
        let text = String::deserialize(deserializer)?;
        crate::time::parse(&text).map_err(D::Error::custom)
    }
}

/// An optional time in its JSON form: as [`wire_time`], or `null`.
mod opt_wire_time {
    use laravel::time::Timestamp;
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(
        clippy::ref_option,
        reason = "the signature serde's `with` attribute calls"
    )]
    pub(super) fn serialize<S: Serializer>(
        at: &Option<Timestamp>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match at {
            Some(at) => super::wire_time::serialize(at, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Timestamp>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| crate::time::parse(&text).map_err(D::Error::custom))
            .transpose()
    }
}

/// Declares [`AuditCode`] with its wire forms.
macro_rules! audit_codes {
    ($($(#[$meta:meta])* $variant:ident => $wire:literal,)*) => {
        /// The audit codes: the 30 stable core values, and the codes registered extensions declare.
        /// Wire form: snake case for a core code, the key for an extension's
        /// (`shop.variant_created`).
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum AuditCode {
            $($(#[$meta])* $variant,)*
            /// A code an extension declares, or the key of one read back from an entry.
            Extension(ExtensionKey),
        }

        impl AuditCode {
            /// Every core code, in a stable order.
            pub const ALL: [AuditCode; 30] = [$(AuditCode::$variant,)*];

            /// The wire form: `"scheduled_publish"`, or an extension code's key.
            #[must_use]
            pub fn as_str(&self) -> &str {
                match self {
                    $(AuditCode::$variant => $wire,)*
                    AuditCode::Extension(key) => key.as_str(),
                }
            }
        }
    };
}

audit_codes! {
    /// `created`: a leaf was created with its first localization.
    Created => "created",
    /// `updated`: the working draft of a leaf was saved.
    Updated => "updated",
    /// `published`: a leaf was published on a site, directly or by its schedule.
    Published => "published",
    /// `unpublished`: a leaf was unpublished on a site, directly or by its schedule.
    Unpublished => "unpublished",
    /// `scheduled_publish`: a publish of a leaf on a site was scheduled.
    ScheduledPublish => "scheduled_publish",
    /// `cancelled_schedule`: a scheduled publish was cancelled.
    CancelledSchedule => "cancelled_schedule",
    /// `restored`: an earlier revision of a leaf was restored into its working draft.
    Restored => "restored",
    /// `translated`: content was copied into a leaf from another site.
    Translated => "translated",
    /// `moved`: a leaf was moved in its tree.
    Moved => "moved",
    /// `reordered`: a leaf was reordered among its siblings.
    Reordered => "reordered",
    /// `enabled_on_site`: a leaf was enabled on a site.
    EnabledOnSite => "enabled_on_site",
    /// `disabled_on_site`: a leaf was disabled on a site.
    DisabledOnSite => "disabled_on_site",
    /// `trashed`: a leaf or asset was moved to the trash.
    Trashed => "trashed",
    /// `restored_from_trash`: a leaf or asset was restored from the trash.
    RestoredFromTrash => "restored_from_trash",
    /// `purged`: a leaf or asset was deleted for good.
    Purged => "purged",
    /// `trash_emptied`: the trash was emptied; the one code whose entry has no target.
    TrashEmptied => "trash_emptied",
    /// `asset_uploaded`: an upload was finalized into the asset library.
    AssetUploaded => "asset_uploaded",
    /// `asset_updated`: an asset was changed.
    AssetUpdated => "asset_updated",
    /// `asset_moved`: an asset was moved to another folder.
    AssetMoved => "asset_moved",
    /// `folder_created`: an asset folder was created.
    FolderCreated => "folder_created",
    /// `folder_deleted`: an asset folder was deleted.
    FolderDeleted => "folder_deleted",
    /// `redirect_created`: a redirect was created.
    RedirectCreated => "redirect_created",
    /// `redirect_updated`: a redirect was changed.
    RedirectUpdated => "redirect_updated",
    /// `redirect_deleted`: a redirect was deleted.
    RedirectDeleted => "redirect_deleted",
    /// `user_invited`: a user was invited, or an invitation was sent again.
    UserInvited => "user_invited",
    /// `user_updated`: a user, an account or a password was changed.
    UserUpdated => "user_updated",
    /// `user_deactivated`: a user was deactivated.
    UserDeactivated => "user_deactivated",
    /// `user_reactivated`: a deactivated user was reactivated.
    UserReactivated => "user_reactivated",
    /// `token_created`: an agent token was created.
    TokenCreated => "token_created",
    /// `token_revoked`: an agent token was revoked.
    TokenRevoked => "token_revoked",
}

/// A text that is none of the 30 core audit codes and has not the form of an extension's code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownAuditCode(pub String);

impl fmt::Display for UnknownAuditCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown audit code {:?}", self.0)
    }
}

impl std::error::Error for UnknownAuditCode {}

impl FromStr for AuditCode {
    type Err = UnknownAuditCode;

    /// A core code, or a text of the form of an extension key (whether or not an extension
    /// declares it).
    fn from_str(text: &str) -> Result<AuditCode, UnknownAuditCode> {
        AuditCode::ALL
            .into_iter()
            .find(|code| code.as_str() == text)
            .or_else(|| ExtensionKey::parse(text).map(AuditCode::Extension))
            .ok_or_else(|| UnknownAuditCode(text.to_owned()))
    }
}

impl AuditCode {
    /// Whether the code is one of the 30 core codes.
    #[must_use]
    pub fn is_core(&self) -> bool {
        !matches!(self, AuditCode::Extension(_))
    }
}

impl Serialize for AuditCode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AuditCode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl schemars::JsonSchema for AuditCode {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "AuditCode".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let core: Vec<&str> = AuditCode::ALL.iter().map(AuditCode::as_str).collect();
        schemars::json_schema!({
            "description": "A core audit code, or the key of an extension's audit code.",
            "anyOf": [
                { "type": "string", "enum": core },
                { "type": "string", "pattern": EXTENSION_KEY_PATTERN }
            ]
        })
    }
}

impl fmt::Display for AuditCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn there_are_exactly_the_30_codes_with_their_wire_forms() {
        let wire: Vec<&str> = AuditCode::ALL.iter().map(|code| code.as_str()).collect();

        assert_eq!(
            wire,
            [
                "created",
                "updated",
                "published",
                "unpublished",
                "scheduled_publish",
                "cancelled_schedule",
                "restored",
                "translated",
                "moved",
                "reordered",
                "enabled_on_site",
                "disabled_on_site",
                "trashed",
                "restored_from_trash",
                "purged",
                "trash_emptied",
                "asset_uploaded",
                "asset_updated",
                "asset_moved",
                "folder_created",
                "folder_deleted",
                "redirect_created",
                "redirect_updated",
                "redirect_deleted",
                "user_invited",
                "user_updated",
                "user_deactivated",
                "user_reactivated",
                "token_created",
                "token_revoked",
            ]
        );
        for code in AuditCode::ALL {
            // serde and the wire form agree, both ways.
            assert_eq!(
                serde_json::to_value(&code).expect("serializes"),
                json!(code.as_str())
            );
            assert_eq!(code.as_str().parse::<AuditCode>(), Ok(code.clone()));
        }
        assert_eq!(
            "no_such_code".parse::<AuditCode>(),
            Err(UnknownAuditCode("no_such_code".to_owned()))
        );
    }

    #[test]
    fn the_filter_rejects_unknown_keys_and_codes() {
        let filter: AuditList = serde_json::from_value(json!({
            "actor_type": "agent",
            "action": "published",
            "page": 2
        }))
        .expect("a filter");
        assert_eq!(filter.actor_type, Some(ActorType::Agent));
        assert_eq!(filter.action, Some(AuditCode::Published));
        assert_eq!(filter.page, Some(2));

        assert!(serde_json::from_value::<AuditList>(json!({ "colour": "blue" })).is_err());
        assert!(serde_json::from_value::<AuditList>(json!({ "action": "no_such_code" })).is_err());
        assert_eq!(
            serde_json::from_value::<AuditList>(json!({})).expect("empty"),
            AuditList::default()
        );
    }

    #[test]
    fn an_extension_key_reads_back_whether_or_not_it_is_registered() {
        let code: AuditCode = "shop.variant_created".parse().expect("an extension code");
        assert!(!code.is_core());
        assert_eq!(code.as_str(), "shop.variant_created");
        assert_eq!(
            serde_json::to_value(&code).expect("serializes"),
            json!("shop.variant_created")
        );
        let AuditCode::Extension(key) = &code else {
            panic!("an extension code: {code:?}");
        };
        assert_eq!(key.namespace(), "shop");
        assert!(AuditCode::Created.is_core());
        for invalid in [
            "shop",
            "Shop.created",
            "shop.Created",
            "s.created",
            "shop.a.b",
        ] {
            assert!(invalid.parse::<AuditCode>().is_err(), "{invalid}");
        }
        assert_eq!(
            TargetKind::from_wire("shop.variant"),
            Some(TargetKind::extension("shop.variant"))
        );
        assert_eq!(
            serde_json::from_value::<TargetKind>(json!("shop.variant")).expect("reads"),
            TargetKind::extension("shop.variant")
        );
    }

    #[test]
    fn the_kinds_and_states_have_lowercase_wire_forms() {
        for kind in TargetKind::ALL {
            assert_eq!(
                serde_json::to_value(&kind).expect("serializes"),
                json!(kind.as_str())
            );
            assert_eq!(TargetKind::from_wire(kind.as_str()), Some(kind.clone()));
        }
        assert_eq!(TargetKind::from_wire("page"), None);
        assert_eq!(
            serde_json::to_value([TargetState::Exists, TargetState::Trashed, TargetState::Gone])
                .expect("serializes"),
            json!(["exists", "trashed", "gone"])
        );
    }
}
