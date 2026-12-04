//! The schema `Titled` (docs/spec/content-model.md 13.2). Registers `Book` and `AudioBook`.

use oxleaf::prelude::*;

#[derive(ContentType)]
pub struct Book {
    #[field(title, required)]
    pub name: String,
    #[field(width = "half")]
    #[help(en = "Shown on the cover.", nl = "Staat op de omslag.")]
    pub subtitle: String,
}

/// Handle `audio-book`.
#[derive(ContentType)]
pub struct AudioBook {
    pub title: String,
    pub minutes: Option<i64>,
}

pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Book>();
    ox.content_type::<AudioBook>();
    super::main_group(ox);
}
