//! The data shapes of the storage contract: the tree and localizations (6.1, 6.2), documents and
//! revisions (7), index values and status (8.4, 8.6), scanning (8.7), the relation index (9) and
//! statistics (13.3).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use super::{
    Backend, DocKind, Document, Stamp, StampActor, StampNames, StampSource, Variant, Version,
};
use crate::editorial::Status;
use crate::id::{AssetId, LeafId, RevisionId};
use crate::schema::RefTarget;

// --- The tree and localizations (6.1, 6.2) --------------------------------------------------------

/// The stored parent of a leaf. The `/_data` system node is not a stored row: a tree's two roots
/// are the values `SiteRoot` and `DataRoot`.
///
/// Its JSON form, storage's own (the parity dump, `oxleaf:storage:stats`, test output), is
/// `null` for `SiteRoot`, the string `"_data"` for `DataRoot` and the leaf id for `Leaf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParentRef {
    /// The leaf is the root leaf, at path `/`.
    SiteRoot,
    /// The leaf is a direct child of the `/_data` system node.
    DataRoot,
    Leaf(LeafId),
}

/// `null` for `SiteRoot`, `"_data"` for `DataRoot`, the leaf id string for `Leaf` (6.1).
impl serde::Serialize for ParentRef {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ParentRef::SiteRoot => serializer.serialize_none(),
            ParentRef::DataRoot => serializer.serialize_str("_data"),
            ParentRef::Leaf(leaf) => serde::Serialize::serialize(leaf, serializer),
        }
    }
}

/// The JSON form of 6.1: `null`, `"_data"` or a leaf id string.
impl<'de> serde::Deserialize<'de> for ParentRef {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<ParentRef, D::Error> {
        let text: Option<String> = serde::Deserialize::deserialize(deserializer)?;
        match text.as_deref() {
            None => Ok(ParentRef::SiteRoot),
            Some("_data") => Ok(ParentRef::DataRoot),
            Some(id) => id.parse().map(ParentRef::Leaf).map_err(|_| {
                serde::de::Error::custom(format!(
                    "{id:?} is not a parent: expected null, \"_data\" or a leaf id"
                ))
            }),
        }
    }
}

impl ParentRef {
    /// The parent of a stored leaf row: its `parent_id`, or the root its `area` names.
    pub(crate) fn from_stored(parent: Option<LeafId>, area: &str) -> ParentRef {
        match parent {
            Some(parent) => ParentRef::Leaf(parent),
            None if area == "data" => ParentRef::DataRoot,
            None => ParentRef::SiteRoot,
        }
    }
}

/// A leaf's own state on a site; `Absent` is a placeholder (no localization).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocalizationState {
    Absent,
    Enabled,
    Disabled,
}

impl LocalizationState {
    /// The stored form: `absent`, `enabled` or `disabled`.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            LocalizationState::Absent => "absent",
            LocalizationState::Enabled => "enabled",
            LocalizationState::Disabled => "disabled",
        }
    }

    /// The state of a stored form; `None` for any other text.
    pub(crate) fn from_stored(text: &str) -> Option<LocalizationState> {
        match text {
            "absent" => Some(LocalizationState::Absent),
            "enabled" => Some(LocalizationState::Enabled),
            "disabled" => Some(LocalizationState::Disabled),
            _ => None,
        }
    }
}

/// One leaf on one site, without its document.
#[derive(Clone, Debug)]
pub struct LeafSummary {
    pub id: LeafId,
    pub site: String,
    pub site_group: String,
    pub content_type: String,
    pub parent: ParentRef,
    pub position: u32,
    pub depth: u32,
    pub state: LocalizationState,
    pub reachable: bool,
    pub status: Status,
    /// `None` for a placeholder.
    pub slug: Option<String>,
    /// `None` for a placeholder.
    pub path: Option<String>,
    /// The working draft's title, or the display title of a placeholder.
    pub title: String,
    pub title_site: String,
    pub live_title: Option<String>,
    /// `None` for a placeholder.
    pub version: Option<Version>,
    pub has_live: bool,
    pub has_scheduled: bool,
    pub draft_updated_at: Option<DateTime<Utc>>,
    pub draft_actor: Option<StampActor>,
    pub draft_actor_names: StampNames,
    /// The revision pointers of the three copies (7.4).
    pub draft_revision: Option<u32>,
    pub live_revision: Option<u32>,
    pub scheduled_revision: Option<u32>,
    pub published_at: Option<DateTime<Utc>>,
    pub last_revision: u32,
    pub trashed_in: Option<LeafId>,
    /// Only when the read asked for it (10.4).
    pub child_count: Option<u32>,
    /// Only the keys the read asked for (10.4).
    pub values: BTreeMap<String, Vec<IndexValue>>,
}

