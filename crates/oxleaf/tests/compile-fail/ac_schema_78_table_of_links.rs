// expect: `table` needs a field group with only
//
// AC-SCHEMA-78: every field of a table's rows fits a cell.

use oxleaf::prelude::*;

#[derive(FieldGroup)]
pub struct Row {
    pub label: String,
    pub link: Option<Link>,
}

#[derive(FieldGroup)]
pub struct Note {
    pub label: String,
    #[field(multiline)]
    pub text: String,
}

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(table)]
    pub links: List<Row>,
    #[field(table)]
    pub notes: List<Note>,
}

fn main() {}
