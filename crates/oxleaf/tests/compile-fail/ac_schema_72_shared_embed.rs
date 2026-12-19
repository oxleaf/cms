// expect: a field of this type cannot be `#[shared]`
//
// AC-SCHEMA-72: an embed field is never shared: its title and caption belong to one site.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[shared]
    pub video: Option<Embed>,
}

fn main() {}
