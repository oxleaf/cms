//! The content model of the UX fixture (docs/spec/admin-ux.md 4.2), declared as
//! docs/spec/content-model.md 12.1 shows it, with the labels of admin-ux.md 4.2 in full: the
//! starter kit's model (Page with blocks, Article, Category, Menu, Settings and `oxleaf::Seo`)
//! and what the admin tests need beyond it.
//!
//! A field that admin-ux.md 4.2 lists with a handle only has no `#[label]`: its label is the
//! humanized handle in every language.

use chrono::{DateTime, Utc};

use crate::prelude::*;

// --- Content types ------------------------------------------------------------------------------

/// A page: routable, with blocks; the type of the home leaf and of most of the tree.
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

/// A news article: routable, listed by the News panel.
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
    pub published_at: Option<DateTime<Utc>>,
    #[field(required)]
    #[indexed]
    #[shared]
    #[label(en = "Category", nl = "Categorie")]
    pub category: Option<Rel<Category>>,
    #[field(required, default = Format::Standard)]
    #[label(en = "Format", nl = "Vorm")]
    pub format: Format,
    pub tags: Vec<Tag>,
    #[shared]
    #[label(en = "Featured", nl = "Uitgelicht")]
    pub featured: bool,
    #[field(min = 1, max = 60)]
    #[label(en = "Reading time (minutes)", nl = "Leestijd (minuten)")]
    pub reading_time: Option<i64>,
    #[label(en = "Author email", nl = "E-mail auteur")]
    pub author_email: Option<Email>,
    #[field(accept(image))]
    #[shared]
    #[label(en = "Hero image", nl = "Hoofdafbeelding")]
    pub hero_image: Option<AssetId>,
    #[label(en = "Body", nl = "Tekst")]
    pub body: RichText,
    #[label(en = "Call to action link", nl = "Call-to-actionlink")]
    pub cta: Option<Link>,
    #[field(max = 3)]
    #[label(en = "Related articles", nl = "Gerelateerde artikelen")]
    pub related: Vec<Rel<Article>>,
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A news category: routable, listed by the Categories panel and the target of
/// `article.category`.
#[derive(ContentType)]
#[label(en = "Category", nl = "Categorie")]
#[label_plural(en = "Categories", nl = "Categorieën")]
pub struct Category {
    #[field(required, max = 60)]
    pub title: String,
    #[field(multiline, max = 300)]
    pub description: String,
}

/// A menu: non-routable, previewed on the home page. Has the implicit title field.
#[derive(ContentType)]
#[content_type(non_routable, preview = "/")]
#[label(en = "Menu", nl = "Menu")]
pub struct Menu {
    #[field(max = 8)]
    pub items: List<MenuItem>,
}

/// The site settings: non-routable, without a preview. Has the implicit title field.
#[derive(ContentType)]
#[content_type(non_routable)]
#[label(en = "Settings", nl = "Instellingen")]
pub struct Settings {
    #[field(required, max = 80)]
    pub site_name: String,
    #[shared]
    pub contact_email: Option<Email>,
    #[field(max = 5)]
    pub social_links: List<SocialLink>,
}

// --- Field groups -------------------------------------------------------------------------------

/// One item of a menu.
#[derive(FieldGroup)]
pub struct MenuItem {
    #[field(required, max = 40)]
    pub label: String,
    #[field(required)]
    pub link: Option<Link>,
}

/// One social link of the settings.
#[derive(FieldGroup)]
pub struct SocialLink {
    #[field(required)]
    pub network: Option<Network>,
    #[field(required)]
    pub link: Option<Link>,
}

// --- Options ------------------------------------------------------------------------------------

/// The format of an article.
#[derive(Options, Debug)]
pub enum Format {
    Standard,
    #[label(en = "Long read")]
    Longread,
    Video,
}

/// The tags of an article.
#[derive(Options, Debug)]
pub enum Tag {
    News,
    Update,
    Event,
    Guide,
}

/// The network of a social link. The values are the brand names in lower case, as in the
/// `site-c` fixture (docs/spec/harness.md 7.7).
#[derive(Options, Debug)]
pub enum Network {
    Mastodon,
    #[option(value = "linkedin")]
    #[label(en = "LinkedIn")]
    LinkedIn,
    #[option(value = "github")]
    #[label(en = "GitHub")]
    GitHub,
}

// --- Blocks -------------------------------------------------------------------------------------

/// The blocks of a page, in picker order, under the picker groups of admin-ux.md 4.2.
#[derive(BlockSet)]
#[picker(
    layout(en = "Layout", nl = "Indeling"),
    content(en = "Content", nl = "Inhoud"),
    media(en = "Media")
)]
pub enum PageBlock {
    #[picker(layout)]
    Hero(Hero),
    #[picker(layout)]
    Columns(Columns),
    #[picker(content)]
    Text(Text),
    #[picker(content)]
    Quote(Quote),
    #[picker(content)]
    Cta(Cta),
    #[picker(media)]
    Image(Image),
    #[picker(media)]
    Gallery(Gallery),
}

/// The blocks of a Columns block: only Column ("Column only inside Columns").
#[derive(BlockSet)]
pub enum ColumnSet {
    Column(Column),
}

/// The blocks of a column.
#[derive(BlockSet)]
pub enum ColumnContent {
    Text(Text),
    Image(Image),
}

#[derive(Block)]
#[block(icon = "panel-top")]
#[help(en = "A large heading with a subheading and an image.")]
pub struct Hero {
    #[field(required, max = 80)]
    pub heading: String,
    #[field(max = 160)]
    pub subheading: String,
    #[field(accept(image))]
    pub image: Option<AssetId>,
}

#[derive(Block)]
#[block(icon = "columns-2")]
#[label(en = "Columns", nl = "Kolommen")]
#[help(en = "Two to four columns side by side.")]
pub struct Columns {
    #[field(min = 2, max = 4)]
    pub columns: Blocks<ColumnSet>,
}

#[derive(Block)]
#[block(icon = "rectangle-vertical")]
#[label(en = "Column", nl = "Kolom")]
#[help(en = "One column of a Columns block.")]
pub struct Column {
    #[field(max = 3)]
    pub content: Blocks<ColumnContent>,
}

#[derive(Block)]
#[block(icon = "text")]
#[label(en = "Text", nl = "Tekst")]
#[help(en = "Formatted text.")]
pub struct Text {
    #[field(required)]
    pub body: RichText,
}

#[derive(Block)]
#[block(icon = "quote")]
#[label(en = "Quote", nl = "Citaat")]
#[help(en = "A quotation and its author.")]
pub struct Quote {
    #[field(required, max = 280)]
    pub quote: String,
    #[field(max = 80)]
    pub author: String,
}

#[derive(Block)]
#[block(icon = "megaphone")]
#[label(en = "Call to action", nl = "Call-to-action")]
#[help(en = "A button that links somewhere.")]
pub struct Cta {
    #[field(required, max = 40)]
    pub label: String,
    #[field(required)]
    pub link: Option<Link>,
}

#[derive(Block)]
#[block(icon = "image")]
#[label(en = "Image", nl = "Afbeelding")]
#[help(en = "One image with a caption.")]
pub struct Image {
    #[field(required, accept(image))]
    pub image: Option<AssetId>,
    #[field(max = 160)]
    pub caption: String,
}

#[derive(Block)]
#[block(icon = "images")]
#[label(en = "Gallery", nl = "Galerij")]
#[help(en = "Two to six images.")]
pub struct Gallery {
    #[field(accept(image), min = 2, max = 6)]
    pub images: Vec<AssetId>,
}
