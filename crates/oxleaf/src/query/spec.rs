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
    /// The handle of the site to read. Required: `None` fails with `QueryError::SiteRequired`.
    pub site: Option<String>,
    /// `Live` for a published read, `Draft` for a working-draft read.
    pub variant: Variant,
    /// Working-draft reads of summaries only: also return the placeholders of the site.
    pub include_absent: bool,
    /// Only leaves of these content types; `None` for every content type. A filter or an order
    /// on a field needs the field in every one of them.
    pub content_types: Option<Vec<String>>,
    /// Only these leaves, at most 1,000; unknown ids are ignored. `None` restricts nothing.
    pub ids: Option<Vec<LeafId>>,
    /// Only the leaves of this tree set; `None` restricts nothing.
    pub tree: Option<TreeSet>,
    /// Only the leaves the reader may see.
    pub scope: ReadScope,
    /// The filters, combined with AND.
    pub filters: Vec<Filter>,
    /// Working-draft reads only: the stored status is one of these. `None` restricts nothing.
    pub statuses: Option<Vec<Status>>,
    /// Working-draft reads only: the admin search query the leaf must match. A query without
    /// tokens restricts nothing.
    pub matching: Option<String>,
    /// The order keys, at most three, the first deciding first. Empty orders by position; the
    /// insertion order of the leaves breaks every tie.
    pub order: Vec<OrderKey>,
    /// The most rows to return; `None` for every row.
    pub limit: Option<u32>,
    /// The number of rows to skip.
    pub offset: u32,
    /// Whether `find` returns the documents with the summaries.
    pub load: Load,
    /// Summaries only: fill `LeafSummary::child_count`.
    pub child_count: bool,
    /// Summaries only: the index, relation and asset keys whose values fill
    /// `LeafSummary::values`.
    pub values: Vec<String>,
}

/// What a query returns: rows without documents, or rows with their documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    /// Only the summaries; `Found::documents` stays empty.
    Summaries,
    /// The summaries and the document of the variant read for each.
    Documents,
}

/// A filter of a query. Several filters are combined with AND.
#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    /// At least one direct child of this type satisfies every predicate.
    HasChildren {
        /// The child content type handle.
        content_type: String,
        /// Predicates on one child, evaluated on the parent query's site and variant.
        filters: Vec<Filter>,
    },
    /// The value of the index key equals the value; on a multi-select any of its values.
    Eq(String, IndexValue),
    /// The value of the index key is one of the values, at most 100.
    In(String, Vec<IndexValue>),
    /// The value of the index key is greater than the value.
    Gt(String, IndexValue),
    /// The value of the index key is greater than or equal to the value.
    Gte(String, IndexValue),
    /// The value of the index key is less than the value.
    Lt(String, IndexValue),
    /// The value of the index key is less than or equal to the value.
    Lte(String, IndexValue),
    /// The value of the index key lies between the two values, both included.
    Between(String, IndexValue, IndexValue),
    /// The document has no value for the index key.
    Null(String),
    /// The document has a value for the index key.
    NotNull(String),
    /// The document refers to one of the leaves; `field` `None`: anywhere in the document.
    Rel {
        /// The key of a relation, asset, link, embed or rich text field; `None` for any field.
        field: Option<String>,
        /// The leaves of which the document must refer to at least one.
        targets: Vec<LeafId>,
    },
    /// The document refers to the asset; `field` `None`: anywhere in the document.
    Asset {
        /// The key of a relation, asset, link, embed or rich text field; `None` for any field.
        field: Option<String>,
        /// The asset the document must refer to.
        asset: AssetId,
    },
}

/// One order key of a query, ascending or descending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderKey {
    /// What the key orders by.
    pub by: OrderBy,
    /// Whether the order is descending; ascending otherwise.
    pub descending: bool,
}

/// What an order key names: a key resolved against the content type, or a system key explicitly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrderBy {
    /// A key resolved in turn as a sortable index key, a single relation field and a system key;
    /// the first hit wins.
    Key(String),
    /// A system key, whatever fields the content type has.
    System(SystemKey),
}

/// The result of `StorageRead::find`.
#[derive(Clone, Debug)]
pub struct Found {
    /// The rows of the result, in the order of the query.
    pub summaries: Vec<LeafSummary>,
    /// Empty for `Load::Summaries`; otherwise one per summary, in the same order.
    pub documents: Vec<StoredLeaf>,
}
