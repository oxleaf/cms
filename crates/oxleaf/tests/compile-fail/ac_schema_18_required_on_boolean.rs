// expect: `required` is not allowed on this field type
//
// AC-SCHEMA-18 (CE-10): a boolean field always has a value, so it cannot be required.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(required)]
    pub flag: bool,
}

fn main() {}
