use laravel::time::Timestamp;
use oxleaf::prelude::*;

use super::Category;

/// A news article, listed under the News page and on its category's page.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
#[label(en = "Article", nl = "Artikel")]
#[label_plural(en = "Articles", nl = "Artikelen")]
pub struct Article {
    #[field(required, max = 120)]
    #[label(en = "Title", nl = "Titel")]
    pub title: String,
    #[field(multiline, max = 300)]
    #[label(en = "Summary", nl = "Samenvatting")]
    pub summary: String,
    #[field(required)]
    #[indexed]
    #[shared]
    #[label(en = "Published at", nl = "Publicatiedatum")]
    pub published_at: Option<Timestamp>,
    #[field(required)]
    #[indexed]
    #[shared]
    #[label(en = "Category", nl = "Categorie")]
    pub category: Option<Rel<Category>>,
    #[field(accept(image))]
    #[shared]
    #[label(en = "Hero image", nl = "Hoofdafbeelding")]
    pub hero_image: Option<AssetId>,
    #[label(en = "Body", nl = "Tekst")]
    pub body: RichText,
    #[field(tab = "seo")]
    pub seo: Seo,
}
