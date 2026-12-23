//! The schema `Media` of the embed field type (content-model.md 6.14).
//!
//! - Content type `episode` (routable): `title`, `video` (embed, required) and `extra` (embed).
//! - The default site group and role of [`super::main_group`].

use oxleaf::prelude::*;

/// `episode`: routable, with two embed fields.
#[derive(ContentType)]
pub struct Episode {
    pub title: String,
    #[field(required)]
    pub video: Option<Embed>,
    pub extra: Option<Embed>,
}

/// `story`: routable, with a text in which videos may stand. Not part of `Media`: a test registers
/// it.
#[derive(ContentType)]
pub struct Story {
    pub title: String,
    #[field(allow(embed))]
    pub body: RichText,
}

/// The registration of `Media`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Episode>();
    super::main_group(ox);
}
