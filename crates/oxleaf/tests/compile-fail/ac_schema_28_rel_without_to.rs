// expect: needs `to(...)`
//
// AC-SCHEMA-28 (CE-21): `Rel` without a type parameter names its targets with `to(...)`.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    pub any: Option<Rel>,
}

fn main() {}
