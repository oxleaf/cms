// expect: the title field must be a single-line text field
//
// AC-SCHEMA-57 (CE-14): the title field is a single-line text field.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    #[field(title)]
    pub minutes: Option<i64>,
}

fn main() {}
