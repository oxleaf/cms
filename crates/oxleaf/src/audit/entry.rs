//! The audit entry and the shapes around it (docs/spec/editorial-access.md 14.2, 14.3).

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ActorRef;
use crate::action::Source;
use crate::id::LeafId;

/// One audit entry as a read returns it (editorial-access.md 14.2).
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
    #[serde(with = "wire_time")]
    #[schemars(with = "DateTime<Utc>")]
    pub at: DateTime<Utc>,
    /// The actor with the names it had when the entry was written.
    pub actor: ActorRef,
    pub source: Source,
    /// The audit code of docs/spec/architecture.md 5.1 and 5.2.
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
    /// A JSON object; the semantics owner of the action defines its keys
    /// (docs/spec/actions.md 6.10). Read back with its keys in sorted order, the same from both
    /// databases.
    pub details: serde_json::Value,
}

/// An entry to append: an [`AuditEntry`] without `seq` (the database assigns it) and without
/// `target.state` (computed when the entry is read).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewAuditEntry {
    #[serde(with = "wire_time")]
    pub at: DateTime<Utc>,
    pub actor: ActorRef,
    pub source: Source,
    pub code: AuditCode,
    pub action: String,
    pub target: Option<AuditTargetDraft>,
    pub site: Option<String>,
    pub site_group: Option<String>,
    pub details: serde_json::Value,
}

/// The target of an entry as a read returns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AuditTarget {
    pub kind: TargetKind,
    /// `None` for a folder, which has no identifier.
    #[serde(with = "opt_uuid")]
    #[schemars(with = "Option<Uuid>")]
    pub id: Option<Uuid>,
    /// Stored when the entry was written (editorial-access.md 14.2): a leaf's title, an asset's
    /// filename, a user's or token's name, a redirect's from path, a folder's path.
    pub label: String,
    /// Looked up when the entry is read.
    pub state: TargetState,
}

/// The target as it is stored: an [`AuditTarget`] without `state`. The action layer names it
/// `oxleaf::action::AuditTargetDraft` (docs/spec/actions.md 3.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditTargetDraft {
    pub kind: TargetKind,
    /// `None` for a folder.
    #[serde(with = "opt_uuid")]
    pub id: Option<Uuid>,
    pub label: String,
}

/// What an entry is about. Wire form: lowercase.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    Leaf,
    Asset,
    Folder,
    Redirect,
    User,
    Token,
}

impl TargetKind {
    /// Every kind, in the order of editorial-access.md 14.2.
    pub const ALL: [TargetKind; 6] = [
        TargetKind::Leaf,
        TargetKind::Asset,
        TargetKind::Folder,
        TargetKind::Redirect,
        TargetKind::User,
        TargetKind::Token,
    ];

    /// The wire form: `"leaf"`, `"asset"`, …
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            TargetKind::Leaf => "leaf",
            TargetKind::Asset => "asset",
            TargetKind::Folder => "folder",
            TargetKind::Redirect => "redirect",
            TargetKind::User => "user",
            TargetKind::Token => "token",
        }
    }

    /// The kind of a wire form; `None` for any other text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<TargetKind> {
        TargetKind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// Whether an entry's target still exists, computed when the entry is read: `trashed` for a leaf
/// or asset in the trash, `gone` for one that no longer exists (purged, revoked, deleted), else
/// `exists`. Wire form: lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TargetState {
    Exists,
    Trashed,
    Gone,
}

/// The actor filter of `audit_list` (editorial-access.md 14.3): `person` is actor kind `user`,
/// `agent` is actor kind `token`; entries of the `system` actor match neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ActorType {
    Person,
    Agent,
}

/// The filter of `AuditLog::list` and the input of `audit_list` (editorial-access.md 14.3).
/// Filters combine with "and"; a missing one matches everything.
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
    #[schemars(with = "Option<DateTime<Utc>>")]
    pub from: Option<DateTime<Utc>>,
    /// Exclusive.
    #[serde(default, with = "opt_wire_time")]
    #[schemars(with = "Option<DateTime<Utc>>")]
    pub to: Option<DateTime<Utc>>,
    /// From 1; 1 when absent.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub page: Option<u32>,
}

/// One page of a paged list read (docs/spec/actions.md 8.2 rule 5): `{ items, total, page,
/// per_page }`. A page past the end has no items.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Every matching row, on every page.
    pub total: u64,
    pub page: u32,
    pub per_page: u32,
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