/// One leaf on one site with the document of the variant that was read.
#[derive(Clone, Debug)]
pub struct StoredLeaf {
    pub summary: LeafSummary,
    pub variant: Variant,
    pub document: Document,
    pub hash: String,
    pub written_at: DateTime<Utc>,
}

/// One path that a slug change or a move changed.
#[derive(Clone, Debug, PartialEq)]
pub struct PathChange {
    pub leaf: LeafId,
    pub site: String,
    pub old_path: String,
    pub new_path: String,
    /// The leaf has a live version on that site.
    pub had_live: bool,
}

/// A new leaf (6.2). A leaf is always created with its first localization in the same `Tx`.
#[derive(Clone, Debug)]
pub struct NewLeaf {
    pub id: LeafId,
    pub site_group: String,
    pub content_type: String,
    pub parent: ParentRef,
    /// The position among the siblings; `None` appends.
    pub index: Option<u32>,
    pub stamp: Stamp,
}

/// A new localization: it turns a placeholder into a localization (6.2).
#[derive(Clone, Debug)]
pub struct NewLocalization {
    /// The first working draft; its slug becomes the effective slug.
    pub document: Document,
    pub stamp: Stamp,
}

// --- Documents and revisions (7) ------------------------------------------------------------------

/// A write of the working draft (7.1).
#[derive(Clone, Debug)]
pub struct DraftWrite {
    /// `Some`: a checked write. `None`: an unchecked write.
    pub expected: Option<Version>,
    pub document: Document,
    pub stamp: Stamp,
}

/// Which stored document `publish` copies to the live version (7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PublishFrom {
    Draft,
    Scheduled,
}

/// A new revision (7.4).
#[derive(Clone, Debug)]
pub struct NewRevision {
    pub id: RevisionId,
    /// A revision event wire form; stored as given.
    pub event: String,
    /// Which stored document to copy: `Draft`, `Live` or `Scheduled` (`Revision` is invalid).
    pub from: DocKind,
    /// Stored as given.
    pub details: Option<serde_json::Value>,
    /// Stored as given (docs/spec/editorial-access.md 7.3).
    pub autosave_run: Option<uuid::Uuid>,
    pub stamp: Stamp,
}

/// What a revision records besides its document.
#[derive(Clone, Debug)]
pub struct RevisionMeta {
    pub id: RevisionId,
    pub number: u32,
    pub event: String,
    pub actor: StampActor,
    pub actor_names: StampNames,
    pub source: StampSource,
    pub autosave_run: Option<uuid::Uuid>,
    pub created_at: DateTime<Utc>,
    pub title: String,
    pub hash: String,
    pub bytes: u32,
    pub details: Option<serde_json::Value>,
}

/// A revision with its document.
#[derive(Clone, Debug)]
pub struct Revision {
    pub meta: RevisionMeta,
    pub document: Document,
}

// --- Typed indexes (8.4, 8.6) ---------------------------------------------------------------------

/// A value of a typed index, a filter value or a value of `LeafSummary.values`.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexValue {
    Text(String),
    Number(f64),
    Bool(bool),
    DateTime(DateTime<Utc>),
    /// Only in `LeafSummary.values`, for a relation key.
    Leaf(LeafId),
    /// Only in `LeafSummary.values`, for an asset key.
    Asset(AssetId),
}

// The filter values of docs/spec/storage.md 10.3: numbers are `f64` on both databases (8.4).

impl From<&str> for IndexValue {
    fn from(text: &str) -> IndexValue {
        IndexValue::Text(text.to_owned())
    }
}

impl From<String> for IndexValue {
    fn from(text: String) -> IndexValue {
        IndexValue::Text(text)
    }
}

impl From<f64> for IndexValue {
    fn from(number: f64) -> IndexValue {
        IndexValue::Number(number)
    }
}

