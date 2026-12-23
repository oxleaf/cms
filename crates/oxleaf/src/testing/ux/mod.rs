//! The UX fixture: its registration (content types, site groups, sites and panels) and its seed,
//! the content, users and history the admin's tests run on.
//!
//! ```ignore
//! let app = TestApp::fixture(Fixture::Ux).await;
//! let about = app.id("leaf.about");
//! ```
//!
//! An app built from `Fixture::Ux` gets the fixture's origins (`brand-b-en` at
//! `http://brand-b.localhost:8000`); a test that registers [`configure`] itself sets that site's
//! variable. The registration has no renderer. The registration and the seed hold the parts whose
//! modules exist: the leaves, the roles, the eight users, the invitation of `ivy`, the stored last
//! used sites, the ten audit entries, `token.contentAgent`, the asset settings, the transforms, and
//! the library's folders and five assets with their derivatives. The later parts of the seed arrive
//! with their modules. [`fixture_ids`] is the one list of
//! the seed's symbolic names, the parts that load later included.
//!
//! The `bench-10k` seed (`Fixture::Bench10k`) has the same registration: it is this seed plus the
//! 10,000 leaves its generator writes (`bench.rs`), on which the benchmark gates are measured.
//!
//! The fixture's constants are defined here once; `tests/e2e/fixture.ts` repeats them.
//!
//! The module is declared with the derives of `oxleaf-macros` inside this crate, so compiling it
//! checks that the derives work inside `oxleaf` too.

pub(crate) mod bench;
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

/// The now of the fixtures: where every app's test clock starts.
pub use crate::clock::FIXTURE_NOW;

/// The password of every seeded user that has one.
pub const FIXTURE_PASSWORD: &str = "oxleaf-fixture-password-1";

/// The secret of `token.contentAgent`: `oxl_` and 43 characters.
pub const FIXTURE_AGENT_TOKEN: &str = "oxl_fixtureAgentTokenFixtureAgentTokenFixtureAA";

/// The token of `ivy`'s pending invitation: 43 characters.
pub const FIXTURE_IVY_INVITATION_TOKEN: &str = "fixtureInvitationTokenFixtureInvitationToke";

/// The registration of the UX fixture: [`content_types`], [`site_groups`], [`roles`],
/// [`asset_settings`] and [`transforms`].
pub fn configure(ox: &mut Oxleaf) {
    content_types(ox);
    site_groups(ox);
    roles(ox);
    asset_settings(ox);
    transforms(ox);
}

/// The registration of "the UX fixture with following": [`configure`] in which `demo-nl` follows
/// `demo-en`, and nothing else differs. `OXLEAF_FIXTURE=ux-follow` serves it; it has no seed of its
/// own, so the `ux` seed loads into it unchanged.
pub fn configure_following(ox: &mut Oxleaf) {
    content_types(ox);
    site_groups_with(ox, true);
    roles(ox);
    asset_settings(ox);
    transforms(ox);
}

/// The same UX seed with a page and two kinds of owned records allowed under a category.
pub(super) fn configure_owned(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Article>();
    ox.content_type::<schema::CategoryWithChildren>();
    ox.content_type::<Menu>();
    ox.content_type::<Settings>();
    ox.content_type::<schema::Variant>();
    ox.content_type::<schema::Specification>();
    site_groups(ox);
    roles(ox);
    asset_settings(ox);
    transforms(ox);
}

/// The same UX seed with a video on an article and videos allowed in its text.
pub(super) fn configure_video(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<schema::ArticleWithVideo>();
    ox.content_type::<Category>();
    ox.content_type::<Menu>();
    ox.content_type::<Settings>();
    site_groups(ox);
    roles(ox);
    asset_settings(ox);
    transforms(ox);
}

/// The same UX seed with opening hours in the settings, edited as a table.
pub(super) fn configure_table(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Article>();
    ox.content_type::<Category>();
    ox.content_type::<Menu>();
    ox.content_type::<schema::SettingsWithHours>();
    site_groups(ox);
    roles(ox);
    asset_settings(ox);
    transforms(ox);
}

/// The image transforms of the UX fixture, each a crop: `card` 600 × 400, `square` 400 × 400 and
/// `wide` 1200 × 500.
pub fn transforms(ox: &mut Oxleaf) {
    ox.transform(Transform::new("card").width(600).height(400));
    ox.transform(Transform::new("square").width(400).height(400));
    ox.transform(Transform::new("wide").width(1200).height(500));
}

/// The asset settings of the UX fixture: the default upload types (JPEG, PNG, WebP, GIF, SVG, PDF
/// and MP4) and the 50 MB limit.
pub fn asset_settings(ox: &mut Oxleaf) {
    ox.assets(|assets| {
        assets
            .max_upload_bytes(52_428_800)
            .allow(FileType::defaults());
    });
}

/// The five roles of the UX fixture, in that order: the staged seed part "Registration: roles".
pub fn roles(ox: &mut Oxleaf) {
    for role in Role::defaults() {
        ox.role(role);
    }
}

/// The content types of the UX fixture; the blocks, field groups and options are what they reach.
pub fn content_types(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Article>();
    ox.content_type::<Category>();
    ox.content_type::<Menu>();
    ox.content_type::<Settings>();
}

/// The site groups and sites of the UX fixture, each with its panels of the UX fixture.
pub fn site_groups(ox: &mut Oxleaf) {
    site_groups_with(ox, false);
}

/// [`site_groups`]; with `following`, `demo-nl` follows `demo-en`.
fn site_groups_with(ox: &mut Oxleaf, following: bool) {
    ox.site_group("demo", |group| {
        group.name("Oxleaf Demo");
        group.site("demo-en", |site| site.name("English").locale("en"));
        group.site("demo-nl", |site| {
            let site = site.name("Nederlands").locale("nl").prefix("/nl");
            if following {
                site.follows("demo-en")
            } else {
                site
            }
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

        // Brand B's News panel names its root, content type and columns only, so it sorts by the
        // default, `title` (the panel is empty in the fixture).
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
