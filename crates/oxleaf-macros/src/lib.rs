//! Procedural macros of the Oxleaf CMS: the derives of the content model
//! (docs/spec/content-model.md 2).
//!
//! Sites never depend on this crate directly: `oxleaf` and `oxleaf::prelude` re-export every
//! macro. The generated code names `::oxleaf::…`, so it works in a site's crate and inside
//! `crates/oxleaf` itself (which declares `extern crate self as oxleaf;`).
//!
//! ```ignore
//! use oxleaf::prelude::*;
//!
//! #[derive(ContentType)]
//! #[content_type(children(Page))]
//! pub struct Page {
//!     #[field(required, max = 120)]
//!     pub title: String,
//!     pub blocks: Blocks<PageBlock>,
//! }
//!
//! #[derive(BlockSet)]
//! pub enum PageBlock { Text(Text) }
//!
//! #[derive(Block)]
//! pub struct Text { pub body: RichText }
//! ```

mod attr;
mod case;
mod checks;
mod expand;
mod message;
#[cfg(test)]
mod tests;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

/// Declares a content type: a struct with named fields. Implements `oxleaf::schema::ContentType`.
///
/// Container attributes: `#[content_type(handle = "...", children(A, B), non_routable,
/// preview = "/", page = "...", icon = "...")]`, `#[tabs(a(en = "..."), b)]`, `#[label(...)]`,
/// `#[label_plural(...)]`. Field attributes: `#[field(...)]`, `#[label(...)]`, `#[help(...)]`,
/// `#[indexed]`, `#[shared]`.
#[proc_macro_derive(
    ContentType,
    attributes(
        content_type,
        block,
        field_group,
        picker,
        tabs,
        option,
        field,
        label,
        label_plural,
        help,
        indexed,
        shared
    )
)]
pub fn derive_content_type(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand::content_type(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declares a block: a struct with named fields. Implements `oxleaf::schema::Block`.
///
/// Container attributes: `#[block(handle = "...", icon = "...")]`, `#[label(...)]`,
/// `#[label_plural(...)]`, `#[help(...)]` (the picker's one-line description).
#[proc_macro_derive(
    Block,
    attributes(
        content_type,
        block,
        field_group,
        picker,
        tabs,
        option,
        field,
        label,
        label_plural,
        help,
        indexed,
        shared
    )
)]
pub fn derive_block(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand::block(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declares the allowed blocks of a blocks field: an enum whose variants each wrap one block
/// type. Implements `oxleaf::schema::BlockSet`.
///
/// `#[picker(a(en = "..."), b)]` on the enum declares the picker groups; `#[picker(a)]` on a
/// variant puts its block in a group.
#[proc_macro_derive(
    BlockSet,
    attributes(
        content_type,
        block,
        field_group,
        picker,
        tabs,
        option,
        field,
        label,
        label_plural,
        help,
        indexed,
        shared
    )
)]
pub fn derive_block_set(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand::block_set(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declares a field group: a struct with named fields, used as an embedded struct or as the item
/// of a `List<G>`. Implements `oxleaf::schema::FieldGroup`.
///
/// Container attributes: `#[field_group(handle = "...")]`, `#[label(...)]`.
#[proc_macro_derive(
    FieldGroup,
    attributes(
        content_type,
        block,
        field_group,
        picker,
        tabs,
        option,
        field,
        label,
        label_plural,
        help,
        indexed,
        shared
    )
)]
pub fn derive_field_group(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand::field_group(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declares the options of a select or multi-select field: an enum with unit variants.
/// Implements `oxleaf::schema::Options`, and `Clone`, `Copy`, `PartialEq` and `Eq`, which the
/// trait requires; do not derive those yourself.
///
/// Variant attributes: `#[label(...)]`, `#[option(value = "...")]`.
#[proc_macro_derive(
    Options,
    attributes(
        content_type,
        block,
        field_group,
        picker,
        tabs,
        option,
        field,
        label,
        label_plural,
        help,
        indexed,
        shared
    )
)]
pub fn derive_options(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand::options(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
