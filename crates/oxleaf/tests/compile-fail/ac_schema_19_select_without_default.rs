// expect: needs `#[field(default = ...)]` or an `Option`
//
// AC-SCHEMA-19 (CE-12): a select field without `Option` always has a value and needs a default.

use oxleaf::prelude::*;

#[derive(Options)]
pub enum Mode {
    Fast,
    Slow,
}

#[derive(ContentType)]
pub struct Page {
    pub title: String,
    pub mode: Mode,
}

fn main() {}
