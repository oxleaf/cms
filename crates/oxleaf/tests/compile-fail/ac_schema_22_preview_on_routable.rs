// expect: is only allowed on a non-routable content type
//
// AC-SCHEMA-22: a routable content type previews at its own URL.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(preview = "/")]
pub struct Page {
    pub title: String,
}

fn main() {}
