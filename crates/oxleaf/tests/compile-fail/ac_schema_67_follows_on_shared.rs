// expect: `follows` is not allowed on a `#[shared]` field
//
// A shared field has the same value on every site, so it neither follows nor opts out.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    #[shared]
    #[field(follows = false)]
    pub code: String,
}

fn main() {}
