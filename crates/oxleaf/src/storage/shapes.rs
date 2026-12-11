//! The data shapes of the storage contract: the tree and localizations, documents and revisions,
//! index values and status, scanning, the relation index and statistics.

use std::collections::BTreeMap;

use laravel::time::Timestamp;

use super::{
    Backend, DocKind, Document, Stamp, StampActor, StampNames, StampSource, Variant, Version,
};
use crate::editorial::Status;
use crate::id::{AssetId, LeafId, RevisionId};
use crate::schema::RefTarget;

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
    /// The leaf is a child of this leaf.
    Leaf(LeafId),
}

/// `null` for `SiteRoot`, `"_data"` for `DataRoot`, the leaf id string for `Leaf`.
impl serde::Serialize for ParentRef {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ParentRef::SiteRoot => serializer.serialize_none(),
            ParentRef::DataRoot => serializer.serialize_str("_data"),
            ParentRef::Leaf(leaf) => serde::Serialize::serialize(leaf, serializer),
        }
    }
}

/// The JSON form: `null`, `"_data"` or a leaf id string.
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
    /// `absent`: a placeholder; the leaf has no localization on the site.
    Absent,
    /// `enabled`: the leaf is localized and switched on for the site.
    Enabled,
    /// `disabled`: the leaf is localized but switched off for the site, which makes every leaf
    /// below it unreachable there.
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
    /// The leaf's id, the same on every site.
    pub id: LeafId,
    /// The handle of the site this row is for.
    pub site: String,
    /// The handle of the site group whose tree the leaf is in.
    pub site_group: String,
    /// The handle of the leaf's content type.
    pub content_type: String,
    /// The leaf's parent: one of the two roots or a parent leaf.
    pub parent: ParentRef,
    /// The 0-based position among the siblings outside the trash, the same on every site; for a
    /// leaf in the trash, its position when it was trashed.
    pub position: u32,
    /// The depth in the tree: 1 for the root leaf and for a direct child of `/_data`.
    pub depth: u32,
    /// The leaf's own state on the site.
    pub state: LocalizationState,
    /// Whether the leaf is enabled on the site and so is every ancestor up to its root; a
    /// published read returns only reachable leaves.
    pub reachable: bool,
    /// The stored status on the site; `disabled` for a placeholder.
    pub status: Status,
    /// `None` for a placeholder.
    pub slug: Option<String>,
    /// `None` for a placeholder.
    pub path: Option<String>,
    /// The working draft's title, or the display title of a placeholder.
    pub title: String,
    /// The site the title comes from: `site` itself, or for a placeholder the first site of the
    /// group on which the leaf has a localization.
    pub title_site: String,
    /// The title of the live version; `None` without one.
    pub live_title: Option<String>,
    /// `None` for a placeholder.
    pub version: Option<Version>,
    /// Whether the leaf has a live version on the site.
    pub has_live: bool,
    /// Whether the leaf has a scheduled snapshot on the site.
    pub has_scheduled: bool,
    /// When the working draft was last written; `None` for a placeholder.
    pub draft_updated_at: Option<Timestamp>,
    /// Who last wrote the working draft; `None` for a placeholder.
    pub draft_actor: Option<StampActor>,
    /// The stored names of `draft_actor`; all `None` for a placeholder and the system actor.
    pub draft_actor_names: StampNames,
    /// The revision pointers of the three copies.
    pub draft_revision: Option<u32>,
    /// The number of the revision that holds the same content as the live version; `None`
    /// without a live version or a pointer.
    pub live_revision: Option<u32>,
    /// The number of the revision that holds the same content as the scheduled snapshot; `None`
    /// without a snapshot or a pointer.
    pub scheduled_revision: Option<u32>,
    /// When the current live version went live; `None` without a live version.
    pub published_at: Option<Timestamp>,
    /// The highest revision number of the leaf on the site; 0 when it has no revision.
    pub last_revision: u32,
    /// `None` when the leaf is in the tree; otherwise the trash item it is in, named by the
    /// item's root leaf.
    pub trashed_in: Option<LeafId>,
    /// Only when the read asked for it.
    pub child_count: Option<u32>,
    /// Only the keys the read asked for.
    pub values: BTreeMap<String, Vec<IndexValue>>,
}

/// One leaf on one site with the document of the variant that was read.
#[derive(Clone, Debug)]
pub struct StoredLeaf {
    /// The leaf on the site.
    pub summary: LeafSummary,
    /// Which document was read.
    pub variant: Variant,
    /// The document of that variant.
    pub document: Document,
    /// The content hash of the document: the lowercase hexadecimal SHA-256 of its canonical slug
    /// and fields.
    pub hash: String,
    /// When the document was written.
    pub written_at: Timestamp,
}

