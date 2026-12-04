// expect: can only be derived for a struct with named fields and no generics
//
// AC-SCHEMA-10 (CE-01): `ContentType` is derived for structs with named fields only.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub enum Page {
    A,
    B,
}

fn main() {}