/// A time in its JSON form (docs/spec/architecture.md 4.1): an RFC 3339 UTC string with the `Z`
/// suffix and no more fraction digits than it needs. Any RFC 3339 offset reads, as UTC. The crate
/// builds `chrono` without its `serde` feature.
mod wire_time {
    use chrono::{DateTime, SecondsFormat, Utc};
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        at: &DateTime<Utc>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&at.to_rfc3339_opts(SecondsFormat::AutoSi, true))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<DateTime<Utc>, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse(&text).map_err(D::Error::custom)
    }

    pub(super) fn parse(text: &str) -> Result<DateTime<Utc>, String> {
        DateTime::parse_from_rfc3339(text)
            .map(|at| at.with_timezone(&Utc))
            .map_err(|_| format!("not an RFC 3339 time: {text:?}"))
    }
}

/// An optional time in its JSON form: as [`wire_time`], or `null`.
mod opt_wire_time {
    use chrono::{DateTime, SecondsFormat, Utc};
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(
        clippy::ref_option,
        reason = "the signature serde's `with` attribute calls"
    )]
    pub(super) fn serialize<S: Serializer>(
        at: &Option<DateTime<Utc>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match at {
            Some(at) => serializer.serialize_str(&at.to_rfc3339_opts(SecondsFormat::AutoSi, true)),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<DateTime<Utc>>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| super::wire_time::parse(&text).map_err(D::Error::custom))
            .transpose()
    }
}

/// Declares [`AuditCode`] with its wire forms.
macro_rules! audit_codes {
    ($($variant:ident => $wire:literal,)*) => {
        /// The audit codes (editorial-access.md 14.2): exactly these 30 values, the stable codes of
        /// docs/spec/architecture.md 5.1 and 5.2. Wire form: snake case.
        #[derive(
            Clone,
            Copy,
            Debug,
            PartialEq,
            Eq,
            Hash,
            PartialOrd,
            Ord,
            Serialize,
            Deserialize,
            schemars::JsonSchema,
        )]
        #[serde(rename_all = "snake_case")]
        pub enum AuditCode {
            $($variant,)*
        }

        impl AuditCode {
            /// Every code, in the order of editorial-access.md 14.2.
            pub const ALL: [AuditCode; 30] = [$(AuditCode::$variant,)*];

            /// The wire form: `"scheduled_publish"`.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(AuditCode::$variant => $wire,)*
                }
            }
        }
    };
}

audit_codes! {
    Created => "created",
    Updated => "updated",
    Published => "published",
    Unpublished => "unpublished",
    ScheduledPublish => "scheduled_publish",
    CancelledSchedule => "cancelled_schedule",
    Restored => "restored",
    Translated => "translated",
    Moved => "moved",
    Reordered => "reordered",
    EnabledOnSite => "enabled_on_site",
    DisabledOnSite => "disabled_on_site",
    Trashed => "trashed",
    RestoredFromTrash => "restored_from_trash",
    Purged => "purged",
    TrashEmptied => "trash_emptied",
    AssetUploaded => "asset_uploaded",
    AssetUpdated => "asset_updated",
    AssetMoved => "asset_moved",
    FolderCreated => "folder_created",
    FolderDeleted => "folder_deleted",
    RedirectCreated => "redirect_created",
    RedirectUpdated => "redirect_updated",
    RedirectDeleted => "redirect_deleted",
    UserInvited => "user_invited",
    UserUpdated => "user_updated",
    UserDeactivated => "user_deactivated",
    UserReactivated => "user_reactivated",
    TokenCreated => "token_created",
    TokenRevoked => "token_revoked",
}

/// A text that is none of the 30 audit codes.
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

    fn from_str(text: &str) -> Result<AuditCode, UnknownAuditCode> {
        AuditCode::ALL
            .into_iter()
            .find(|code| code.as_str() == text)
            .ok_or_else(|| UnknownAuditCode(text.to_owned()))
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
                serde_json::to_value(code).expect("serializes"),
                json!(code.as_str())
            );
            assert_eq!(code.as_str().parse::<AuditCode>(), Ok(code));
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
    fn the_kinds_and_states_have_lowercase_wire_forms() {
        for kind in TargetKind::ALL {
            assert_eq!(
                serde_json::to_value(kind).expect("serializes"),
                json!(kind.as_str())
            );
            assert_eq!(TargetKind::from_wire(kind.as_str()), Some(kind));
        }
        assert_eq!(TargetKind::from_wire("page"), None);
        assert_eq!(
            serde_json::to_value([TargetState::Exists, TargetState::Trashed, TargetState::Gone])
                .expect("serializes"),
            json!(["exists", "trashed", "gone"])
        );
    }
}
