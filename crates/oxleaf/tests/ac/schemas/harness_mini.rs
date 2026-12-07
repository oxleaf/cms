//! The schema `HarnessMini`: built with [`builder`] (the registration of [`configure`] and the user
//! [`uma`]), no seed.
//!
//! - Content type `note` (routable; allowed children `note`): `title` text, required, max 20;
//!   `body` text, multiline.
//! - Site group `lab` with `lab-en` (locale `en`, no prefix) and `lab-nl` (locale `nl`, prefix
//!   `/nl`), both on the kit's default origin `http://localhost:8000`.
//! - Panel: the tree panel "Notes" (`notes`) from `/`.
//! - Role `all`: the leaf actions `view`, `edit`, `publish`, `delete`, `move`, and the capability
//!   `assets.view`, so `uma` can read the asset library (`asset_get`) as the hosting checks of the
//!   asset disk do. No AC reads the capabilities or the tool list of `uma`.
//! - Role `lab-admin`, registered after `all`, assigned to nobody, with the single capability
//!   `users.manage` and no leaf action: an app in which no role holds `users.manage` does not boot
//!   (boot check 4), and the kit builds its apps through the real provider. No AC reads the role
//!   list of `HarnessMini`.
//! - User `uma` ("Uma Lab", `uma@lab.test`, English), role `all` on the site group `lab`.
//!
//! `HarnessMiniV2` ([`configure_v2`]) is `HarnessMini` with one more field on `note`: `rating`, a
//! whole number with the default 0.

use oxleaf::prelude::*;
use oxleaf::testing::{SeedUser, TestApp, TestAppBuilder};

/// "Given the schema `HarnessMini`": its registration and its user.
pub fn builder() -> TestAppBuilder {
    TestApp::builder().configure(configure).user(uma())
}

/// The user `uma` of `HarnessMini`.
pub fn uma() -> SeedUser {
    SeedUser {
        name: "Uma Lab",
        email: "uma@lab.test",
        admin_language: "en",
        assignments: vec![("all", "lab", None)],
    }
}

/// `note` of `HarnessMini`.
#[derive(ContentType)]
#[content_type(children(Note))]
pub struct Note {
    #[field(required, max = 20)]
    pub title: String,
    #[field(multiline)]
    pub body: String,
}

/// `note` of `HarnessMiniV2`: the fields of [`Note`] and `rating`.
#[derive(ContentType)]
#[content_type(handle = "note", children(NoteV2))]
pub struct NoteV2 {
    #[field(required, max = 20)]
    pub title: String,
    #[field(multiline)]
    pub body: String,
    #[field(default = 0)]
    pub rating: i64,
}

/// The registration of `HarnessMini`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Note>();
    sites_and_roles(ox);
}

/// The registration of `HarnessMiniV2`.
pub fn configure_v2(ox: &mut Oxleaf) {
    ox.content_type::<NoteV2>();
    sites_and_roles(ox);
}

/// The site group, panel and roles of `HarnessMini` and `HarnessMiniV2`.
fn sites_and_roles(ox: &mut Oxleaf) {
    ox.site_group("lab", |group| {
        group.site("lab-en", |site| site.locale("en"));
        group.site("lab-nl", |site| site.locale("nl").prefix("/nl"));
        group.panels("Content", [Panel::tree("Notes").from("/")]);
    });
    ox.role(
        Role::new("all")
            .allow([View, Edit, Publish, Delete, Move])
            .capabilities([Capability::AssetsView]),
    );
    ox.role(Role::new("lab-admin").capabilities([Capability::UsersManage]));
}
