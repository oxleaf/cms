//! The registration of this site: a two-brand multisite in one language. Each brand is a site
//! group with a main site and a pro site, and has the same thirteen panels; the content model is
//! in [`crate::model`].
//!
//! Until the app gets its templates, it renders with the test kit's renderer, whose pages are the
//! props as JSON. A test build also registers the seed `site-c` (`oxleaf:fixture:load site-c`).

use oxleaf::prelude::*;

use crate::model::{
    Author, ContactPage, ContentPage, Event, FaqItem, Footer, HomePage, LandingPage, LegalPage,
    Location, Navigation, NewsArticle, OverviewPage, Product, ProductCategory, SiteSettings, Story,
    Topic, Vacancy,
};

pub fn configure(ox: &mut Oxleaf) {
    content_types(ox);
    ox.site_group("north", |group| {
        group.name("North");
        group.site("north-main", |site| site.name("North").locale("nl"));
        group.site("north-pro", |site| {
            site.name("North Pro").locale("nl").prefix("/pro")
        });
        panels(group);
    });
    ox.site_group("south", |group| {
        group.name("South");
        group.site("south-main", |site| site.name("South").locale("nl"));
        group.site("south-pro", |site| site.name("South Pro").locale("nl"));
        panels(group);
    });
    // The default roles come as administrator, publisher, editor, translator and viewer.
    let mut defaults = Role::defaults().into_iter();
    for role in [defaults.next(), defaults.nth(1)].into_iter().flatten() {
        ox.role(role);
    }
    ox.transform(Transform::new("card").width(600).height(400));
    ox.transform(Transform::new("banner").width(1600).height(600));

    #[cfg(feature = "testing")]
    {
        ox.renderer(oxleaf::testing::PropsJsonRenderer::new())
            .layout_leaf("navigation", "/_data/navigation")
            .layout_leaf("footer", "/_data/footer")
            .layout_leaf("settings", "/_data/settings")
            .not_found_page("not-found");
        oxleaf::testing::seed::register(
            ox,
            "site-c",
            oxleaf::testing::FIXTURE_NOW,
            crate::seed::load,
        );
    }
}

/// The 19 content types; the blocks, field groups and options are what they reach.
fn content_types(ox: &mut Oxleaf) {
    ox.content_type::<HomePage>()
        .content_type::<ContentPage>()
        .content_type::<OverviewPage>()
        .content_type::<LandingPage>()
        .content_type::<LegalPage>()
        .content_type::<ContactPage>()
        .content_type::<NewsArticle>()
        .content_type::<ProductCategory>()
        .content_type::<Product>()
        .content_type::<Location>()
        .content_type::<Event>()
        .content_type::<Vacancy>()
        .content_type::<Story>()
        .content_type::<Navigation>()
        .content_type::<Footer>()
        .content_type::<SiteSettings>()
        .content_type::<Author>()
        .content_type::<Topic>()
        .content_type::<FaqItem>();
}

/// The thirteen panels of a brand, under the headings Pages, Content and Data.
fn panels(group: &mut oxleaf::site::SiteGroupBuilder) {
    group.panels(
        "Pages",
        [Panel::tree("Pages").from("/").exclude([
            "/news",
            "/products",
            "/locations",
            "/events",
            "/jobs",
            "/stories",
        ])],
    );
    group.panels(
        "Content",
        [
            Panel::list("News")
                .from("/news")
                .content_type::<NewsArticle>()
                .sort_by("-published_at"),
            Panel::tree("Products").from("/products"),
            Panel::list("Locations")
                .from("/locations")
                .content_type::<Location>()
                .sort_by("title"),
            Panel::list("Events")
                .from("/events")
                .content_type::<Event>()
                .sort_by("starts_at"),
            Panel::list("Vacancies")
                .from("/jobs")
                .content_type::<Vacancy>()
                .sort_by("title"),
            Panel::list("Stories")
                .from("/stories")
                .content_type::<Story>()
                .sort_by("title"),
        ],
    );
    group.panels(
        "Data",
        [
            Panel::list("Authors")
                .from("/_data")
                .content_type::<Author>()
                .sort_by("title"),
            Panel::list("Topics")
                .from("/_data")
                .content_type::<Topic>()
                .sort_by("title"),
            Panel::list("Questions")
                .handle("faq")
                .from("/_data")
                .content_type::<FaqItem>()
                .sort_by("title"),
            Panel::single("Navigation").leaf("/_data/navigation"),
            Panel::single("Footer").leaf("/_data/footer"),
            Panel::single("Settings").leaf("/_data/settings"),
        ],
    );
}
