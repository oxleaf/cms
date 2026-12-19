// expect: a non-routable content type cannot have a routable child
//
// AC-SCHEMA-23: a non-routable `Settings` cannot list the routable `Page` as a child.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
}

#[derive(ContentType)]
#[content_type(non_routable, children(Page))]
pub struct Settings {
    pub title: String,
}

fn main() {}
