// expect: is not allowed inside a block or a list item
//
// AC-SCHEMA-13 (CE-26): a block's fields are never shared.

use oxleaf::prelude::*;

#[derive(Block)]
pub struct Hero {
    #[shared]
    pub heading: String,
}

fn main() {}