/// One path that a slug change or a move changed.
#[derive(Clone, Debug, PartialEq)]
pub struct PathChange {
    /// The leaf whose path changed.
    pub leaf: LeafId,
    /// The site of the path.
    pub site: String,
    /// The path before the change.
    pub old_path: String,
    /// The path after the change.
    pub new_path: String,
    /// The leaf has a live version on that site.
    pub had_live: bool,
}

/// A new leaf. A leaf is always created with its first localization in the same `Tx`.
#[derive(Clone, Debug)]
pub struct NewLeaf {
    /// The id of the new leaf, chosen by the caller.
    pub id: LeafId,
    /// The handle of the site group whose tree the leaf joins.
    pub site_group: String,
    /// The handle of the leaf's content type.
    pub content_type: String,
    /// Where the leaf goes: under one of the two roots or under a parent leaf.
    pub parent: ParentRef,
    /// The position among the siblings; `None` appends.
    pub index: Option<u32>,
    /// Who creates the leaf, from where and when.
    pub stamp: Stamp,
}

/// A new localization: it turns a placeholder into a localization.
#[derive(Clone, Debug)]
pub struct NewLocalization {
    /// The first working draft; its slug becomes the effective slug.
    pub document: Document,
    /// Who writes the localization, from where and when.
    pub stamp: Stamp,
}

/// A write of the working draft.
#[derive(Clone, Debug)]
pub struct DraftWrite {
    /// `Some`: a checked write. `None`: an unchecked write.
    pub expected: Option<Version>,
    /// The new working draft.
    pub document: Document,
    /// Who writes, from where and when; it becomes the working draft's last writer.
    pub stamp: Stamp,
}

/// Which stored document `publish` copies to the live version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PublishFrom {
    /// The working draft; an existing scheduled snapshot stays.
    Draft,
    /// The scheduled snapshot, which the publish then deletes.
    Scheduled,
}

/// A new revision.
#[derive(Clone, Debug)]
pub struct NewRevision {
    /// The id of the new revision, chosen by the caller.
    pub id: RevisionId,
    /// A revision event wire form; stored as given.
    pub event: String,
    /// Which stored document to copy: `Draft`, `Live` or `Scheduled` (`Revision` is invalid).
    pub from: DocKind,
    /// Stored as given.
    pub details: Option<serde_json::Value>,
    /// Stored as given.
    pub autosave_run: Option<uuid::Uuid>,
    /// Who makes the revision, from where and when.
    pub stamp: Stamp,
}

/// What a revision records besides its document.
#[derive(Clone, Debug)]
pub struct RevisionMeta {
    /// The revision's id.
    pub id: RevisionId,
    /// The revision's number: from 1 per leaf per site, without gaps.
    pub number: u32,
    /// The revision event wire form, as the caller gave it.
    pub event: String,
    /// Who made the revision.
    pub actor: StampActor,
    /// The stored names of `actor`.
    pub actor_names: StampNames,
    /// The channel the revision came through.
    pub source: StampSource,
    /// The autosave run the revision belongs to; `None` for every other revision.
    pub autosave_run: Option<uuid::Uuid>,
    /// When the revision was made; for a coalesced autosave run, the time of its latest write.
    pub created_at: Timestamp,
    /// The title of the revision's document.
    pub title: String,
    /// The content hash of the revision's document.
    pub hash: String,
    /// The canonical size of the revision's document envelope, in bytes.
    pub bytes: u32,
    /// The event details as the caller gave them; storage does not interpret them.
    pub details: Option<serde_json::Value>,
}

/// A revision with its document.
#[derive(Clone, Debug)]
pub struct Revision {
    /// What the revision records besides its document.
    pub meta: RevisionMeta,
    /// The full copy of the document the revision holds.
    pub document: Document,
}

/// A value of a typed index, a filter value or a value of `LeafSummary.values`.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexValue {
    /// Text; a text index keeps its first 255 Unicode scalar values.
    Text(String),
    /// A number; numbers are `f64` on both databases.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// A point in time.
    DateTime(Timestamp),
    /// Only in `LeafSummary.values`, for a relation key.
    Leaf(LeafId),
    /// Only in `LeafSummary.values`, for an asset key.
    Asset(AssetId),
}

// Numbers are `f64` on both databases.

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

