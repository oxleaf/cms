// expect: handles must be lowercase kebab-case
//
// AC-SCHEMA-24 (CE-18): an explicit handle is a type handle.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(handle = "Blog_Post")]
pub struct BlogPost {
    pub title: String,
}

fn main() {}
