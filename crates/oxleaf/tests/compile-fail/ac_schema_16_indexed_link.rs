// expect: cannot be `#[indexed]`
//
// AC-SCHEMA-16 (CE-09): a link field cannot be indexed.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[indexed]
    pub cta: Option<Link>,
}

fn main() {}
