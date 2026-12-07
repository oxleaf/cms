use crate::id::LeafId;

/// Why a query was refused. Everything but `Decode` is reported before any statement runs. A
/// caller gets it as `StorageError::Query`.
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
