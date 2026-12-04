//! The schema `Rich` (docs/spec/content-model.md 13.3): one rich text field per profile.
//! Registers `Rich` and the `Person` of 13.1. With it, `L_RICH` and the Rich lookup.

use oxleaf::prelude::*;
use oxleaf::schema::{AssetFacts, LeafFacts, RefLookup};

use super::kitchen::{L_KITCHEN, Person, TestLookup};

/// Has the implicit title field.
#[derive(ContentType)]
pub struct Rich {
    pub basic: RichText,
    #[field(
        allow(underline, strike, code, code_block, horizontal_rule, image),
        headings(1, 2, 3, 4, 5, 6)
    )]
    pub full: RichText,
    #[field(deny(
        bold,
        italic,
        link,
        heading,
        bullet_list,
        ordered_list,
        blockquote,
        hard_break
    ))]
    pub bare: RichText,
    #[field(link_types(email))]
    pub mail_only: RichText,
    #[field(required)]
    pub must: RichText,
}

/// The registration of `Rich`: `Rich` and `Person` in the group `main`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Rich>();
    ox.content_type::<Person>();
    super::main_group(ox);
}

/// A leaf of content type `rich`, known to the Rich lookup.
pub const L_RICH: &str = "55555555-5555-4555-8555-555555555555";

/// The Rich lookup: answers like the test lookup of 13.1, except that it does not know
/// `L_KITCHEN` and knows `L_RICH` as a leaf of content type `rich`.
pub struct RichLookup;

impl RefLookup for RichLookup {
    fn leaf(&self, id: LeafId) -> Option<LeafFacts> {
        match id.to_string().as_str() {
            L_KITCHEN => None,
            L_RICH => Some(LeafFacts {
                content_type: "rich".to_owned(),
            }),
            _ => TestLookup.leaf(id),
        }
    }

    fn asset(&self, id: AssetId) -> Option<AssetFacts> {
        TestLookup.asset(id)
    }
}
