//! The errors of storage and their conversion into `oxleaf::Error`.

use std::fmt;

use laravel::time::Timestamp;
use serde_json::{Value, json};

use super::stamp::actor_ref;
use super::{StampActor, StampNames, Version};
use crate::action::{Error, ErrorData, ErrorKind, InputIssue};
use crate::id::LeafId;
use crate::query::QueryError;

/// Why a storage call failed.
///
/// A primitive that returns any error other than `Busy` or `Database` has written nothing, so the
/// caller may go on using the `Tx`; after `Busy` or `Database` the `Tx` can only be rolled back.
#[derive(Clone, Debug, PartialEq)]
pub enum StorageError {
    /// The app's database is not one storage runs on: another driver, a version that is too old,
    /// SQLite without FTS5, or a connection whose time precision is below milliseconds.
    UnsupportedDatabase {
        /// The database as found, such as `MySQL`, `PostgreSQL 13.2` or `SQLite 3.31.0 without
        /// FTS5`.
        driver: String,
    },
    /// A checked write expected another version of the working draft than the stored one.
    Stale {
        /// The stored version of the working draft.
        current: Version,
        /// Who made the write that produced the stored version.
        actor: StampActor,
        /// The stored names of that actor.
        names: StampNames,
        /// When that write happened.
        at: Timestamp,
    },
    /// The leaf, its localization row on the site, the site, a stored copy or a revision does not
    /// exist.
    NotFound {
        /// The leaf that was looked for; `None` when no leaf is known, as for an unknown revision.
        leaf: Option<LeafId>,
        /// The site that was looked on; `None` when the lookup was not per site.
        site: Option<String>,
    },
    /// The leaf is in the trash.
    Trashed {
        /// The leaf in the trash.
        leaf: LeafId,
        /// The trash item it is in, named by the item's root leaf (the leaf itself for that root).
        item: LeafId,
    },
    /// The leaf has no localization on the site, only a placeholder.
    NotLocalized {
        /// The leaf without a localization.
        leaf: LeafId,
        /// The site it lacks the localization on.
        site: String,
    },
    /// The leaf already has a localization on the site.
    AlreadyLocalized {
        /// The leaf that is localized.
        leaf: LeafId,
        /// The site it is localized on.
        site: String,
    },
    /// The parent leaf has no localization on the site, so its child cannot get one there.
    ParentNotLocalized {
        /// The parent without a localization.
        parent: LeafId,
        /// The site it lacks the localization on.
        site: String,
    },
    /// The parent leaf is in the trash, so a trash item below it cannot be restored.
    ParentTrashed {
        /// The parent in the trash.
        parent: LeafId,
    },
    /// Another leaf outside the trash already has the path on the site.
    PathTaken {
        /// The site of the path.
        site: String,
        /// The path within the site.
        path: String,
        /// The leaf that has the path.
        by: LeafId,
    },
    /// A publish from the scheduled snapshot found none.
    NoScheduledSnapshot {
        /// The leaf without a scheduled snapshot.
        leaf: LeafId,
        /// The site it lacks the snapshot on.
        site: String,
    },
    /// A move would put the leaf inside its own subtree.
    CycleMove {
        /// The leaf that was moved.
        leaf: LeafId,
        /// The new parent, which is the leaf itself or one of its descendants.
        target: LeafId,
    },
    /// The new parent of a moved or created leaf is in another site group.
    CrossGroup {
        /// The leaf that was moved or created.
        leaf: LeafId,
        /// The site group of the new parent.
        target_group: String,
    },
    /// A move would take the leaf between the site tree and the `/_data` tree.
    AreaMismatch {
        /// The leaf that was moved.
        leaf: LeafId,
    },
    /// The leaf, or a leaf below it, would end up deeper than the 32 levels the tree allows.
    TooDeep {
        /// The depth it would end up at.
        depth: u32,
    },
    /// A path of the leaf, or of a leaf below it, would be longer than 1,024 bytes.
    PathTooLong {
        /// The site of the path.
        site: String,
        /// The length of the path in bytes.
        bytes: usize,
    },
    /// The slug breaks storage's rules: at most 255 bytes, no `/`, and empty exactly for the root
    /// leaf.
    InvalidSlug {
        /// The slug as given.
        slug: String,
    },
    /// The document cannot be stored, such as one that holds U+0000.
    InvalidDocument {
        /// Why, in words.
        reason: String,
    },
    /// The canonical envelope of the document is larger than storage keeps.
    DocumentTooLarge {
        /// The size of the envelope in bytes.
        bytes: usize,
        /// The largest size storage keeps, in bytes.
        max: usize,
    },
    /// The handle names no site of the registry; when a leaf is created, no site group.
    UnknownSite {
        /// The handle as given.
        site: String,
    },
    /// The handle names no content type of the schema.
    UnknownContentType {
        /// The handle as given.
        content_type: String,
    },
    /// A query that is not valid for the schema.
    Query(QueryError),
    /// A lock was not obtained, a deadlock or a serialization failure.
    Busy,
    /// Any other failure of the database, or a stored row that cannot be read.
    Database {
        /// The database's message, or what is wrong with the row.
        message: String,
    },
}

