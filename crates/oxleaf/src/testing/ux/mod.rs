//! The UX fixture (docs/spec/harness.md 7.4; the fixture itself is docs/spec/admin-ux.md
//! section 4): its registration (content types, site groups, sites and panels) and its seed.
//!
//! ```ignore
//! let app = TestApp::fixture(Fixture::Ux).await;
//! let about = app.id("leaf.about");
//! ```
//!
//! An app built from `Fixture::Ux` gets the origins of admin-ux.md 4.1 (`brand-b-en` at
//! `http://brand-b.localhost:8000`); a test that registers [`configure`] itself sets that
//! site's variable. The registration has no renderer. The seed loads the parts whose modules
//! exist (docs/spec/slices.md 3.2): from the storage slice on, the leaves. The roles,
//! transforms, asset settings and the later parts of the seed arrive with the slices that build
//! their modules.
//!
//! The module is declared with the derives of `oxleaf-macros` inside this crate, so compiling it
//! is the check of docs/spec/harness.md 16 #8.

mod leaves;
pub(crate) mod people;
mod schema;
pub(crate) mod seed;

pub use self::schema::{
    Article, Category, Column, ColumnContent, ColumnSet, Columns, Cta, Format, Gallery, Hero,
    Image, Menu, MenuItem, Network, Page, PageBlock, Quote, Settings, SocialLink, Tag, Text,
};

use crate::prelude::*;

/// The registration of the UX fixture: [`content_types`] and [`site_groups`].
pub fn configure(ox: &mut Oxleaf) {
    content_types(ox);
    site_groups(ox);
}

/// The content types of admin-ux.md 4.2; the blocks, field groups and options are what they
/// reach.
pub fn content_types(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Article>();
    ox.content_type::<Category>();
    ox.content_type::<Menu>();
    ox.content_type::<Settings>();
}

/// The site groups and sites of admin-ux.md 4.1, each with its panels of admin-ux.md 4.3.
pub fn site_groups(ox: &mut Oxleaf) {
    ox.site_group("demo", |group| {
        group.name("Oxleaf Demo");
        group.site("demo-en", |site| site.name("English").locale("en"));
        group.site("demo-nl", |site| {
            site.name("Nederlands").locale("nl").prefix("/nl")
        });

        group.panels(
            "Content",
            [
                Panel::tree(pages())
                    .from("/")
                    .exclude(["/news", "/categories"]),
                Panel::list(news())
                    .from("/news")
                    .content_type::<Article>()
                    .sort_by("-published_at")
                    .columns(NEWS_COLUMNS),
            ],
        );
        group.panels(
            "Data",
            [
                Panel::list(Label::new("Categories").with("nl", "Categorieën"))
                    .from("/categories")
                    .content_type::<Category>()
                    .sort_by("title"),
                Panel::single(Label::new("Main menu").with("nl", "Hoofdmenu"))
                    .leaf("/_data/main-menu"),
                Panel::single(settings()).leaf("/_data/settings"),
            ],
        );
    });

    ox.site_group("brand-b", |group| {
        group.name("Brand B");
        group.site("brand-b-en", |site| site.name("Brand B").locale("en"));

        // admin-ux.md 4.3 gives Brand B's News panel its root, content type and columns only, so
        // it sorts by the default, `title` (the panel is empty in the fixture).
        group.panels(
            "Content",
            [
                Panel::tree(pages()).from("/").exclude(["/news"]),
                Panel::list(news())
                    .from("/news")
                    .content_type::<Article>()
                    .columns(NEWS_COLUMNS),
                Panel::single(settings()).leaf("/_data/settings"),
            ],
        );
    });
}

/// The columns of a News panel: Title, Status, Published at, Category.
const NEWS_COLUMNS: [&str; 4] = ["title", "status", "published_at", "category"];

fn pages() -> Label {
    Label::new("Pages").with("nl", "Pagina's")
}

fn news() -> Label {
    Label::new("News").with("nl", "Nieuws")
}

fn settings() -> Label {
    Label::new("Settings").with("nl", "Instellingen")
}
