// expect: a preview target is a path that starts with /
//
// AC-SCHEMA-61: a preview target is a path literal.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(non_routable, preview = "home")]
pub struct Settings {
    pub title: String,
}

fn main() {}
