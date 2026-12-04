// expect: field handles must match ^[a-z][a-z0-9_]*$
//
// AC-SCHEMA-25 (CE-06): a field handle never starts with `_`.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    pub _hidden: String,
}

fn main() {}
