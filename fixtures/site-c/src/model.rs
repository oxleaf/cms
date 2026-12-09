//! The content model: 19 content types (13 routable, 6 non-routable), 20 blocks in seven block
//! sets, eight field groups and the option lists they use.
//!
//! Every content type has the implicit title field. A type with a `seo` field puts it on the tab
//! "SEO"; its other fields are on "Content".

use laravel::time::Timestamp;
use oxleaf::prelude::*;

// Routable content types.

/// The home page of a brand: the root of its tree.
#[derive(ContentType)]
#[content_type(children(ContentPage, OverviewPage, LandingPage, LegalPage, ContactPage))]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct HomePage {
    /// The hero's heading.
    #[field(required, max = 80)]
    pub hero_heading: String,
    /// The hero's image.
    #[field(accept(image))]
    pub hero_image: Option<AssetId>,
    /// The introduction.
    pub intro: RichText,
    /// The page's blocks.
    #[field(max = 40)]
    pub blocks: Blocks<PageBlock>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A content page; content pages nest.
#[derive(ContentType)]
#[content_type(children(ContentPage))]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct ContentPage {
    /// The introduction.
    #[field(multiline, max = 300)]
    pub intro: String,
    /// The page's blocks.
    #[field(max = 40)]
    pub blocks: Blocks<PageBlock>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// The overview page of one kind of content: news, products, locations, events, vacancies or
