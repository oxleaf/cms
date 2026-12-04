//! What a site's `src/oxleaf.rs` needs (docs/spec/architecture.md section 2):
//!
//! ```ignore
//! use oxleaf::prelude::*;
//! ```
//!
//! The derives share their names with the traits they implement (`ContentType` is both); the
//! two live in different namespaces. Each module adds its registration types (`Role`,
//! `Transform`, …) here when it arrives.

pub use crate::Oxleaf;
pub use crate::Panel;
pub use crate::Seo;
pub use crate::id::{AssetId, LeafId};
pub use crate::schema::{
    AnyLeaf, Block, BlockSet, Blocks, ContentType, Email, FieldGroup, Item, Label, Link, List,
    Options, Rel, RichText, Uid,
};
pub use oxleaf_macros::{Block, BlockSet, ContentType, FieldGroup, Options};
