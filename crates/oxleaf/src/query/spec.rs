use super::{ReadScope, TreeSet};
use crate::editorial::Status;
use crate::id::{AssetId, LeafId};
use crate::storage::{IndexValue, LeafSummary, StoredLeaf, Variant};

/// A system order key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SystemKey {
    /// `title`: the title key of the variant read (the display title for a placeholder).
    Title,
    /// `position`: the position among siblings.
    Position,
    /// `depth`: the depth in the tree.
    Depth,
    /// `path`: the effective path, by code point.
    Path,
    /// `updated_at`: when the document of the variant read was written.
    UpdatedAt,
    /// `published_at`: when the current live version went live.
    PublishedAt,
    /// `created_at`: when the leaf was created.
    CreatedAt,
}

impl SystemKey {
    /// The string form of the key.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SystemKey::Title => "title",
            SystemKey::Position => "position",
            SystemKey::Depth => "depth",
            SystemKey::Path => "path",
            SystemKey::UpdatedAt => "updated_at",
            SystemKey::PublishedAt => "published_at",
            SystemKey::CreatedAt => "created_at",
        }
    }
}

/// A query as data: what `StorageRead::find` and `count` take.
#[derive(Clone, Debug)]
pub struct QuerySpec {
    pub site: Option<String>,
    pub variant: Variant,
    pub include_absent: bool,
    pub content_types: Option<Vec<String>>,
    pub ids: Option<Vec<LeafId>>,
    pub tree: Option<TreeSet>,
    pub scope: ReadScope,
    pub filters: Vec<Filter>,
    pub statuses: Option<Vec<Status>>,
    pub matching: Option<String>,
    pub order: Vec<OrderKey>,
    pub limit: Option<u32>,
    pub offset: u32,
    pub load: Load,
    pub child_count: bool,
    pub values: Vec<String>,
}

/// What a query returns: rows without documents, or rows with their documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    Summaries,
    Documents,
}

/// A filter of a query. Several filters are combined with AND.
#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    Eq(String, IndexValue),
    In(String, Vec<IndexValue>),
    Gt(String, IndexValue),
    Gte(String, IndexValue),
    Lt(String, IndexValue),
    Lte(String, IndexValue),
    Between(String, IndexValue, IndexValue),
    Null(String),
    NotNull(String),
    /// The document refers to one of the leaves; `field` `None`: anywhere in the document.
    Rel {
        field: Option<String>,
        targets: Vec<LeafId>,
    },
    /// The document refers to the asset; `field` `None`: anywhere in the document.
    Asset {
        field: Option<String>,
        asset: AssetId,
    },
}

/// One order key of a query, ascending or descending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderKey {
    pub by: OrderBy,
    pub descending: bool,
}

/// What an order key names: a key resolved against the content type, or a system key explicitly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrderBy {
    Key(String),
    System(SystemKey),
}

/// The result of `StorageRead::find`.
#[derive(Clone, Debug)]
pub struct Found {
    pub summaries: Vec<LeafSummary>,
    /// Empty for `Load::Summaries`; otherwise one per summary, in the same order.
    pub documents: Vec<StoredLeaf>,
}
