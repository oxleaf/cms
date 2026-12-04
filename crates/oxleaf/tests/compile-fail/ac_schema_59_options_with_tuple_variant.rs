// expect: can only be derived for an enum with unit variants
//
// AC-SCHEMA-59 (CE-19): the variants of an `Options` enum carry no data.

use oxleaf::prelude::*;

#[derive(Options)]
pub enum Tag {
    Red(u8),
    Green,
}

fn main() {}