impl From<QueryError> for StorageError {
    fn from(error: QueryError) -> StorageError {
        StorageError::Query(error)
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StorageError::UnsupportedDatabase { driver } => write!(
                f,
                "unsupported database {driver}: Oxleaf runs on Postgres 14 or newer and on SQLite 3.35 or newer with FTS5, on a connection with a time_precision of 3 or more"
            ),
            StorageError::Stale { current, .. } => write!(
                f,
                "the working draft changed; its current version is {current}"
            ),
            StorageError::NotFound { leaf, site } => match (leaf, site) {
                (Some(leaf), Some(site)) => write!(f, "the leaf {leaf} does not exist on {site}"),
                (Some(leaf), None) => write!(f, "the leaf {leaf} does not exist"),
                (None, Some(site)) => write!(f, "the site {site} does not exist"),
                (None, None) => write!(f, "not found"),
            },
            StorageError::Trashed { leaf, item } => {
                write!(f, "the leaf {leaf} is in the trash, in the item {item}")
            }
            StorageError::NotLocalized { leaf, site } => {
                write!(f, "the leaf {leaf} has no localization on {site}")
            }
            StorageError::AlreadyLocalized { leaf, site } => {
                write!(f, "the leaf {leaf} already has a localization on {site}")
            }
            StorageError::ParentNotLocalized { parent, site } => {
                write!(f, "the parent {parent} has no localization on {site}")
            }
            StorageError::ParentTrashed { parent } => {
                write!(f, "the parent {parent} is in the trash")
            }
            StorageError::PathTaken { site, path, by } => {
                write!(f, "the path {path} on {site} is taken by {by}")
            }
            StorageError::NoScheduledSnapshot { leaf, site } => {
                write!(f, "the leaf {leaf} has no scheduled snapshot on {site}")
            }
            StorageError::CycleMove { leaf, target } => {
                write!(
                    f,
                    "the leaf {leaf} cannot move into its own subtree ({target})"
                )
            }
            StorageError::CrossGroup { leaf, target_group } => {
                write!(
                    f,
                    "the leaf {leaf} cannot move to the site group {target_group}"
                )
            }
            StorageError::AreaMismatch { leaf } => write!(
                f,
                "the leaf {leaf} cannot move between the site tree and /_data"
            ),
            StorageError::TooDeep { depth } => {
                write!(
                    f,
                    "a leaf at depth {depth} is deeper than the tree allows (32)"
                )
            }
            StorageError::PathTooLong { site, bytes } => {
                write!(
                    f,
                    "a path on {site} of {bytes} bytes is longer than 1024 bytes"
                )
            }
            StorageError::InvalidSlug { slug } => write!(f, "the slug {slug:?} is not valid"),
            StorageError::InvalidDocument { reason } => {
                write!(f, "the document cannot be stored: {reason}")
            }
            StorageError::DocumentTooLarge { bytes, max } => write!(
                f,
                "the document is {bytes} bytes, more than the {max} bytes storage keeps"
            ),
            StorageError::UnknownSite { site } => write!(f, "unknown site {site}"),
            StorageError::UnknownContentType { content_type } => {
                write!(f, "unknown content type {content_type}")
            }
            StorageError::Query(error) => fmt::Display::fmt(error, f),
            StorageError::Busy => write!(f, "the database is busy; try again"),
            StorageError::Database { message } => write!(f, "database error: {message}"),
        }
    }
}

impl std::error::Error for StorageError {}

