// expect: is not an Oxleaf field type
//
// AC-SCHEMA-11: a field's Rust type must be a field type.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    pub extra: std::collections::HashMap<String, String>,
}

fn main() {}
