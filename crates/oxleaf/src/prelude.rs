//! What a site's `src/oxleaf.rs` needs:
//!
//! ```ignore
//! use oxleaf::prelude::*;
//! ```
//!
//! The derives share their names with the traits they implement (`ContentType` is both); the
//! two live in different namespaces. Each module adds its registration types (`Role`,
//! `Transform`, …) here when it arrives.
//!
//! The leaf actions are exported by their bare names too, so a role reads as
//! `Role::new("editor").allow([View, Edit])`. No name of `laravel::prelude` is among them, so a
//! file may import both preludes.

pub use crate::Oxleaf;
pub use crate::Panel;
pub use crate::Seo;
pub use crate::action::{Extension, ExtensionBuilder};
pub use crate::asset::{AssetConfig, AssetKind, FileType, Fit, OutputFormat, Transform};
pub use crate::auth::LeafAction::{Delete, Edit, Move, Publish, Translate, View};
pub use crate::auth::{Capability, ExtensionCapability, LeafAction, Role};
pub use crate::id::{AssetId, LeafId};
pub use crate::schema::{
    AnyLeaf, Block, BlockSet, Blocks, ContentType, Email, Embed, FieldGroup, Item, Label, Link,
    List, Options, Rel, RichText, Uid,
};
pub use crate::site::RobotsRules;
pub use oxleaf_macros::{Block, BlockSet, ContentType, FieldGroup, Options};
