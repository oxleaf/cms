use oxleaf::prelude::*;

use super::{Article, Category, PageBlock};

/// A page of the site tree, built from blocks.
#[derive(ContentType)]
#[content_type(children(Page, Article, Category))]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
#[label(en = "Page", nl = "Pagina")]
#[label_plural(en = "Pages", nl = "Pagina's")]
pub struct Page {
    #[field(required, max = 120)]
    #[label(en = "Title", nl = "Titel")]
    pub title: String,
    #[field(max = 80)]
    #[label(en = "Blocks", nl = "Blokken")]
    pub blocks: Blocks<PageBlock>,
    #[field(tab = "seo")]
    pub seo: Seo,
}
