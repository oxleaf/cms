// expect: duplicate option value
//
// AC-SCHEMA-29: the options of an `Options` enum have distinct values.

use oxleaf::prelude::*;

#[derive(Options)]
pub enum Tag {
    #[option(value = "red")]
    Red,
    #[option(value = "red")]
    Crimson,
}

fn main() {}
