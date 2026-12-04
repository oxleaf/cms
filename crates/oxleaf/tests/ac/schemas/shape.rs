//! The schema `Shape` (docs/spec/content-model.md 13.6): site C's shape in small. Two site groups,
//! `brand-a` (sites `a-main`, `a-shop`) and `brand-b` (sites `b-main`, `b-shop`), all with locale
//! `nl`. Registers `Product` and `Brand`.

use oxleaf::prelude::*;

#[derive(ContentType)]
#[content_type(children(Product))]
pub struct Product {
    pub title: String,
    pub brand: Option<Rel<Brand>>,
    /// A Craft table field.
    pub specs: List<SpecRow>,
    pub blocks: Blocks<ShapeBlock>,
}

#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Brand {
    pub title: String,
}

#[derive(FieldGroup)]
pub struct SpecRow {
    #[field(required)]
    pub label: String,
    pub value: String,
    pub unit: Option<Unit>,
}

#[derive(Options, Debug)]
pub enum Unit {
    Mm,
    Kg,
}

#[derive(Block)]
pub struct Accordion {
    #[field(min = 1)]
    pub panels: Blocks<AccordionSet>,
}

#[derive(Block)]
pub struct AccordionPanel {
    #[field(required)]
    pub heading: String,
    pub content: Blocks<PanelContent>,
}

#[derive(Block)]
pub struct Note {
    pub text: String,
}

#[derive(BlockSet)]
pub enum ShapeBlock {
    Accordion(Accordion),
    Note(Note),
}

#[derive(BlockSet)]
pub enum AccordionSet {
    AccordionPanel(AccordionPanel),
}

#[derive(BlockSet)]
pub enum PanelContent {
    Note(Note),
}

pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Product>();
    ox.content_type::<Brand>();
    configure_sites(ox);
}

/// The two site groups alone, with the default role `admin`, for an app that loads its content
/// model as a description.
pub fn configure_sites(ox: &mut Oxleaf) {
    ox.site_group("brand-a", |group| {
        group.site("a-main", |site| site.locale("nl"));
        group.site("a-shop", |site| site.locale("nl"));
    });
    ox.site_group("brand-b", |group| {
        group.site("b-main", |site| site.locale("nl"));
        group.site("b-shop", |site| site.locale("nl"));
    });
    super::admin_role(ox);
}

/// Distinct addresses for the four sites: without them all four share one host and prefix.
pub const SITE_ORIGINS: [(&str, &str); 4] = [
    ("OXLEAF_SITE_A_MAIN_URL", "http://a-main.localhost:8000"),
    ("OXLEAF_SITE_A_SHOP_URL", "http://a-shop.localhost:8000"),
    ("OXLEAF_SITE_B_MAIN_URL", "http://b-main.localhost:8000"),
    ("OXLEAF_SITE_B_SHOP_URL", "http://b-shop.localhost:8000"),
];
