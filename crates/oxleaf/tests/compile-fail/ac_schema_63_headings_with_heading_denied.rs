// expect: `headings` is not allowed on this field type
//
// AC-SCHEMA-63 (CE-10, content-model.md 7.2): heading levels need the `heading` feature.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(deny(heading), headings(2))]
    pub body: RichText,
}

fn main() {}
