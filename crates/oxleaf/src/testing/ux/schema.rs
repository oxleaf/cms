//! The content model of the UX fixture, with its labels in full: the starter kit's model (Page with
//! blocks, Article, Category, Menu, Settings and `oxleaf::Seo`) and what the admin tests need
//! beyond it.
//!
//! A field the fixture names by its handle only has no `#[label]`: its label is the humanized
//! handle in every language.

use laravel::time::Timestamp;

use crate::prelude::*;

/// A page: routable, with blocks; the type of the home leaf and of most of the tree.
#[derive(ContentType)]
#[content_type(children(Page, Article, Category))]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
#[label(en = "Page", nl = "Pagina")]
#[label_plural(en = "Pages", nl = "Pagina's")]
pub struct Page {
    /// The page title: required, at most 120 characters.
    #[field(required, max = 120)]
    #[label(en = "Title", nl = "Titel")]
    pub title: String,
    /// The page's blocks, at most 80.
    #[field(max = 80)]
    #[label(en = "Blocks", nl = "Blokken")]
    pub blocks: Blocks<PageBlock>,
    /// The SEO fields, on the SEO tab.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A news article: routable, listed by the News panel.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
#[label(en = "Article", nl = "Artikel")]
#[label_plural(en = "Articles", nl = "Artikelen")]
pub struct Article {
    /// The article title: required, at most 120 characters.
    #[field(required, max = 120)]
    #[label(en = "Title", nl = "Titel")]
    pub title: String,
    /// A short summary over several lines, at most 300 characters.
    #[field(multiline, max = 300)]
    #[label(en = "Summary", nl = "Samenvatting")]
    pub summary: String,
    /// The publication date: required, indexed and shared by the sites of the group.
    #[field(required)]
    #[indexed]
    #[shared]
    #[label(en = "Published at", nl = "Publicatiedatum")]
    pub published_at: Option<Timestamp>,
    /// The article's category: required, indexed and shared by the sites of the group.
    #[field(required)]
    #[indexed]
    #[shared]
    #[label(en = "Category", nl = "Categorie")]
    pub category: Option<Rel<Category>>,
    /// The article's format; standard by default.
    #[field(required, default = Format::Standard)]
    #[label(en = "Format", nl = "Vorm")]
    pub format: Format,
    /// The article's tags.
    pub tags: Vec<Tag>,
    /// Whether the article is featured; shared by the sites of the group.
    #[shared]
    #[label(en = "Featured", nl = "Uitgelicht")]
    pub featured: bool,
    /// The reading time in minutes, from 1 to 60.
    #[field(min = 1, max = 60)]
    #[label(en = "Reading time (minutes)", nl = "Leestijd (minuten)")]
    pub reading_time: Option<i64>,
    /// The author's email address.
    #[label(en = "Author email", nl = "E-mail auteur")]
    pub author_email: Option<Email>,
    /// The hero image: an image asset, shared by the sites of the group.
    #[field(accept(image))]
    #[shared]
    #[label(en = "Hero image", nl = "Hoofdafbeelding")]
    pub hero_image: Option<AssetId>,
    /// The article text.
    #[label(en = "Body", nl = "Tekst")]
    pub body: RichText,
    /// The link of the call to action.
    #[label(en = "Call to action link", nl = "Call-to-actionlink")]
    pub cta: Option<Link>,
    /// Related articles, at most 3.
    #[field(max = 3)]
    #[label(en = "Related articles", nl = "Gerelateerde artikelen")]
    pub related: Vec<Rel<Article>>,
    /// The SEO fields, on the SEO tab.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// Article in the video fixture: the seeded article with a video, and videos in its text.
#[derive(ContentType)]
#[content_type(handle = "article", page = "Article")]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
#[label(en = "Article", nl = "Artikel")]
#[label_plural(en = "Articles", nl = "Artikelen")]
pub struct ArticleWithVideo {
    /// The article title: required, at most 120 characters.
    #[field(required, max = 120)]
    #[label(en = "Title", nl = "Titel")]
    pub title: String,
    /// A short summary over several lines, at most 300 characters.
    #[field(multiline, max = 300)]
    #[label(en = "Summary", nl = "Samenvatting")]
    pub summary: String,
    /// The publication date: required, indexed and shared by the sites of the group.
    #[field(required)]
    #[indexed]
    #[shared]
    #[label(en = "Published at", nl = "Publicatiedatum")]
    pub published_at: Option<Timestamp>,
    /// The article's category: required, indexed and shared by the sites of the group.
    #[field(required)]
    #[indexed]
    #[shared]
    #[label(en = "Category", nl = "Categorie")]
    pub category: Option<Rel<Category>>,
    /// The article's format; standard by default.
    #[field(required, default = Format::Standard)]
    #[label(en = "Format", nl = "Vorm")]
    pub format: Format,
    /// The article's tags.
    pub tags: Vec<Tag>,
    /// Whether the article is featured; shared by the sites of the group.
    #[shared]
    #[label(en = "Featured", nl = "Uitgelicht")]
    pub featured: bool,
    /// The reading time in minutes, from 1 to 60.
    #[field(min = 1, max = 60)]
    #[label(en = "Reading time (minutes)", nl = "Leestijd (minuten)")]
    pub reading_time: Option<i64>,
    /// The author's email address.
    #[label(en = "Author email", nl = "E-mail auteur")]
    pub author_email: Option<Email>,
    /// The hero image: an image asset, shared by the sites of the group.
    #[field(accept(image))]
    #[shared]
    #[label(en = "Hero image", nl = "Hoofdafbeelding")]
    pub hero_image: Option<AssetId>,
    /// The article's video.
    #[label(en = "Video", nl = "Video")]
    pub video: Option<Embed>,
    /// The article text, in which videos may stand.
    #[field(allow(embed))]
    #[label(en = "Body", nl = "Tekst")]
    pub body: RichText,
    /// The link of the call to action.
    #[label(en = "Call to action link", nl = "Call-to-actionlink")]
    pub cta: Option<Link>,
    /// Related articles, at most 3.
    #[field(max = 3)]
    #[label(en = "Related articles", nl = "Gerelateerde artikelen")]
    pub related: Vec<Rel<ArticleWithVideo>>,
    /// The SEO fields, on the SEO tab.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A news category: routable, listed by the Categories panel and the target of
/// `article.category`.
#[derive(ContentType)]
#[label(en = "Category", nl = "Categorie")]
#[label_plural(en = "Categories", nl = "Categorieën")]
pub struct Category {
    /// The category title: required, at most 60 characters.
    #[field(required, max = 60)]
    pub title: String,
    /// A description over several lines, at most 300 characters.
    #[field(multiline, max = 300)]
    pub description: String,
}

/// Category in the owned-children fixture, with the same fields as the seeded category.
#[derive(ContentType)]
#[content_type(
    handle = "category",
    page = "Category",
    children(Variant, Page, Specification)
)]
#[label(en = "Category", nl = "Categorie")]
#[label_plural(en = "Categories", nl = "Categorieën")]
pub struct CategoryWithChildren {
    #[field(required, max = 60)]
    pub title: String,
    #[field(multiline, max = 300)]
    pub description: String,
}

#[derive(ContentType)]
#[content_type(non_routable)]
#[label(en = "Variant", nl = "Variant")]
pub struct Variant {
    #[field(required)]
    pub title: String,
}

#[derive(ContentType)]
#[content_type(non_routable)]
#[label(en = "Specification", nl = "Specificatie")]
pub struct Specification {
    #[field(required)]
    pub title: String,
}

/// A menu: non-routable, previewed on the home page. Has the implicit title field.
#[derive(ContentType)]
#[content_type(non_routable, preview = "/")]
#[label(en = "Menu", nl = "Menu")]
pub struct Menu {
    /// The menu's items, at most 8.
    #[field(max = 8)]
    pub items: List<MenuItem>,
}

/// The site settings: non-routable, without a preview. Has the implicit title field.
#[derive(ContentType)]
#[content_type(non_routable)]
#[label(en = "Settings", nl = "Instellingen")]
pub struct Settings {
    /// The site's name: required, at most 80 characters.
    #[field(required, max = 80)]
    pub site_name: String,
    /// The contact email address, shared by the sites of the group.
    #[shared]
    pub contact_email: Option<Email>,
    /// The social links, at most 5.
    #[field(max = 5)]
    pub social_links: List<SocialLink>,
}

/// The site settings with opening hours, which the admin edits as a table.
#[derive(ContentType)]
#[content_type(non_routable, handle = "settings")]
#[label(en = "Settings", nl = "Instellingen")]
pub struct SettingsWithHours {
    /// The site's name: required, at most 80 characters.
    #[field(required, max = 80)]
    pub site_name: String,
    /// The contact email address, shared by the sites of the group.
    #[shared]
    pub contact_email: Option<Email>,
    /// The social links, at most 5.
    #[field(max = 5)]
    pub social_links: List<SocialLink>,
    /// The opening hours, at most 7 rows.
    #[field(table, max = 7)]
    #[label(en = "Opening hours", nl = "Openingstijden")]
    pub opening_hours: List<OpeningHours>,
}

/// The opening hours of one day.
#[derive(FieldGroup)]
pub struct OpeningHours {
    /// The day: required, at most 20 characters.
    #[field(required, max = 20)]
    #[label(en = "Day", nl = "Dag")]
    pub day: String,
    /// When it opens and closes.
    #[label(en = "Hours", nl = "Tijden")]
    #[help(en = "For example 09:00–17:00", nl = "Bijvoorbeeld 09:00–17:00")]
    pub hours: String,
    /// How many people may come in, from 1 to 500.
    #[field(min = 1, max = 500)]
    #[label(en = "Places", nl = "Plaatsen")]
    pub places: Option<i64>,
    /// For whom it is open.
    #[label(en = "Open to", nl = "Open voor")]
    pub audience: Option<Audience>,
    /// The day from which the row applies.
    #[label(en = "From", nl = "Vanaf")]
    pub from: Option<laravel::time::civil::Date>,
    /// Whether it is closed.
    #[label(en = "Closed", nl = "Gesloten")]
    pub closed: bool,
}

/// For whom the site's organisation is open.
#[derive(Options, Debug)]
pub enum Audience {
    /// `everyone`.
    #[label(en = "Everyone", nl = "Iedereen")]
    Everyone,
    /// `members`.
    #[label(en = "Members", nl = "Leden")]
    Members,
}

/// One item of a menu.
#[derive(FieldGroup)]
pub struct MenuItem {
    /// The item's text: required, at most 40 characters.
    #[field(required, max = 40)]
    pub label: String,
    /// Where the item links to: required.
    #[field(required)]
    pub link: Option<Link>,
}

/// One social link of the settings.
#[derive(FieldGroup)]
pub struct SocialLink {
    /// The social network: required.
    #[field(required)]
    pub network: Option<Network>,
    /// The link to the profile: required.
    #[field(required)]
    pub link: Option<Link>,
}

/// The format of an article.
#[derive(Options, Debug)]
pub enum Format {
    /// `standard`: the default format.
    Standard,
    /// `longread`: a long read.
    #[label(en = "Long read")]
    Longread,
    /// `video`: a video article.
    Video,
}

/// The tags of an article.
#[derive(Options, Debug)]
pub enum Tag {
    /// `news`.
    News,
    /// `update`.
    Update,
    /// `event`.
    Event,
    /// `guide`.
    Guide,
}

/// The network of a social link. The values are the brand names in lower case, as in the `site-c`
/// fixture.
#[derive(Options, Debug)]
pub enum Network {
    /// `mastodon`: Mastodon.
    Mastodon,
    /// `linkedin`: LinkedIn.
    #[option(value = "linkedin")]
    #[label(en = "LinkedIn")]
    LinkedIn,
    /// `github`: GitHub.
    #[option(value = "github")]
    #[label(en = "GitHub")]
    GitHub,
}

/// The blocks of a page, in picker order, under the picker groups of the UX fixture.
#[derive(BlockSet)]
#[picker(
    layout(en = "Layout", nl = "Indeling"),
    content(en = "Content", nl = "Inhoud"),
    media(en = "Media")
)]
pub enum PageBlock {
    /// A hero, in the Layout group.
    #[picker(layout)]
    Hero(Hero),
    /// Columns, in the Layout group.
    #[picker(layout)]
    Columns(Columns),
    /// Formatted text, in the Content group.
    #[picker(content)]
    Text(Text),
    /// A quote, in the Content group.
    #[picker(content)]
    Quote(Quote),
    /// A call to action, in the Content group.
    #[picker(content)]
    Cta(Cta),
    /// One image, in the Media group.
    #[picker(media)]
    Image(Image),
    /// A gallery, in the Media group.
    #[picker(media)]
    Gallery(Gallery),
}

