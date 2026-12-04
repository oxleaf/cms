// expect: a block set needs at least one block
//
// AC-SCHEMA-56 (CE-03): a block set allows at least one block.

use oxleaf::prelude::*;

#[derive(BlockSet)]
pub enum Empty {}

fn main() {}
