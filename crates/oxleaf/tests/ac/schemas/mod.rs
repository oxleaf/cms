//! The test schemas of docs/spec/content-model.md 13, of docs/spec/multisite.md and of
//! docs/spec/storage.md ("Test schemas"), and the variants the ACs name.
//!
//! Unless a schema says otherwise it has one site group `main` with the sites `main-en` (locale
//! `en`) and `main-nl` (locale `nl`, prefix `/nl`), and no panels.

pub mod bare;
pub mod hosts;
pub mod kitchen;
pub mod kitchen_shelf;
pub mod lab;
pub mod note_memo;
pub mod page_landing;
pub mod recursive;
pub mod rich;
pub mod shape;
pub mod titled;
pub mod twin;

use std::sync::Arc;

use oxleaf::Oxleaf;
use oxleaf::schema::SchemaDescription;
use oxleaf::site::SiteGroupBuilder;
use oxleaf::testing::TestApp;

/// "Given the schema X": boots a kit app with the registration and returns its description from
/// the container. One app per test function; several calls in one test share its description.
pub async fn describe(configure: fn(&mut Oxleaf)) -> Arc<SchemaDescription> {
    let app = TestApp::builder().configure(configure).build().await;
    app.resolve::<SchemaDescription>()
}

/// The default site group of a test schema: `main` with `main-en` and `main-nl` at `/nl`.
pub fn main_group(ox: &mut Oxleaf) {
    main_group_with(ox, |_| {});
}

/// The default site group with more declarations in it, such as its panels.
pub fn main_group_with(ox: &mut Oxleaf, more: impl FnOnce(&mut SiteGroupBuilder)) {
    ox.site_group("main", |group| {
        group.site("main-en", |site| site.locale("en"));
        group.site("main-nl", |site| site.locale("nl").prefix("/nl"));
        more(group);
    });
}
