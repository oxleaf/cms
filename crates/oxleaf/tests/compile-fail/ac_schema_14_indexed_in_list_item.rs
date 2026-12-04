// expect: is not allowed inside a block or a list item
//
// AC-SCHEMA-14 (CE-26): a field group with an indexed field cannot be the item of a list.

use oxleaf::prelude::*;

#[derive(FieldGroup)]
pub struct Row {
    #[indexed]
    pub name: String,
}

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    pub rows: List<Row>,
}

fn main() {}
