// expect: a content type has exactly one title field
//
// AC-SCHEMA-20 (CE-13): only one field carries `#[field(title)]`.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Book {
    #[field(title)]
    pub name: String,
    #[field(title)]
    pub subtitle: String,
}

fn main() {}
