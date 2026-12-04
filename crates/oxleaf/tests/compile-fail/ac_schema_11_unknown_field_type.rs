// expect: is not an Oxleaf field type
//
// AC-SCHEMA-11 (CE-04): a field's Rust type must be one of the table of content-model.md 2.4.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    pub extra: std::collections::HashMap<String, String>,
}

fn main() {}
