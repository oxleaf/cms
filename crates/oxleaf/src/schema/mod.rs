//! The content model: the traits the derives of `oxleaf-macros` implement, the value types a site
//! uses in its structs, and the schema description built from them at boot.
//!
//! ```ignore
//! use oxleaf::prelude::*;
//!
//! #[derive(ContentType)]
//! #[content_type(children(Article))]
//! pub struct Article {
//!     #[field(required, max = 120)]
//!     #[label(en = "Title", nl = "Titel")]
//!     pub title: String,
//!     pub body: RichText,
//! }
//! ```
//!
//! Everything outside the generated `describe`, `from_fields` and `to_fields` reads the content
//! model only through [`SchemaDescription`].

mod builder;
mod description;
pub(crate) mod document;
pub mod embed;
mod error;
pub(crate) mod field_value;
mod json;
mod label;
pub(crate) mod messages;
mod panel;
mod path;
mod problem;
mod rich_text;
mod values;

pub use self::builder::{BlockSetDef, SchemaBuilder};
pub use self::description::{
    AssetKind, BlockDef, ContentTypeDef, FieldDef, FieldKind, FieldType, GroupDef, LinkType,
    OptionDef, PanelDef, PanelKind, PanelSection, ParentKind, PickerGroup, Precision,
    PreviewTarget, SchemaDescription, TabDef, Width,
};
pub use self::document::{
    Applied, ApplyError, AssetFacts, FieldKey, LeafFacts, RefLookup, RefTarget, RefVia, Reference,
};
pub use self::error::{MigrationIdError, PanelError, SchemaError, SchemaErrors};
pub use self::field_value::FieldValue;
pub(crate) use self::json::from_value as description_from_value;
pub use self::label::{Label, humanize};
pub use self::messages::MESSAGE_KEYS;
pub(crate) use self::panel::{DeclaredSection, is_path_literal};
pub use self::panel::{ExcludedBranch, LeafPlace, Panel, PanelPaths, PanelRoot, ResolvedPanel};
pub use self::path::FieldPath;
pub use self::problem::{ArgValue, Problem, Tier};
pub use self::rich_text::{RichTextCatalog, RichTextProfile, rich_text_plain};
pub use self::values::{
    AnyLeaf, Blocks, Email, Embed, EmbedStatus, InvalidEmail, Item, Link, List, Poster,
    PosterSource, Rel, RelTarget, RichText, Uid,
};

use std::sync::Arc;

use self::description::SiteGroupPanels;
use crate::Oxleaf;

/// A document, or the fields of a block or list item: field handle to stored value.
pub type Fields = serde_json::Map<String, serde_json::Value>;

/// A content type: a block that starts a leaf. Implemented by `#[derive(ContentType)]`.
pub trait ContentType: Sized + Send + Sync + 'static {
    /// The content type's handle: `handle = "..."`, else the kebab-case of the struct's name.
    const HANDLE: &'static str;
    /// Whether a leaf of this type has its own URL on the site: `false` with `non_routable`.
    const ROUTABLE: bool;
    /// Adds this type and every block and field group it reaches to the builder.
    fn describe(builder: &mut SchemaBuilder);
    /// Typed read of a stored document. Never fails: a missing or unreadable field gets its
    /// default.
    fn from_fields(fields: &Fields) -> Self;
    /// The document for this value. Contains exactly the declared fields.
    fn to_fields(&self) -> Fields;
}

/// A block. Implemented by `#[derive(Block)]`.
pub trait Block: Sized + Send + Sync + 'static {
    /// The block's handle: `handle = "..."`, else the kebab-case of the struct's name.
    const HANDLE: &'static str;
    /// Adds this block and every block and field group it reaches to the builder.
    fn describe(builder: &mut SchemaBuilder);
    /// Typed read of a block's stored fields. Never fails: a missing or unreadable field gets its
    /// default.
    fn from_fields(fields: &Fields) -> Self;
    /// The block's fields for this value, without `_uid` and `_type`. Contains exactly the declared
    /// fields.
    fn to_fields(&self) -> Fields;
}

