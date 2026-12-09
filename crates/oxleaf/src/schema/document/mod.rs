//! Documents: the types of a write, the write itself (`apply`) and the checks of a stored document,
//! the read form, the references and schema paths, and the keys of indexed and shared fields.
//!
//! A document is a JSON object whose keys are the field handles of the leaf's content type. Three
//! forms exist: the stored document (what `apply` produced, plus whatever storage kept), the read
//! form (exactly the fields of the description, each readable: `read`), and the typed value (the
//! site's struct: `T::from_fields`, which returns the typed value of the read form).

pub(crate) mod apply;
pub(crate) mod canonical;
pub(crate) mod collections;
pub(crate) mod keys;
pub(crate) mod read;
pub(crate) mod references;
pub(crate) mod refs;
pub(crate) mod rich_text;
pub(crate) mod sanitize;
pub(crate) mod scalars;

pub use self::refs::{RefTarget, RefVia, Reference};

use std::fmt;

use super::Fields;
use super::description::{AssetKind, FieldDef};
use super::error::SchemaError;
use super::problem::Problem;
use crate::id::{AssetId, LeafId};

/// What a write may know about a leaf that a reference points at.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LeafFacts {
    /// The leaf's content type handle.
    pub content_type: String,
}

/// What a write may know about an asset that a reference points at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AssetFacts {
    /// The asset's type.
    pub kind: AssetKind,
}

/// What a write may know about the targets of references. `None` means: not known here (it does
/// not exist, it is in the trash, or it may not be referenced from this site group). `apply` uses
/// it only to check the type of a reference's target; a target it does not know is not a problem
/// there.
pub trait RefLookup {
    /// What is known about the leaf with this identifier; `None` when it is not known here.
    fn leaf(&self, id: LeafId) -> Option<LeafFacts>;
    /// What is known about the asset with this identifier; `None` when it is not known here.
    fn asset(&self, id: AssetId) -> Option<AssetFacts>;
}

/// The result of a write that passed the save tier.
#[derive(Clone, PartialEq, Debug)]
pub struct Applied {
    /// The stored document to write.
    pub document: Fields,
    /// The top-level field handles the write changed, in the description's order.
    pub changed: Vec<String>,
}

/// Why a write was refused.
#[derive(Clone, PartialEq, Debug)]
pub enum ApplyError {
    /// The content type is not in the description.
    Schema(SchemaError),
    /// Save-tier problems only; never empty.
    Invalid(Vec<Problem>),
}

impl From<SchemaError> for ApplyError {
    fn from(error: SchemaError) -> ApplyError {
        ApplyError::Schema(error)
    }
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApplyError::Schema(error) => fmt::Display::fmt(error, f),
            ApplyError::Invalid(problems) => {
                write!(f, "the document is invalid:")?;
                for problem in problems {
                    write!(f, " {} at `{}`;", problem.key, problem.path)?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ApplyError {}

/// An `#[indexed]` or `#[shared]` field with its key: the field handles from the content type
/// down to the field, through embedded structs only, joined with `.` (`published_at`,
/// `seo.no_index`).
#[derive(Clone, PartialEq, Debug)]
pub struct FieldKey<'a> {
    /// The key: the field handles from the content type down to the field, joined with `.`.
    pub key: String,
    /// The field's definition.
    pub field: &'a FieldDef,
}
