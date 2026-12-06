// expect: unknown option `maximum`
//
// AC-SCHEMA-27: `#[field(...)]` takes only its known keys.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    #[field(maximum = 3)]
    pub title: String,
}

fn main() {}