/// The blocks of a Columns block: only Column ("Column only inside Columns").
#[derive(BlockSet)]
pub enum ColumnSet {
    /// One column.
    Column(Column),
}

/// The blocks of a column.
#[derive(BlockSet)]
pub enum ColumnContent {
    /// Formatted text.
    Text(Text),
    /// One image.
    Image(Image),
}

/// A hero block: a large heading with a subheading and an image.
#[derive(Block)]
#[block(icon = "panel-top")]
#[help(en = "A large heading with a subheading and an image.")]
pub struct Hero {
    /// The heading: required, at most 80 characters.
    #[field(required, max = 80)]
    pub heading: String,
    /// The subheading, at most 160 characters.
    #[field(max = 160)]
    pub subheading: String,
    /// An image asset beside the heading.
    #[field(accept(image))]
    pub image: Option<AssetId>,
}

/// A columns block: two to four columns side by side.
#[derive(Block)]
#[block(icon = "columns-2")]
#[label(en = "Columns", nl = "Kolommen")]
#[help(en = "Two to four columns side by side.")]
pub struct Columns {
    /// The columns, from 2 to 4.
    #[field(min = 2, max = 4)]
    pub columns: Blocks<ColumnSet>,
}

/// One column of a Columns block.
#[derive(Block)]
#[block(icon = "rectangle-vertical")]
#[label(en = "Column", nl = "Kolom")]
#[help(en = "One column of a Columns block.")]
pub struct Column {
    /// The column's blocks, at most 3.
    #[field(max = 3)]
    pub content: Blocks<ColumnContent>,
}

