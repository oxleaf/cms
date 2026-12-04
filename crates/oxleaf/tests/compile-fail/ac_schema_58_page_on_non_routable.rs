// expect: is only allowed on a routable content type
//
// AC-SCHEMA-58 (CE-16): only a routable content type renders with a page.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(non_routable, page = "Settings")]
pub struct Settings {
    pub title: String,
}

fn main() {}
