//! The errors of building the description (docs/spec/content-model.md 4.3, 8.4, 9.3).

use std::fmt;

/// One reason why the content model is invalid, or why a document function cannot work.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SchemaError {
    /// Two different Rust types of one kind have the same handle. `kind` is `"content-type"`,
    /// `"block"` or `"group"`.
    DuplicateHandle { kind: &'static str, handle: String },
    /// A type named in `children(...)` is not a registered content type.
    UnknownChild { content_type: String, child: String },
    /// A relation field's target type is not a registered content type. `owner` names the type
    /// that holds the field: `"content-type.article"`, `"block.cta"`, `"group.row"`.
    UnknownRelationTarget {
        owner: String,
        field: String,
        target: String,
    },
    /// A panel of a site group is invalid (8.4).
    Panel {
        site_group: String,
        panel: String,
        reason: PanelError,
    },
    /// A content migration's ID is invalid or used twice (9.3).
    Migration {
        id: String,
        reason: MigrationIdError,
    },
    /// A content type the description does not know; returned by the document functions.
    UnknownContentType(String),
    /// What `SchemaDescription::from_json` cannot read.
    InvalidJson(String),
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchemaError::DuplicateHandle { kind, handle } => {
                write!(f, "two Rust types have the {kind} handle `{handle}`")
            }
            SchemaError::UnknownChild {
                content_type,
                child,
            } => write!(
                f,
                "the content type `{content_type}` allows the child `{child}`, which is not a \
                 registered content type"
            ),
            SchemaError::UnknownRelationTarget {
                owner,
                field,
                target,
            } => write!(
                f,
                "the relation field `{field}` of `{owner}` targets `{target}`, which is not a \
                 registered content type"
            ),
            SchemaError::Panel {
                site_group,
                panel,
                reason,
            } => write!(
                f,
                "the panel `{panel}` of the site group `{site_group}`: {reason}"
            ),
            SchemaError::Migration { id, reason } => {
                write!(f, "the content migration `{id}`: {reason}")
            }
            SchemaError::UnknownContentType(handle) => {
                write!(f, "`{handle}` is not a content type of the description")
            }
            SchemaError::InvalidJson(problem) => write!(f, "invalid schema JSON: {problem}"),
        }
    }
}

impl std::error::Error for SchemaError {}

/// The boot error of an invalid content model: every error of the group. Its message starts with
/// `oxleaf: ` and holds each error on its own line (docs/spec/starter-hosting.md 3.2).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SchemaErrors(pub Vec<SchemaError>);

impl fmt::Display for SchemaErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "oxleaf: the content model is invalid:")?;
        for error in &self.0 {
            write!(f, "\n{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SchemaErrors {}

/// Why a panel is invalid (8.4).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PanelError {
    DuplicateHandle,
    InvalidHandle,
    /// `"from"`, `"content_type"` or `"leaf"`.
    MissingOption(&'static str),
    /// An option of another kind, for example `"exclude"` on a list.
    OptionNotAllowed(&'static str),
    InvalidPath(String),
    /// `/_data` as a tree's `from`, a single's `leaf` or an excluded path.
    DataRootNotAllowed,
    /// An excluded path that is not below `from`.
    ExcludeOutsideFrom(String),
    /// `content_type::<T>()` with an unregistered `T`.
    UnknownContentType(String),
    /// A list under `/_data` for a routable type, or outside it for a non-routable one.
    RoutabilityMismatch,
    UnknownColumn(String),
    DuplicateColumn(String),
    ColumnNotAllowed(String),
    /// Not `title` and not an indexed field of an allowed type.
    SortNotAllowed(String),
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PanelError::DuplicateHandle => write!(f, "another panel of the group has its handle"),
            PanelError::InvalidHandle => write!(f, "its handle is not a type handle"),
            PanelError::MissingOption(option) => write!(f, "it lacks `{option}`"),
            PanelError::OptionNotAllowed(option) => {
                write!(f, "`{option}` is not allowed on this kind of panel")
            }
            PanelError::InvalidPath(path) => write!(f, "`{path}` is not a path literal"),
            PanelError::DataRootNotAllowed => write!(f, "`/_data` is not allowed here"),
            PanelError::ExcludeOutsideFrom(path) => {
                write!(f, "the excluded path `{path}` is not below `from`")
            }
            PanelError::UnknownContentType(handle) => {
                write!(f, "`{handle}` is not a registered content type")
            }
            PanelError::RoutabilityMismatch => write!(
                f,
                "a list under `/_data` needs a non-routable type and a list elsewhere a routable one"
            ),
            PanelError::UnknownColumn(column) => write!(f, "the column `{column}` is unknown"),
            PanelError::DuplicateColumn(column) => {
                write!(f, "the column `{column}` appears twice")
            }
            PanelError::ColumnNotAllowed(column) => {
                write!(f, "the field `{column}` cannot be a column")
            }
            PanelError::SortNotAllowed(key) => write!(f, "`{key}` cannot be a sort key"),
        }
    }
}

/// Why a content migration's ID is rejected (9.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MigrationIdError {
    /// The ID does not match `^[0-9]{4}_[0-9]{2}_[0-9]{2}_[0-9]{6}_[a-z0-9]+(_[a-z0-9]+)*$`.
    Invalid,
    /// Two migrations have the same ID.
    Duplicate,
}

impl fmt::Display for MigrationIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MigrationIdError::Invalid => {
                write!(f, "the ID is not of the form YYYY_MM_DD_HHMMSS_name")
            }
            MigrationIdError::Duplicate => write!(f, "another migration has the same ID"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boot_message_starts_with_oxleaf_and_has_one_error_per_line() {
        let errors = SchemaErrors(vec![
            SchemaError::DuplicateHandle {
                kind: "content-type",
                handle: "page".to_owned(),
            },
            SchemaError::UnknownChild {
                content_type: "kitchen".to_owned(),
                child: "shelf".to_owned(),
            },
        ]);

        let message = errors.to_string();
        let lines: Vec<&str> = message.lines().collect();

        assert!(message.starts_with("oxleaf: "), "{message}");
        assert_eq!(lines.len(), 3, "{message}");
        assert!(lines[1].contains("content-type handle `page`"), "{message}");
        assert!(
            lines[2].contains("`kitchen`") && lines[2].contains("`shelf`"),
            "{message}"
        );
    }
}