impl From<i64> for IndexValue {
    #[allow(
        clippy::cast_precision_loss,
        reason = "index numbers are f64 on both databases (8.4)"
    )]
    fn from(number: i64) -> IndexValue {
        IndexValue::Number(number as f64)
    }
}

impl From<i32> for IndexValue {
    fn from(number: i32) -> IndexValue {
        IndexValue::Number(f64::from(number))
    }
}

impl From<u32> for IndexValue {
    fn from(number: u32) -> IndexValue {
        IndexValue::Number(f64::from(number))
    }
}

impl From<bool> for IndexValue {
    fn from(flag: bool) -> IndexValue {
        IndexValue::Bool(flag)
    }
}

impl From<DateTime<Utc>> for IndexValue {
    fn from(at: DateTime<Utc>) -> IndexValue {
        IndexValue::DateTime(at)
    }
}

/// The typed index table of an indexed field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IndexKind {
    Text,
    Number,
    Bool,
    DateTime,
}

/// Which scopes of the derived rows are stale (8.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexStatus {
    /// Ascending.
    pub stale_content_types: Vec<String>,
    pub site_layout_stale: bool,
}

// --- Scanning and rewriting (8.7) -----------------------------------------------------------------

/// A page of stored copies of one content type.
#[derive(Clone, Debug)]
pub struct ScanSpec {
    pub content_type: String,
    /// Which stored copies to return.
    pub kinds: Vec<DocKind>,
    /// `None`: from the start.
    pub after: Option<ScanCursor>,
    /// 1 to 500.
    pub limit: u32,
}

/// Where a scan goes on; opaque.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanCursor {
    /// The position of the last returned copy: leaf `seq`, site, kind (0 `Draft`, 1 `Live`,
    /// 2 `Scheduled`, 3 `Revision`) and revision number (0 for a copy that is not a revision).
    pub(crate) after: (i64, String, u8, u32),
}

/// One stored copy.
#[derive(Clone, Debug)]
pub struct ScanItem {
    pub leaf: LeafId,
    pub site: String,
    pub kind: DocKind,
    /// `Some` for `DocKind::Revision`.
    pub revision: Option<RevisionId>,
    pub document: Document,
}

/// One page of a scan.
#[derive(Clone, Debug)]
pub struct ScanPage {
    pub items: Vec<ScanItem>,
    pub next: Option<ScanCursor>,
}

// --- The relation index (9) -----------------------------------------------------------------------

/// What `usages` looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageTarget {
    Asset(AssetId),
    /// A leaf together with all its descendants; references from inside that subtree do not
    /// count.
    LeafSubtree(LeafId),
}

/// A usages read.
#[derive(Clone, Debug)]
pub struct UsageQuery {
    pub target: UsageTarget,
    pub limit: Option<u32>,
}

/// Where a target is used.
#[derive(Clone, Debug)]
pub struct UsageList {
    /// The number of (source leaf, site) pairs, whatever the limit.
    pub total: u64,
    pub items: Vec<Usage>,
}

/// One source leaf on one site that refers to the target.
#[derive(Clone, Debug)]
pub struct Usage {
    /// The source leaf on the site of the referencing document.
    pub source: LeafSummary,
    pub paths: Vec<UsagePath>,
}

/// One distinct pair of field path and target, with the variants it occurs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsagePath {
    pub field_path: String,
    pub target: RefTarget,
    pub in_draft: bool,
    pub in_live: bool,
}

/// One distinct target of a source's document (9.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetRow {
    pub source: LeafId,
    pub target: RefTarget,
}

// --- Statistics (13.3) ----------------------------------------------------------------------------

/// What storage holds, computed with aggregate statements only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageStats {
    pub backend: Backend,
    /// Rows of `oxleaf_leaves`, the trash included.
    pub leaves: u64,
    pub leaves_in_trash: u64,
    /// Rows of `oxleaf_localizations` whose state is not `absent`.
    pub localizations: u64,
    pub placeholders: u64,
    pub drafts: DocStats,
    pub live: DocStats,
    pub scheduled: DocStats,
    pub revisions: DocStats,
    pub relation_rows: u64,
    /// The four typed index tables together.
    pub index_rows: u64,
    pub search_docs: u64,
    /// The size of the database on disk when the backend can tell; may differ per backend.
    pub database_bytes: Option<u64>,
}

/// A count of stored copies and the sum of their `bytes` column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocStats {
    pub count: u64,
    pub bytes: u64,
}
