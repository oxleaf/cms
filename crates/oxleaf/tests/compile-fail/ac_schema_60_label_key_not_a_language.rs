// expect: labels take language = "text" pairs
//
// AC-SCHEMA-60 (CE-23): label keys are two-letter language codes.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    #[label(english = "Title")]
    pub title: String,
}

fn main() {}
