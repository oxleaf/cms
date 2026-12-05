//! The schema `Kitchen` (docs/spec/content-model.md 13.1): one field of every type. Registers
//! `Kitchen` and `Person`. With it, the fixed identifiers of 13.1 and the test lookup.

// docs/spec/content-model.md 15 #1: the helper attributes of the derives do not collide with what
// `laravel::prelude` brings into scope. This module declares `Kitchen` next to it, so every gate
// that compiles the tests checks it.
#[allow(
    unused_imports,
    reason = "the import is the check of content-model.md 15 #1, not a use"
)]
use laravel::prelude::*;

use laravel::time::Timestamp;
use laravel::time::civil::Date;
use oxleaf::prelude::*;
use oxleaf::schema::{AssetFacts, AssetKind, LeafFacts, RefLookup};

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
    pub starts_at: Option<Timestamp>,
    pub day: Option<Date>,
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

// --- Fixed identifiers and the test lookup (13.1) ----------------------------------------------

/// A leaf of content type `person`.
pub const L_PERSON: &str = "11111111-1111-4111-8111-111111111111";
/// A leaf of content type `kitchen`.
pub const L_KITCHEN: &str = "22222222-2222-4222-8222-222222222222";
/// A leaf the test lookup does not know.
pub const L_UNKNOWN: &str = "33333333-3333-4333-8333-333333333333";
/// Assets of kind `image`.
pub const A_IMAGE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1";
pub const A_IMAGE2: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2";
pub const A_IMAGE3: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa3";
pub const A_IMAGE4: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa4";
/// An asset of kind `document`.
pub const A_DOC: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
/// Block and item identifiers.
pub const U1: &str = "c0000000-0000-4000-8000-000000000001";
pub const U2: &str = "c0000000-0000-4000-8000-000000000002";
pub const U3: &str = "c0000000-0000-4000-8000-000000000003";
pub const U4: &str = "c0000000-0000-4000-8000-000000000004";
pub const U5: &str = "c0000000-0000-4000-8000-000000000005";
pub const U6: &str = "c0000000-0000-4000-8000-000000000006";

/// The test lookup: knows `L_PERSON` as a `person`, `L_KITCHEN` as a `kitchen`, `A_IMAGE` to
/// `A_IMAGE4` as images and `A_DOC` as a document; every other identifier is unknown.
pub struct TestLookup;

impl RefLookup for TestLookup {
    fn leaf(&self, id: LeafId) -> Option<LeafFacts> {
        let content_type = match id.to_string().as_str() {
            L_PERSON => "person",
            L_KITCHEN => "kitchen",
            _ => return None,
        };
        Some(LeafFacts {
            content_type: content_type.to_owned(),
        })
    }

    fn asset(&self, id: AssetId) -> Option<AssetFacts> {
        let kind = match id.to_string().as_str() {
            A_IMAGE | A_IMAGE2 | A_IMAGE3 | A_IMAGE4 => AssetKind::Image,
            A_DOC => AssetKind::Document,
            _ => return None,
        };
        Some(AssetFacts { kind })
    }
}
