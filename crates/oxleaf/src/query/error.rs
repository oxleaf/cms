use crate::id::LeafId;

/// Why a query was refused. Everything but `Decode` is reported before any statement runs. A
/// caller gets it as `StorageError::Query`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryError {
    /// The query names no site.
    SiteRequired,
    /// A filter, order or values key names no field of a content type of the query.
    UnknownField {
        /// The key as the query named it, dotted through embedded structs.
        field: String,
        /// The content type that lacks the field; empty when the query names no content types.
        content_type: String,
    },
    /// The key names a field of the content type, but the field has no index to filter or order
    /// on.
    NotIndexed {
        /// The key as the query named it.
        field: String,
        /// The content type of the field.
        content_type: String,
    },
    /// The key names a field that cannot be ordered on, such as a multi-valued index key, a
    /// multiple relation or an asset field.
    NotSortable {
        /// The key as the query named it.
        field: String,
    },
    /// The key names a field of the wrong kind for its use, a value or an operator the field does
    /// not take, or a field whose kind differs between the content types of the query.
    TypeMismatch {
        /// The key as the query named it.
        field: String,
        /// What the field takes, in words, such as `text` or "a relation, asset, link or rich
        /// text field".
        expected: String,
    },
    /// The index of a content type the read filters or orders on is stale; a rebuild of the index
    /// makes it current.
    IndexStale {
        /// The content type whose index is stale.
        content_type: String,
    },
    /// The query is malformed in another way, such as a page out of range or an order key that
    /// resolves differently per content type.
    InvalidQuery {
        /// Why the query is invalid, in words.
        reason: String,
    },
    /// A stored document that the read returns cannot be decoded. Reported after the statement
    /// ran.
    Decode {
        /// The leaf whose document failed to decode.
        leaf: LeafId,
        /// The site of the document.
        site: String,
        /// The decoder's message.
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
