// expect: `table` is not allowed on this field type
//
// AC-SCHEMA-77: only a list of structs can be edited as a table.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(table)]
    pub tags: Vec<Tag>,
}

#[derive(Options)]
pub enum Tag {
    News,
}

fn main() {}
