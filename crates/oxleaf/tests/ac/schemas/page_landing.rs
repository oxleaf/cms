//! Two content type structs with one handle (AC-SCHEMA-41): `Page`, and `LandingPage` with
//! `#[content_type(handle = "page")]`, both registered.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Page {
    pub title: String,
}

#[derive(ContentType)]
#[content_type(handle = "page")]
pub struct LandingPage {
    pub title: String,
    pub intro: String,
}

pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<LandingPage>();
    super::main_group(ox);
}
