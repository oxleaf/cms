// expect: cannot be `#[shared]`
//
// AC-SCHEMA-15 (CE-08): a blocks field cannot be shared.

use oxleaf::prelude::*;

#[derive(Block)]
pub struct Text {
    pub body: RichText,
}

#[derive(BlockSet)]
pub enum PageBlock {
    Text(Text),
}

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[shared]
    pub blocks: Blocks<PageBlock>,
}

fn main() {}
