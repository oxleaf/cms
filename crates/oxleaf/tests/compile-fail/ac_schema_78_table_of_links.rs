// expect: `table` needs a field group with only
//
// AC-SCHEMA-78: a table's rows have fields, and each fits a cell.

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

#[derive(FieldGroup)]
pub struct Empty {}

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[field(table)]
    pub links: List<Row>,
    #[field(table)]
    pub notes: List<Note>,
    #[field(table)]
    pub nothing: List<Empty>,
}

fn main() {}
