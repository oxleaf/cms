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
//! site's variable. The registration has no renderer. The registration and the seed hold the
//! parts whose modules exist (docs/spec/slices.md 3.2): from the storage slice on, the leaves;
//! from the users slice on, the roles, the eight users of admin-ux.md 4.8, the invitation of
//! `ivy` and the stored last used sites; from the action slice on, the ten audit entries; from
//! the agent token slice on, `token.contentAgent` of admin-ux.md 4.9. The
//! transforms, asset settings and the later parts of the seed arrive with the slices that build
//! their modules. [`fixture_ids`] is the one list of the seed's symbolic names, the parts that
//! load later included.
//!
//! The constants of harness.md 7.4 are defined here once; `tests/e2e/fixture.ts` repeats them.
//!
//! The module is declared with the derives of `oxleaf-macros` inside this crate, so compiling it
//! is the check of docs/spec/harness.md 16 #8.

mod ids;
mod leaves;
pub(crate) mod people;
mod schema;
pub(crate) mod seed;

pub use self::ids::{fixture_ids, fixture_ids_json, fixture_names};

pub use self::schema::{
    Article, Category, Column, ColumnContent, ColumnSet, Columns, Cta, Format, Gallery, Hero,
    Image, Menu, MenuItem, Network, Page, PageBlock, Quote, Settings, SocialLink, Tag, Text,
};

use crate::prelude::*;

/// The now of the fixtures (harness.md 7.4): where every app's test clock starts.
pub use crate::clock::FIXTURE_NOW;

/// The password of every seeded user that has one (harness.md 7.4).
pub const FIXTURE_PASSWORD: &str = "oxleaf-fixture-password-1";

/// The secret of `token.contentAgent` (harness.md 7.4): `oxl_` and 43 characters.
pub const FIXTURE_AGENT_TOKEN: &str = "oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA";

/// The token of `ivy`'s pending invitation (harness.md 7.4): 43 characters.
pub const FIXTURE_IVY_INVITATION_TOKEN: &str = "fixtureInvitationTokenFixtureInvitationToke";

/// The registration of the UX fixture: [`content_types`], [`site_groups`] and [`roles`].
pub fn configure(ox: &mut Oxleaf) {
    content_types(ox);
    site_groups(ox);
    roles(ox);
}

/// The five roles of admin-ux.md 4.7, in that order: the staged seed part "Registration: roles"
/// (docs/spec/slices.md 3.2).
pub fn roles(ox: &mut Oxleaf) {
    for role in Role::defaults() {
        ox.role(role);
    }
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
