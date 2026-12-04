// expect: `min` must not be greater than `max`
//
// AC-SCHEMA-31 (CE-22): `min` is at most `max`.

use oxleaf::prelude::*;

#[derive(FieldGroup)]
pub struct Row {
    pub name: String,
}

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(min = 5, max = 2)]
    pub rows: List<Row>,
}

fn main() {}