/// The mapping to `oxleaf::Error`. `Conflict` and `NotAllowedHere` carry the reason code and the
/// variant's fields as `details`; `StaleVersion` carries the current version, the last writer and
/// the time; `NotFound` names the resource (`leaf` or `site`) and its id; `InvalidInput` carries
/// one issue for the whole input. `Trashed` carries no payload: storage does not know who trashed
/// the leaf or when, so the owner of the trash catches `StorageError::Trashed` first and builds the
/// full answer. An `Internal` error keeps the failure as its message until the boundary that
/// conceals it writes it to the log; its JSON form says only `Internal error.`.
impl From<StorageError> for Error {
    fn from(error: StorageError) -> Error {
        let message = sentence(&error);
        match error {
            StorageError::Stale {
                current,
                actor,
                names,
                at,
            } => Error::new(
                ErrorKind::StaleVersion,
                message,
                ErrorData::StaleVersion {
                    current_version: current,
                    actor: actor_ref(actor, &names),
                    at,
                },
            ),
            StorageError::NotFound { leaf, site } => {
                let (resource, id) = match (leaf, site) {
                    (Some(leaf), _) => ("leaf", Some(leaf.to_string())),
                    (None, Some(site)) => ("site", Some(site)),
                    (None, None) => ("leaf", None),
                };
                Error::new(
                    ErrorKind::NotFound,
                    message,
                    ErrorData::NotFound {
                        resource: resource.to_owned(),
                        id,
                    },
                )
            }
            StorageError::Trashed { .. } => {
                Error::new(ErrorKind::Trashed, message, ErrorData::None)
            }
            StorageError::PathTaken { site, path, by } => conflict(
                "slug_taken",
                json!({ "site": site, "path": path, "by": by.to_string() }),
                message,
            ),
            StorageError::ParentTrashed { parent } => conflict(
                "parent_trashed",
                json!({ "parent": parent.to_string() }),
                message,
            ),
            StorageError::AlreadyLocalized { leaf, site } => conflict(
                "already_localized",
                json!({ "leaf": leaf.to_string(), "site": site }),
                message,
            ),
            StorageError::NotLocalized { leaf, site } => conflict(
                "not_enabled",
                json!({ "leaf": leaf.to_string(), "site": site }),
                message,
            ),
            StorageError::ParentNotLocalized { parent, site } => conflict(
                "parent_not_enabled",
                json!({ "parent": parent.to_string(), "site": site }),
                message,
            ),
            StorageError::NoScheduledSnapshot { leaf, site } => conflict(
                "no_scheduled_snapshot",
                json!({ "leaf": leaf.to_string(), "site": site }),
                message,
            ),
            StorageError::PathTooLong { site, bytes } => conflict(
                "path_too_long",
                json!({ "site": site, "bytes": bytes }),
                message,
            ),
            StorageError::CycleMove { leaf, target } => not_allowed(
                "own_subtree",
                json!({ "leaf": leaf.to_string(), "target": target.to_string() }),
                message,
            ),
            StorageError::CrossGroup { leaf, target_group } => not_allowed(
                "other_site_group",
                json!({ "leaf": leaf.to_string(), "target_group": target_group }),
                message,
            ),
            StorageError::AreaMismatch { leaf } => not_allowed(
                "mixed_routability",
                json!({ "leaf": leaf.to_string() }),
                message,
            ),
            StorageError::TooDeep { depth } => {
                not_allowed("too_deep", json!({ "depth": depth }), message)
            }
            StorageError::InvalidSlug { .. } | StorageError::InvalidDocument { .. } => {
                invalid_input("format", message)
            }
            StorageError::DocumentTooLarge { .. } => invalid_input("range", message),
            StorageError::UnknownSite { .. } => invalid_input("enum", message),
            StorageError::UnknownContentType { .. } => {
                invalid_input("unknown_content_type", message)
            }
            StorageError::Query(QueryError::IndexStale { .. }) | StorageError::Busy => {
                Error::new(ErrorKind::Unavailable, message, ErrorData::None)
            }
            StorageError::Query(QueryError::Decode { .. })
            | StorageError::UnsupportedDatabase { .. }
            | StorageError::Database { .. } => {
                Error::new(ErrorKind::Internal, message, ErrorData::None)
            }
            StorageError::Query(query) => {
                let code = match query {
                    QueryError::SiteRequired => "missing",
                    QueryError::UnknownField { .. } => "unknown_field",
                    QueryError::TypeMismatch { .. } => "type",
                    QueryError::NotIndexed { .. } | QueryError::NotSortable { .. } => "enum",
                    _ => "range",
                };
                invalid_input(code, message)
            }
        }
    }
}

/// The message of the converted error: the storage error's own text as one English sentence.
fn sentence(error: &StorageError) -> String {
    let text = error.to_string();
    let mut characters = text.chars();
    let first = characters.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), characters.as_str())
}

fn conflict(reason: &str, details: Value, message: String) -> Error {
    Error::new(
        ErrorKind::Conflict,
        message,
        ErrorData::Conflict {
            reason: reason.to_owned(),
            details,
        },
    )
}

fn not_allowed(reason: &str, details: Value, message: String) -> Error {
    Error::new(
        ErrorKind::NotAllowedHere,
        message,
        ErrorData::NotAllowedHere {
            reason: reason.to_owned(),
            details,
        },
    )
}

fn invalid_input(code: &str, message: String) -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        message.clone(),
        ErrorData::InvalidInput {
            issues: vec![InputIssue {
                pointer: String::new(),
                code: code.to_owned(),
                message,
            }],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_write_names_its_last_writer() {
        let user = crate::id::UserId::new();
        let error = Error::from(StorageError::Stale {
            current: Version::new(4).expect("a version"),
            actor: StampActor::User(user),
            names: StampNames {
                user: Some(user),
                name: Some("Eddie Editor".to_owned()),
                token_name: None,
            },
            at: "2026-12-01T12:00:05Z".parse().expect("a time"),
        });

        assert_eq!(error.kind, ErrorKind::StaleVersion);
        let json = error.to_json();
        assert_eq!(json["error"]["current_version"], 4);
        assert_eq!(json["error"]["actor"]["name"], "Eddie Editor");
        assert_eq!(json["error"]["at"], "2026-12-01T12:00:05Z");
        assert!(error.message.ends_with('.'), "{}", error.message);
    }

    #[test]
    fn a_missing_site_is_a_missing_site() {
        let error = Error::from(StorageError::NotFound {
            leaf: None,
            site: Some("nowhere".to_owned()),
        });

        assert_eq!(
            error.data,
            ErrorData::NotFound {
                resource: "site".to_owned(),
                id: Some("nowhere".to_owned())
            }
        );
    }
}
