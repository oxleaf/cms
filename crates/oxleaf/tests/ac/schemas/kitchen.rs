//! The schema `Kitchen` (docs/spec/content-model.md 13.1): one field of every type. Registers
//! `Kitchen` and `Person`.

// docs/spec/content-model.md 15 #1: the helper attributes of the derives do not collide with what
// `laravel::prelude` brings into scope. This module declares `Kitchen` next to it, so every gate
// that compiles the tests checks it.
#[allow(
    unused_imports,
    reason = "the import is the check of content-model.md 15 #1, not a use"
)]
use laravel::prelude::*;

use chrono::{DateTime, NaiveDate, Utc};
use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(children(Kitchen))]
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
    pub starts_at: Option<DateTime<Utc>>,
    pub day: Option<NaiveDate>,
    pub contact: Option<Email>,
    #[field(default = Mode::Fast)]
    pub mode: Mode,
    pub level: Option<Level>,
    #[field(min = 1, max = 2)]
    pub tags: Vec<Tag>,
    #[field(required)]
    pub owner: Option<Rel<Person>>,
    #[field(max = 2)]
    pub friends: Vec<Rel<Person>>,
    #[field(to(Kitchen, Person))]
    pub any: Option<Rel>,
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

/// Has the implicit title field.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Person {
    pub bio: String,
}

#[derive(Options, Debug)]
pub enum Mode {
    Fast,
    Slow,
}

#[derive(Options, Debug)]
pub enum Level {
    Low,
    High,
}

#[derive(Options, Debug)]
pub enum Tag {
    Red,
    Green,
    Blue,
}

#[derive(Block)]
pub struct Note {
    #[field(required, max = 10)]
    pub text: String,
    pub see: Option<Rel<Kitchen>>,
}

#[derive(Block)]
#[block(handle = "box")]
pub struct BoxBlock {
    #[field(min = 1, max = 2)]
    pub items: Blocks<InnerBlock>,
}

#[derive(BlockSet)]
pub enum KBlock {
    Note(Note),
    Box(BoxBlock),
}

#[derive(BlockSet)]
pub enum InnerBlock {
    Note(Note),
}

#[derive(FieldGroup)]
pub struct Meta {
    #[field(max = 30)]
    #[indexed]
    pub keywords: String,
    #[shared]
    pub score: Option<i64>,
}

#[derive(FieldGroup)]
pub struct Row {
    #[field(required)]
    pub name: String,
    pub amount: Option<f64>,
    pub doc: Option<AssetId>,
}

/// The registration of `Kitchen`: `Kitchen` and `Person` in the group `main`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Kitchen>();
    ox.content_type::<Person>();
    super::main_group(ox);
}