impl From<Timestamp> for IndexValue {
    fn from(at: Timestamp) -> IndexValue {
        IndexValue::DateTime(at)
    }
}

/// The typed index table of an indexed field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IndexKind {
    /// Text, email, select and multi-select fields.
    Text,
    /// Number fields.
    Number,
    /// Boolean fields.
    Bool,
    /// Date-time fields.
    DateTime,
}

/// Which scopes of the derived rows are stale.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexStatus {
    /// Ascending.
    pub stale_content_types: Vec<String>,
    /// Whether the site groups and their sites changed since the placeholders were last built,
    /// so placeholders may be missing or out of date.
    pub site_layout_stale: bool,
}

/// A page of stored copies of one content type.
#[derive(Clone, Debug)]
pub struct ScanSpec {
    /// The handle of the content type to scan, as stored: a handle the schema no longer declares
    /// still scans.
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
    /// The leaf the copy belongs to.
    pub leaf: LeafId,
    /// The site of the copy.
    pub site: String,
    /// Which stored copy it is.
    pub kind: DocKind,
    /// `Some` for `DocKind::Revision`.
    pub revision: Option<RevisionId>,
    /// The stored document.
    pub document: Document,
}

/// One page of a scan.
#[derive(Clone, Debug)]
pub struct ScanPage {
    /// The copies of the page, in scan order.
    pub items: Vec<ScanItem>,
    /// Where the next page starts; `None` when nothing follows.
    pub next: Option<ScanCursor>,
}

/// What `usages` looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageTarget {
    /// An asset.
    Asset(AssetId),
    /// A leaf together with all its descendants; references from inside that subtree do not
    /// count.
    LeafSubtree(LeafId),
}

/// A usages read.
#[derive(Clone, Debug)]
pub struct UsageQuery {
    /// What to look for.
    pub target: UsageTarget,
    /// The most usages to return; `None` for all. The total counts every usage either way.
    pub limit: Option<u32>,
}

/// Where a target is used.
#[derive(Clone, Debug)]
pub struct UsageList {
    /// The number of (source leaf, site) pairs, whatever the limit.
    pub total: u64,
    /// The usages, ordered by source leaf and cut after `limit`.
    pub items: Vec<Usage>,
}

/// One source leaf on one site that refers to the target.
#[derive(Clone, Debug)]
pub struct Usage {
    /// The source leaf on the site of the referencing document.
    pub source: LeafSummary,
    /// Where the source refers to the target, each distinct field path and target once, in
    /// document order.
    pub paths: Vec<UsagePath>,
}

/// One distinct pair of field path and target, with the variants it occurs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsagePath {
    /// The field path of the reference within the document, in its string form.
    pub field_path: String,
    /// The schema path of `field_path`: block `_uid`s replaced by their block type handles,
    /// list item `_uid`s removed. A client labels the path by it.
    pub schema_path: String,
    /// The leaf or asset referred to.
    pub target: RefTarget,
    /// Whether the working draft holds the reference.
    pub in_draft: bool,
    /// Whether the live version holds the reference.
    pub in_live: bool,
}

/// One distinct target of a source's document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetRow {
    /// The leaf whose document holds the reference.
    pub source: LeafId,
    /// The leaf or asset referred to.
    pub target: RefTarget,
}

/// What storage holds, computed with aggregate statements only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageStats {
    /// The database the handle runs on.
    pub backend: Backend,
    /// Rows of `oxleaf_leaves`, the trash included.
    pub leaves: u64,
    /// Rows of `oxleaf_leaves` in the trash.
    pub leaves_in_trash: u64,
    /// Rows of `oxleaf_localizations` whose state is not `absent`.
    pub localizations: u64,
    /// Rows of `oxleaf_localizations` whose state is `absent`.
    pub placeholders: u64,
    /// The working drafts.
    pub drafts: DocStats,
    /// The live versions.
    pub live: DocStats,
    /// The scheduled snapshots.
    pub scheduled: DocStats,
    /// The revisions.
    pub revisions: DocStats,
    /// Rows of the relation index.
    pub relation_rows: u64,
    /// The four typed index tables together.
    pub index_rows: u64,
    /// Search documents, of leaves and assets together.
    pub search_docs: u64,
    /// The size of the database on disk when the backend can tell; may differ per backend.
    pub database_bytes: Option<u64>,
}

/// A count of stored copies and the sum of their `bytes` column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocStats {
    /// The number of stored copies.
    pub count: u64,
    /// The sum of their canonical sizes, in bytes.
    pub bytes: u64,
}
