// expect: unknown option `maximum`
//
// AC-SCHEMA-27 (CE-11): `#[field(...)]` takes only the keys of content-model.md 2.5.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    #[field(maximum = 3)]
    pub title: String,
}

fn main() {}
