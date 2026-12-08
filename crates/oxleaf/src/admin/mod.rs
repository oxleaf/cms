//! The admin: the descriptions of admin screens that extensions register.
//!
//! - [`resource`]: a [`Resource`](resource::Resource) and a [`LeafSlot`](resource::LeafSlot), which
//!   an extension registers with `ExtensionBuilder::resource` and `ExtensionBuilder::leaf_slot`.

pub mod resource;
