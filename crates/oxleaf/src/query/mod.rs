//! Reading content (docs/spec/storage.md 10).
//!
//! The storage slice brings the data form of a query (10.9), which
//! [`StorageRead::find`](crate::storage::StorageRead::find) and
//! [`StorageRead::count`](crate::storage::StorageRead::count) take, with the read scope (10.7),
//! the system order keys (10.6) and the errors of a query (10.8). The typed public API
//! (`Leaf<T>`, `LeafQuery` and its builder, `leaves()`, `by_path`, `ancestors`) is a layer over
//! it that adds no SQL of its own.

use crate::editorial::Status;
use crate::id::{AssetId, LeafId};
use crate::storage::{IndexValue, LeafSummary, ParentRef, StoredLeaf, Variant};

/// A system order key (docs/spec/storage.md 10.6).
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

/// Which leaves a principal may see (docs/spec/storage.md 10.7), applied inside the statement
/// that filters, orders and cuts a read.
#[derive(Clone, Debug)]
pub struct ReadScope {
    rules: Rules,
}

#[derive(Clone, Debug)]
enum Rules {
    All,
    AnyOf(Vec<ScopeRule>),
}

impl ReadScope {
    /// No restriction.
    #[must_use]
    pub fn all() -> ReadScope {
        ReadScope { rules: Rules::All }
    }

    /// Nothing.
    #[must_use]
    pub fn none() -> ReadScope {
        ReadScope {
            rules: Rules::AnyOf(Vec::new()),
        }
    }

    /// A leaf on site `S` is in scope when at least one rule has `site` `S`, the leaf is in its
    /// `include`, in none of its `exclude`, and of one of its `content_types` when given.
    #[must_use]
    pub fn any_of(rules: Vec<ScopeRule>) -> ReadScope {
        ReadScope {
            rules: Rules::AnyOf(rules),
        }
    }

    /// `None` for no restriction; otherwise the rules, of which none is `ReadScope::none()`.
    pub(crate) fn rules(&self) -> Option<&[ScopeRule]> {
        match &self.rules {
            Rules::All => None,
            Rules::AnyOf(rules) => Some(rules),
        }
    }
}

/// One rule of a read scope.
#[derive(Clone, Debug)]
pub struct ScopeRule {
    pub site: String,
    pub include: TreeSet,
    pub exclude: Vec<TreeSet>,
    pub content_types: Option<Vec<String>>,
}

/// A set of leaves of a tree, evaluated on parent and lineage (so it holds for placeholders
/// too). A tree set that names an unknown leaf or a leaf in the trash selects nothing.
#[derive(Clone, Debug)]
pub enum TreeSet {
    All,
    /// The root leaf and everything below it.
    SiteTree,
    /// Everything below `/_data`.
    DataTree,
    Leaf(LeafId),
    ChildrenOf(ParentRef),
    /// Every leaf below the leaf, without the leaf itself.
    DescendantsOf(LeafId),
    /// The leaf and its descendants.
    SubtreeOf(LeafId),
}

/// Why a query was refused (docs/spec/storage.md 10.8). Everything but `Decode` is reported
/// before any statement runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryError {
    SiteRequired,
    UnknownField {
        field: String,
        content_type: String,
    },
    NotIndexed {
        field: String,
        content_type: String,
    },
    NotSortable {
        field: String,
    },
    TypeMismatch {
        field: String,
        expected: String,
    },
    IndexStale {
        content_type: String,
    },
    InvalidQuery {
        reason: String,
    },
    Decode {
        leaf: LeafId,
        site: String,
        message: String,
    },
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QueryError::SiteRequired => write!(f, "the query names no site"),
            QueryError::UnknownField {
                field,
                content_type,
            } => write!(f, "the content type {content_type} has no field {field}"),
            QueryError::NotIndexed {
                field,
                content_type,
            } => write!(f, "the field {field} of {content_type} is not indexed"),
            QueryError::NotSortable { field } => write!(f, "the field {field} cannot be sorted"),
            QueryError::TypeMismatch { field, expected } => {
                write!(f, "the field {field} takes {expected}")
            }
            QueryError::IndexStale { content_type } => {
                write!(
                    f,
                    "the index of {content_type} is stale; run oxleaf:index:rebuild"
                )
            }
            QueryError::InvalidQuery { reason } => write!(f, "invalid query: {reason}"),
            QueryError::Decode {
                leaf,
                site,
                message,
            } => write!(
                f,
                "the stored document of {leaf} on {site} cannot be read: {message}"
            ),
        }
    }
}

impl std::error::Error for QueryError {}

/// A query as data (docs/spec/storage.md 10.9): what `StorageRead::find` and `count` take.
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

/// A filter of a query (docs/spec/storage.md 10.3). Several filters are combined with AND.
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

/// What an order key names: a key that 10.6 resolves, or a system key explicitly.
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