/// A text block: formatted text.
#[derive(Block)]
#[block(icon = "text")]
#[label(en = "Text", nl = "Tekst")]
#[help(en = "Formatted text.")]
pub struct Text {
    /// The formatted text: required.
    #[field(required)]
    pub body: RichText,
}

/// A quote block: a quotation and its author.
#[derive(Block)]
#[block(icon = "quote")]
#[label(en = "Quote", nl = "Citaat")]
#[help(en = "A quotation and its author.")]
pub struct Quote {
    /// The quotation: required, at most 280 characters.
    #[field(required, max = 280)]
    pub quote: String,
    /// Who said it, at most 80 characters.
    #[field(max = 80)]
    pub author: String,
}

/// A call-to-action block: a button that links somewhere.
#[derive(Block)]
#[block(icon = "megaphone")]
#[label(en = "Call to action", nl = "Call-to-action")]
#[help(en = "A button that links somewhere.")]
pub struct Cta {
    /// The button text: required, at most 40 characters.
    #[field(required, max = 40)]
    pub label: String,
    /// Where the button links to: required.
    #[field(required)]
    pub link: Option<Link>,
}

/// An image block: one image with a caption.
#[derive(Block)]
#[block(icon = "image")]
#[label(en = "Image", nl = "Afbeelding")]
#[help(en = "One image with a caption.")]
pub struct Image {
    /// The image asset: required.
    #[field(required, accept(image))]
    pub image: Option<AssetId>,
    /// The caption, at most 160 characters.
    #[field(max = 160)]
    pub caption: String,
}

/// A gallery block: two to six images.
#[derive(Block)]
#[block(icon = "images")]
#[label(en = "Gallery", nl = "Galerij")]
#[help(en = "Two to six images.")]
pub struct Gallery {
    /// The image assets, from 2 to 6.
    #[field(accept(image), min = 2, max = 6)]
    pub images: Vec<AssetId>,
}
