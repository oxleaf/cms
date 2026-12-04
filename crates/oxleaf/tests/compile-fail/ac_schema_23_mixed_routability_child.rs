// expect: routable and non-routable content types cannot be parent and child
//
// AC-SCHEMA-23 (CE-17): a routable `Page` cannot list the non-routable `Settings` as a child.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(children(Settings))]
pub struct Page {
    pub title: String,
}

#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Settings {
    pub title: String,
}

fn main() {}
