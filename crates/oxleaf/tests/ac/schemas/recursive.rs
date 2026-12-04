//! The schema `Recursive` (docs/spec/content-model.md 13.2): a block `section` whose blocks field
//! allows `section` and `note`. Registers `Tree`.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Tree {
    pub title: String,
    pub sections: Blocks<SectionSet>,
}

#[derive(Block)]
pub struct Section {
    pub heading: String,
    pub children: Blocks<SectionSet>,
}

#[derive(Block)]
pub struct Note {
    pub text: String,
}

#[derive(BlockSet)]
pub enum SectionSet {
    Section(Section),
    Note(Note),
}

pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Tree>();
    super::main_group(ox);
}
