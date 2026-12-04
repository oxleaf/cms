// expect: mismatched types
//
// AC-SCHEMA-30 (CE-24): a default is an expression of the field's value type.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(default = "three")]
    pub stars: i64,
}

fn main() {}
