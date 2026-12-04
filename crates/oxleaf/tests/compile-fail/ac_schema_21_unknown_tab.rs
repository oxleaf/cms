// expect: unknown tab 
//
// AC-SCHEMA-21 (CE-15): `tab` names a tab of `#[tabs(...)]`.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[tabs(main(en = "Main"))]
pub struct Page {
    pub title: String,
    #[field(tab = "extra")]
    pub notes: String,
}

fn main() {}
