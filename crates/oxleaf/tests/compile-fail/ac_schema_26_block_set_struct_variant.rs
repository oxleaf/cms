// expect: can only be derived for an enum whose variants each wrap one block type
//
// AC-SCHEMA-26 (CE-02): each variant of a block set wraps one block type.

use oxleaf::prelude::*;

#[derive(BlockSet)]
pub enum B {
    Text { body: String },
}

fn main() {}
