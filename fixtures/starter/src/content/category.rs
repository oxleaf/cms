use oxleaf::prelude::*;

/// A news category; its page lists the articles that name it.
#[derive(ContentType)]
#[label(en = "Category", nl = "Categorie")]
#[label_plural(en = "Categories", nl = "Categorieën")]
pub struct Category {
    #[field(required, max = 60)]
    pub title: String,
    #[field(multiline, max = 300)]
    pub description: String,
}