/// A field group: an embedded struct, or the item of a list of structs. Implemented by
/// `#[derive(FieldGroup)]`.
pub trait FieldGroup: Sized + Send + Sync + 'static {
    /// The field group's handle: `handle = "..."`, else the kebab-case of the struct's name.
    const HANDLE: &'static str;
    /// Adds this field group and every block and field group it reaches to the builder.
    fn describe(builder: &mut SchemaBuilder);
    /// Typed read of the stored fields of an embedded struct or a list item. Never fails: a missing
    /// or unreadable field gets its default.
    fn from_fields(fields: &Fields) -> Self;
    /// The fields for this value. Contains exactly the declared fields.
    fn to_fields(&self) -> Fields;
}

/// The allowed blocks of a blocks field. Implemented by `#[derive(BlockSet)]` on an enum whose
/// variants each wrap one block type.
pub trait BlockSet: Sized + Send + Sync + 'static {
    /// The allowed blocks in variant order and the picker groups.
    fn describe(builder: &mut SchemaBuilder) -> BlockSetDef;
    /// The `_type` of this value.
    fn type_handle(&self) -> &'static str;
    /// `None` for a handle outside the set.
    fn from_block(type_handle: &str, fields: &Fields) -> Option<Self>;
    /// Without `_uid` and `_type`.
    fn to_fields(&self) -> Fields;
}

/// The options of a select or multi-select field. Implemented by `#[derive(Options)]` on an enum
/// with unit variants; the derive also implements `Clone`, `Copy`, `PartialEq` and `Eq`.
pub trait Options: Sized + Copy + Eq + Send + Sync + 'static {
    /// In variant order.
    fn options() -> Vec<OptionDef>;
    /// The stored value of this option: its type handle.
    fn value(&self) -> &'static str;
    /// The option with this stored value; `None` for a value that is not one of the options.
    fn from_value(value: &str) -> Option<Self>;
}

impl SchemaDescription {
    /// Reads a description from its canonical JSON form, strictly: every member must be present
    /// with the right JSON type and no other member may appear.
    ///
    /// # Errors
    ///
    /// Returns [`SchemaError::InvalidJson`] for anything else.
    pub fn from_json(json: &str) -> Result<SchemaDescription, SchemaError> {
        json::from_json(json)
    }
}

/// Builds the description of a registration: the registered content types with what they reach, or
/// the types of a loaded description, and the panels of every site group. The errors of the types
/// come first, then those of the panels.
pub(crate) fn build_description(oxleaf: &Oxleaf) -> Result<Arc<SchemaDescription>, SchemaErrors> {
    let panels = oxleaf
        .site_groups
        .iter()
        .map(|group| SiteGroupPanels::new(group.handle().to_owned(), panel::sections(group)))
        .collect();

    let (description, mut errors) = description_parts(oxleaf, panels)?;
    builder::check(&description, &mut errors);
    panel::check(&oxleaf.site_groups, &description, &mut errors);
    crate::migrate::check_ids(&oxleaf.migrations, &mut errors);
    if errors.is_empty() {
        Ok(Arc::new(description))
    } else {
        Err(SchemaErrors(errors))
    }
}

/// The unvalidated description of a registration and the errors found while building it: from
/// the registered Rust types, or from the canonical JSON of `load_description` (whose own panels
/// are ignored: the registration's site groups give them). JSON that does not read stops here.
fn description_parts(
    oxleaf: &Oxleaf,
    panels: Vec<SiteGroupPanels>,
) -> Result<(SchemaDescription, Vec<SchemaError>), SchemaErrors> {
    #[cfg(feature = "testing")]
    if let Some(json) = &oxleaf.description {
        let loaded =
            SchemaDescription::from_json(json).map_err(|error| SchemaErrors(vec![error]))?;
        let description = SchemaDescription::from_parts(
            loaded.content_types,
            loaded.blocks,
            loaded.groups,
            panels,
        );
        return Ok((description, Vec::new()));
    }

    let mut builder = SchemaBuilder::new();
    for registered in &oxleaf.content_types {
        (registered.describe)(&mut builder);
    }
    Ok(builder.into_parts(panels))
}
