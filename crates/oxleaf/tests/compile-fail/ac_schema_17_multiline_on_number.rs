// expect: `multiline` is not allowed on this field type
//
// AC-SCHEMA-17 (CE-10): `multiline` applies to text fields only.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(multiline)]
    pub minutes: Option<i64>,
}

fn main() {}
