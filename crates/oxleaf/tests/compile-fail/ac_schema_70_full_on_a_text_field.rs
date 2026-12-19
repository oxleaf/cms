// expect: `full` is not allowed on this field type
//
// AC-SCHEMA-70: `full` applies to relation fields only.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(full)]
    pub intro: String,
}

fn main() {}
