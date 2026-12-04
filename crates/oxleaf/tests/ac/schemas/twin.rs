//! The schema `Twin` (docs/spec/content-model.md 13.2): one struct `Teaser` that derives both
//! `ContentType` and `Block`. Registers `TwinPage` and `Teaser`.

use oxleaf::prelude::*;

#[derive(ContentType, Block)]
pub struct Teaser {
    #[field(required, max = 80)]
    pub title: String,
    pub link: Option<Link>,
}

#[derive(ContentType)]
#[content_type(handle = "page", children(Teaser))]
pub struct TwinPage {
    pub title: String,
    pub blocks: Blocks<TwinBlock>,
}

#[derive(BlockSet)]
pub enum TwinBlock {
    Teaser(Teaser),
}

pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<TwinPage>();
    ox.content_type::<Teaser>();
    super::main_group(ox);
}
