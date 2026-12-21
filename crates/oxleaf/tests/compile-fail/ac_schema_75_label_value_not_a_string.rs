// expect: labels take language = "text" pairs
//
// AC-SCHEMA-75: a label value is a string literal, not a constant that holds one.

use oxleaf::prelude::*;

const TITLE: &str = "Title";

#[derive(ContentType)]
pub struct Page {
    #[label(en = TITLE)]
    pub title: String,
}

fn main() {}
