//! A variant of `Kitchen` (AC-SCHEMA-43): without `Person` registered, without the fields
//! `owner`, `friends` and `any`, and with `children(Kitchen, Shelf)` where `Shelf` is a routable
//! content type that is not registered.

use laravel::time::Timestamp;
use laravel::time::civil::Date;
use oxleaf::prelude::*;

use super::kitchen::{KBlock, Level, Meta, Mode, Row, Tag};

#[derive(ContentType)]
#[content_type(children(Kitchen, Shelf))]
#[tabs(main(en = "Main"), extra(en = "Extra"))]
pub struct Kitchen {
    #[field(required, max = 20)]
    #[indexed]
    pub title: String,
    #[field(multiline)]
    pub notes: String,
    #[field(min = 1, max = 60)]
    pub minutes: Option<i64>,
    #[field(default = 3, min = 1, max = 5)]
    pub stars: i64,
    #[field(min = 0.0, max = 1.0)]
    pub ratio: Option<f64>,
    pub flag: bool,
    #[field(required)]
    #[indexed]
    #[shared]
    pub starts_at: Option<Timestamp>,
    pub day: Option<Date>,
    pub contact: Option<Email>,
    #[field(default = Mode::Fast)]
    pub mode: Mode,
    pub level: Option<Level>,
    #[field(min = 1, max = 2)]
    pub tags: Vec<Tag>,
    #[field(accept(image))]
    pub cover: Option<AssetId>,
    #[field(accept(image), min = 2, max = 3)]
    pub gallery: Vec<AssetId>,
    #[field(link_types(page, url))]
    pub cta: Option<Link>,
    pub link: Option<Link>,
    #[field(tab = "extra")]
    pub body: RichText,
    #[field(tab = "extra", min = 1, max = 3)]
    pub blocks: Blocks<KBlock>,
    #[field(tab = "extra")]
    pub meta: Meta,
    #[field(tab = "extra", max = 2)]
    pub rows: List<Row>,
}

/// Routable, and never registered.
#[derive(ContentType)]
pub struct Shelf {
    pub title: String,
}

/// Registers only this `Kitchen`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Kitchen>();
    super::main_group(ox);
}
