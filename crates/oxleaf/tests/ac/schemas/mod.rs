//! The test schemas of the content model, multisite, storage, access and action tests,
//! `HarnessMini` of the kit's own tests, and the variants the ACs name.
//!
//! Unless a schema says otherwise it has one site group `main` with the sites `main-en` (locale
//! `en`) and `main-nl` (locale `nl`, prefix `/nl`), the role `admin` with every leaf action and
//! every capability, and no panels.
//!
//! An app boots only when a registered role holds `users.manage`. Every registration here that
//! defines no roles of its own registers `admin` through [`admin_role`]: [`main_group`] and
//! [`main_group_with`] do, and the schemas with other site groups call it themselves.

pub mod action_lab;
pub mod action_lab_ext;
pub mod asset_lab;
pub mod bare;
pub mod broken;
pub mod delivery_mini;
pub mod deploy_lab;
pub mod diff_base;
pub mod faq;
pub mod follow;
pub mod forwarded;
pub mod harness_mini;
pub mod hosts;
pub mod kitchen;
pub mod kitchen_shelf;
pub mod lab;
pub mod media;
pub mod mig;
pub mod mini_note;
pub mod mini_note_ext;
pub mod note_memo;
pub mod owned;
pub mod page_landing;
pub mod recursive;
pub mod rich;
pub mod routing;
pub mod shape;
pub mod titled;
pub mod tree;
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

/// The default site group of a test schema, `main` with `main-en` and `main-nl` at `/nl`, and
/// the default role `admin`.
pub fn main_group(ox: &mut Oxleaf) {
    main_group_with(ox, |_| {});
}

/// The default site group with more declarations in it, such as its panels, and the default
/// role `admin`.
pub fn main_group_with(ox: &mut Oxleaf, more: impl FnOnce(&mut SiteGroupBuilder)) {
    ox.site_group("main", |group| {
        group.site("main-en", |site| site.locale("en"));
        group.site("main-nl", |site| site.locale("nl").prefix("/nl"));
        more(group);
    });
    admin_role(ox);
}

/// The default role of a test schema: `admin`, with every leaf action and every capability. The one
/// helper through which every registration without roles of its own gets a role that holds
/// `users.manage`.
pub fn admin_role(ox: &mut Oxleaf) {
    ox.role(oxleaf::testing::admin_role());
}
