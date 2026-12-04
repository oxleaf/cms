//! A block set that wraps two block structs with one handle (AC-SCHEMA-42): `Note`, and `Memo`
//! with `#[block(handle = "note")]`.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Board {
    pub title: String,
    pub items: Blocks<BoardBlock>,
}

#[derive(Block)]
pub struct Note {
    pub text: String,
}

#[derive(Block)]
#[block(handle = "note")]
pub struct Memo {
    pub text: String,
}

#[derive(BlockSet)]
pub enum BoardBlock {
    Note(Note),
    Memo(Memo),
}

pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Board>();
    super::main_group(ox);
}