/// stories, which are its children.
#[derive(ContentType)]
#[content_type(children(NewsArticle, ProductCategory, Location, Event, Vacancy, Story))]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct OverviewPage {
    /// What the page lists.
    #[field(required)]
    pub lists: Option<Lists>,
    /// The introduction.
    pub intro: RichText,
    /// The page's blocks.
    #[field(max = 10)]
    pub blocks: Blocks<PageBlock>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A campaign page, optionally without the navigation.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct LandingPage {
    /// Whether the page hides the navigation.
    pub hide_navigation: bool,
    /// The page's blocks.
    #[field(max = 40)]
    pub blocks: Blocks<PageBlock>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A legal text: terms, privacy, cookies.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct LegalPage {
    /// The text.
    #[field(required)]
    pub body: RichText,
    /// When the text last changed.
    pub updated_on: Option<Timestamp>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// The contact page: departments and locations.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct ContactPage {
    /// The introduction.
    pub intro: RichText,
    /// The departments, as a table.
    #[field(max = 10)]
    pub departments: List<ContactRow>,
    /// The locations shown.
    #[field(max = 10)]
    pub locations: Vec<Rel<Location>>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A news article.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct NewsArticle {
    /// The summary.
    #[field(multiline, max = 300)]
    pub summary: String,
    /// The publication date.
    #[field(required)]
    #[indexed]
    #[shared]
    pub published_at: Option<Timestamp>,
    /// The author.
    #[shared]
    pub author: Option<Rel<Author>>,
    /// The topics.
    #[field(max = 5)]
    #[indexed]
    pub topics: Vec<Rel<Topic>>,
    /// The image.
    #[field(accept(image))]
    #[shared]
    pub image: Option<AssetId>,
    /// The text.
    pub body: RichText,
    /// The article's blocks.
    #[field(max = 20)]
    pub blocks: Blocks<ArticleBlock>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A product category; its children are the products.
#[derive(ContentType)]
#[content_type(children(Product))]
pub struct ProductCategory {
    /// The description.
    pub description: RichText,
    /// The image.
    #[field(accept(image))]
    pub image: Option<AssetId>,
    /// The position among the categories.
    #[field(min = 0)]
    #[indexed]
    #[shared]
    pub sort_order: Option<i64>,
}

/// A product.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct Product {
    /// The article number.
    #[field(required, max = 40)]
    #[indexed]
    #[shared]
    pub sku: String,
    /// The price.
    #[field(min = 0)]
    #[shared]
    pub price: Option<f64>,
    /// Whether the product is in stock.
    #[field(default = true)]
    #[shared]
    pub in_stock: bool,
    /// The images.
    #[field(accept(image), min = 1, max = 8)]
    pub images: Vec<AssetId>,
    /// The description.
    pub description: RichText,
    /// The specifications, as a table.
    #[field(max = 30)]
    pub specs: List<SpecRow>,
    /// Related products.
    #[field(max = 4)]
    pub related: Vec<Rel<Product>>,
    /// The brochure.
    pub brochure: Option<AssetId>,
    /// The product's blocks.
    #[field(max = 20)]
    pub blocks: Blocks<ProductBlock>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A location: a shop or an office.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct Location {
    /// The address.
    pub address: Address,
    /// The phone number.
    pub phone: Option<Link>,
    /// The email address.
    pub email: Option<Email>,
    /// The opening hours, as a table.
    #[field(max = 14)]
    pub opening_hours: List<OpeningHoursRow>,
    /// The image.
    #[field(accept(image))]
    pub image: Option<AssetId>,
    /// The route description.
    pub route: Option<Link>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// An event.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct Event {
    /// When it starts.
    #[field(required)]
    #[indexed]
    #[shared]
    pub starts_at: Option<Timestamp>,
    /// When it ends.
    #[shared]
    pub ends_at: Option<Timestamp>,
    /// Where it takes place.
    pub location: Option<Rel<Location>>,
    /// Where to sign up.
    pub signup: Option<Link>,
    /// The description.
    pub description: RichText,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A vacancy.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct Vacancy {
    /// The department.
    #[field(required)]
    #[indexed]
    pub department: Option<Department>,
    /// The hours per week.
    #[field(min = 1, max = 40)]
    pub hours_per_week: Option<i64>,
    /// Where the job is.
    pub location: Option<Rel<Location>>,
    /// When applications close.
    pub closes_at: Option<Timestamp>,
    /// Where applications go.
    #[field(required)]
    pub apply_email: Option<Email>,
    /// The description.
    pub description: RichText,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

/// A customer story.
#[derive(ContentType)]
#[tabs(content(en = "Content", nl = "Inhoud"), seo(en = "SEO"))]
pub struct Story {
    /// The customer.
    #[field(max = 80)]
    pub customer_name: String,
    /// The customer's quote.
    #[field(multiline, max = 400)]
    pub quote: String,
    /// The image.
    #[field(accept(image))]
    pub image: Option<AssetId>,
    /// The products the story is about.
    #[field(max = 3)]
    pub products: Vec<Rel<Product>>,
    /// The story's blocks.
    #[field(max = 20)]
    pub blocks: Blocks<ArticleBlock>,
    /// The SEO fields.
    #[field(tab = "seo")]
    pub seo: Seo,
}

// Non-routable content types, under `/_data`.

/// The main navigation, previewed on the home page.
#[derive(ContentType)]
#[content_type(non_routable, preview = "/")]
pub struct Navigation {
    /// The items.
    #[field(max = 10)]
    pub items: List<NavItem>,
}

/// The footer, previewed on the home page.
#[derive(ContentType)]
#[content_type(non_routable, preview = "/")]
pub struct Footer {
    /// The tagline.
    #[field(max = 120)]
    pub tagline: String,
    /// The links.
    #[field(max = 12)]
    pub links: List<NavItem>,
    /// The social links.
    #[field(max = 5)]
    pub social: List<SocialLink>,
    /// The legal line.
    pub legal: RichText,
}

/// The settings of a site.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct SiteSettings {
    /// The site's name.
    #[field(required, max = 80)]
    pub site_name: String,
    /// The contact email address.
    #[shared]
    pub contact_email: Option<Email>,
    /// The phone number.
    pub phone: Option<Link>,
    /// The address.
    pub address: Address,
    /// The audiences the site addresses.
    pub audiences: Vec<Audience>,
    /// The image shared when a page has none.
    #[field(accept(image))]
    pub default_share_image: Option<AssetId>,
}

/// The author of news articles.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Author {
    /// The author's role.
    #[field(max = 80)]
    pub role: String,
    /// The author's photo.
    #[field(accept(image))]
    pub photo: Option<AssetId>,
    /// A short biography.
    #[field(multiline, max = 500)]
    pub bio: String,
    /// The author's email address.
    pub email: Option<Email>,
}

/// A topic of news articles and questions.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Topic {
    /// The topic's color.
    #[field(default = Color::Green)]
    pub color: Color,
}

/// A frequently asked question; the title is the question.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct FaqItem {
    /// The answer.
    #[field(required)]
    pub answer: RichText,
    /// The topics.
    #[field(max = 3)]
    pub topics: Vec<Rel<Topic>>,
}

// Block sets.

/// The blocks of a page: every block but `button`, `column` and `accordion-item`.
#[derive(BlockSet)]
pub enum PageBlock {
    /// A hero.
    Hero(Hero),
    /// Formatted text.
    Text(Text),
    /// One image.
    Image(Image),
    /// A gallery.
    Gallery(Gallery),
    /// An embedded video.
    VideoEmbed(VideoEmbed),
    /// A quote.
    Quote(Quote),
    /// A call to action.
    CallToAction(CallToAction),
    /// A row of buttons.
    ButtonRow(ButtonRow),
    /// Columns.
    Columns(Columns),
    /// An accordion.
    Accordion(Accordion),
    /// A grid of cards.
    CardGrid(CardGrid),
    /// One product.
    ProductHighlight(ProductHighlight),
    /// A map of locations.
    LocationMap(LocationMap),
    /// A list of questions.
    FaqList(FaqList),
    /// A table.
    Table(Table),
    /// Files to download.
    Downloads(Downloads),
    /// A bar of selling points.
    UspBar(UspBar),
}

/// The blocks of an article or a story.
#[derive(BlockSet)]
pub enum ArticleBlock {
    /// Formatted text.
    Text(Text),
    /// One image.
    Image(Image),
    /// A quote.
    Quote(Quote),
    /// An embedded video.
    VideoEmbed(VideoEmbed),
    /// A call to action.
    CallToAction(CallToAction),
    /// Files to download.
    Downloads(Downloads),
}

/// The blocks of a product.
#[derive(BlockSet)]
pub enum ProductBlock {
    /// Formatted text.
    Text(Text),
    /// One image.
    Image(Image),
    /// A gallery.
    Gallery(Gallery),
    /// A table.
    Table(Table),
    /// Files to download.
    Downloads(Downloads),
    /// An accordion.
    Accordion(Accordion),
}

/// The blocks of a button row: buttons only.
#[derive(BlockSet)]
pub enum ButtonSet {
    /// One button.
    Button(Button),
}

/// The blocks of a columns block: columns only.
#[derive(BlockSet)]
pub enum ColumnSet {
    /// One column.
    Column(Column),
}

/// The blocks of an accordion: its items only.
#[derive(BlockSet)]
pub enum AccordionSet {
    /// One item.
    AccordionItem(AccordionItem),
}

/// The blocks of a column.
#[derive(BlockSet)]
pub enum ColumnContent {
    /// Formatted text.
    Text(Text),
    /// One image.
    Image(Image),
    /// A quote.
    Quote(Quote),
}

/// The blocks of an accordion item.
#[derive(BlockSet)]
pub enum AccordionContent {
    /// Formatted text.
    Text(Text),
    /// One image.
    Image(Image),
}

// Blocks.

/// A large heading with a subheading, an image and a link.
#[derive(Block)]
pub struct Hero {
    /// The heading.
    #[field(required, max = 80)]
    pub heading: String,
    /// The subheading.
    #[field(max = 160)]
    pub subheading: String,
    /// The image.
    #[field(accept(image))]
    pub image: Option<AssetId>,
    /// The link.
    pub link: Option<Link>,
}

/// Formatted text.
#[derive(Block)]
pub struct Text {
    /// The text.
    #[field(required)]
    pub body: RichText,
}

/// One image with a caption.
#[derive(Block)]
pub struct Image {
    /// The image.
    #[field(required, accept(image))]
    pub image: Option<AssetId>,
    /// The caption.
    #[field(max = 160)]
    pub caption: String,
    /// How wide the image is shown.
    #[field(default = ImageWidth::Content)]
    pub width: ImageWidth,
}

/// A gallery of images.
#[derive(Block)]
pub struct Gallery {
    /// The images.
    #[field(accept(image), min = 2, max = 12)]
    pub images: Vec<AssetId>,
    /// The number of columns.
    #[field(min = 2, max = 4, default = 3)]
    pub columns: i64,
}

/// An embedded video.
#[derive(Block)]
pub struct VideoEmbed {
    /// The video's URL.
    #[field(required)]
    pub url: Option<Link>,
    /// The poster image.
    #[field(accept(image))]
    pub poster: Option<AssetId>,
    /// The video's title.
    #[field(max = 120)]
    pub title: String,
}

/// A quotation with its author and a photo.
#[derive(Block)]
pub struct Quote {
    /// The quotation.
    #[field(required, max = 280)]
    pub quote: String,
    /// Who said it.
    #[field(max = 80)]
    pub author: String,
    /// A photo of the author.
    #[field(accept(image))]
    pub photo: Option<AssetId>,
}

/// A heading, a text and a link.
#[derive(Block)]
pub struct CallToAction {
    /// The heading.
    #[field(required, max = 80)]
    pub heading: String,
    /// The text.
    #[field(multiline, max = 300)]
    pub body: String,
    /// The link.
    #[field(required)]
    pub link: Option<Link>,
    /// The image.
    #[field(accept(image))]
    pub image: Option<AssetId>,
}

/// One to three buttons side by side.
#[derive(Block)]
pub struct ButtonRow {
    /// The buttons.
    #[field(min = 1, max = 3)]
    pub buttons: Blocks<ButtonSet>,
    /// How the buttons are aligned.
    #[field(default = Align::Left)]
    pub align: Align,
}

/// One button of a button row.
#[derive(Block)]
pub struct Button {
    /// The button's text.
    #[field(required, max = 40)]
    pub label: String,
    /// Where the button links to.
    #[field(required)]
    pub link: Option<Link>,
    /// The button's style.
    #[field(default = ButtonStyle::Primary)]
    pub style: ButtonStyle,
}

/// Two or three columns side by side.
#[derive(Block)]
pub struct Columns {
    /// The columns.
    #[field(min = 2, max = 3)]
    pub columns: Blocks<ColumnSet>,
}

/// One column of a columns block.
#[derive(Block)]
pub struct Column {
    /// The column's blocks.
    #[field(max = 4)]
    pub content: Blocks<ColumnContent>,
}

/// Items that open and close.
#[derive(Block)]
pub struct Accordion {
    /// The heading.
    #[field(max = 120)]
    pub heading: String,
    /// The items.
    #[field(min = 1, max = 20)]
    pub items: Blocks<AccordionSet>,
}

/// One item of an accordion.
#[derive(Block)]
pub struct AccordionItem {
    /// The item's title.
    #[field(required, max = 120)]
    pub title: String,
    /// The item's blocks.
    #[field(max = 3)]
    pub content: Blocks<AccordionContent>,
    /// Whether the item starts open.
    pub open_by_default: bool,
}

/// A grid of cards that link to pages, articles, products and stories.
#[derive(Block)]
pub struct CardGrid {
    /// The heading.
    #[field(max = 120)]
    pub heading: String,
    /// The leaves shown as cards.
    #[field(to(ContentPage, NewsArticle, Product, Story), min = 1, max = 12)]
    pub cards: Vec<Rel>,
}

/// One product, highlighted.
#[derive(Block)]
pub struct ProductHighlight {
    /// The product.
    #[field(required)]
    pub product: Option<Rel<Product>>,
    /// A note beside it.
    #[field(max = 160)]
    pub note: String,
}

/// A map of locations.
#[derive(Block)]
pub struct LocationMap {
    /// The locations.
    #[field(min = 1, max = 20)]
    pub locations: Vec<Rel<Location>>,
    /// The zoom level.
    #[field(min = 1, max = 18, default = 12)]
    pub zoom: i64,
}

/// A list of questions.
#[derive(Block)]
pub struct FaqList {
    /// The heading.
    #[field(max = 120)]
    pub heading: String,
    /// The questions.
    #[field(min = 1, max = 30)]
    pub items: Vec<Rel<FaqItem>>,
}

/// A table of up to four columns.
#[derive(Block)]
pub struct Table {
    /// The caption.
    #[field(max = 160)]
    pub caption: String,
    /// Whether the first row is the header.
    #[field(default = true)]
    pub header_row: bool,
    /// The rows.
    #[field(min = 1, max = 50)]
    pub rows: List<TableRow>,
}

/// Files to download.
#[derive(Block)]
pub struct Downloads {
    /// The heading.
    #[field(max = 120)]
    pub heading: String,
    /// The files.
    #[field(min = 1, max = 10)]
    pub files: Vec<AssetId>,
}

/// Two to four selling points in a bar.
#[derive(Block)]
pub struct UspBar {
    /// The selling points.
    #[field(min = 2, max = 4)]
    pub items: List<UspItem>,
}

// Field groups.

/// A postal address.
#[derive(FieldGroup)]
pub struct Address {
    /// The street and number.
    #[field(required, max = 120)]
    pub street: String,
    /// The postal code.
    #[field(required, max = 10)]
    pub postal_code: String,
    /// The city.
    #[field(required, max = 80)]
    pub city: String,
    /// The country.
    #[field(default = Country::Nl)]
    pub country: Country,
}

/// The opening hours of one day.
#[derive(FieldGroup)]
pub struct OpeningHoursRow {
    /// The day.
    #[field(required)]
    pub day: Option<Day>,
    /// When it opens, as `HH:MM`.
    #[field(max = 5)]
    pub opens: String,
    /// When it closes, as `HH:MM`.
    #[field(max = 5)]
    pub closes: String,
    /// Whether it is closed that day.
    pub closed: bool,
}

/// One specification of a product.
#[derive(FieldGroup)]
pub struct SpecRow {
    /// What is specified.
    #[field(required, max = 60)]
    pub label: String,
    /// The value.
    #[field(required, max = 120)]
    pub value: String,
    /// The unit of the value.
    #[field(max = 20)]
    pub unit: String,
}

/// One department of the contact page.
#[derive(FieldGroup)]
pub struct ContactRow {
    /// The department.
    #[field(required, max = 60)]
    pub label: String,
    /// Its email address.
    pub email: Option<Email>,
    /// Its phone number.
    pub phone: Option<Link>,
}

/// One item of a navigation or of the footer's links.
#[derive(FieldGroup)]
pub struct NavItem {
    /// The item's text.
    #[field(required, max = 40)]
    pub label: String,
    /// Where the item links to.
    #[field(required)]
    pub link: Option<Link>,
    /// Whether the item stands out.
    pub highlight: bool,
}

/// One social link of the footer.
#[derive(FieldGroup)]
pub struct SocialLink {
    /// The network.
    #[field(required)]
    pub network: Option<Network>,
    /// The link to the profile.
    #[field(required)]
    pub link: Option<Link>,
}

/// One row of a table block.
#[derive(FieldGroup)]
pub struct TableRow {
    /// The first cell.
    #[field(required, max = 200)]
    pub c1: String,
    /// The second cell.
    #[field(max = 200)]
    pub c2: String,
    /// The third cell.
    #[field(max = 200)]
    pub c3: String,
    /// The fourth cell.
    #[field(max = 200)]
    pub c4: String,
}

/// One selling point.
#[derive(FieldGroup)]
pub struct UspItem {
    /// The icon.
    #[field(required)]
    pub icon: Option<UspIcon>,
    /// The text.
    #[field(required, max = 60)]
    pub text: String,
}

// Options.

/// What an overview page lists.
#[derive(Options, Debug)]
pub enum Lists {
    /// `news`.
    News,
    /// `products`.
    Products,
    /// `locations`.
    Locations,
    /// `events`.
    Events,
    /// `vacancies`.
    Vacancies,
    /// `stories`.
    Stories,
}

/// The department of a vacancy.
#[derive(Options, Debug)]
pub enum Department {
    /// `sales`.
    Sales,
    /// `service`.
    Service,
    /// `logistics`.
    Logistics,
    /// `office`.
    Office,
}

/// An audience of a site.
#[derive(Options, Debug)]
pub enum Audience {
    /// `consumer`.
    Consumer,
    /// `business`.
    Business,
}

/// The color of a topic.
#[derive(Options, Debug)]
pub enum Color {
    /// `green`.
    Green,
    /// `blue`.
    Blue,
    /// `orange`.
    Orange,
}

/// How wide an image block is shown.
#[derive(Options, Debug)]
pub enum ImageWidth {
    /// `content`: the width of the text.
    Content,
    /// `wide`.
    Wide,
    /// `full`: the width of the page.
    Full,
}

/// How a button row is aligned.
#[derive(Options, Debug)]
pub enum Align {
    /// `left`.
    Left,
    /// `center`.
    Center,
}

/// The style of a button.
#[derive(Options, Debug)]
pub enum ButtonStyle {
    /// `primary`.
    Primary,
    /// `secondary`.
    Secondary,
}

/// The country of an address.
#[derive(Options, Debug)]
pub enum Country {
    /// `nl`: the Netherlands.
    Nl,
    /// `be`: Belgium.
    Be,
    /// `de`: Germany.
    De,
}

/// A day of the week.
#[derive(Options, Debug)]
pub enum Day {
    /// `mon`.
    Mon,
    /// `tue`.
    Tue,
    /// `wed`.
    Wed,
    /// `thu`.
    Thu,
    /// `fri`.
    Fri,
    /// `sat`.
    Sat,
    /// `sun`.
    Sun,
}

/// A social network.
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

/// The icon of a selling point.
#[derive(Options, Debug)]
pub enum UspIcon {
    /// `check`.
    Check,
    /// `truck`.
    Truck,
    /// `clock`.
    Clock,
    /// `star`.
    Star,
}
