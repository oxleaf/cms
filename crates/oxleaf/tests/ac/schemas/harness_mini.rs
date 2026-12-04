//! The schema `HarnessMini` of docs/spec/harness.md 14.1: built with [`builder`] (the
//! registration of [`configure`] and the user [`uma`]), no seed.
//!
//! - Content type `note` (routable; allowed children `note`): `title` text, required, max 20;
//!   `body` text, multiline.
//! - Site group `lab` with `lab-en` (locale `en`, no prefix) and `lab-nl` (locale `nl`, prefix
//!   `/nl`), both on the kit's default origin `http://localhost:8000`.
//! - Panel: the tree panel "Notes" (`notes`) from `/`.
//! - Role `all`: the leaf actions `view`, `edit`, `publish`, `delete`, `move`; no capability.
//! - Role `lab-admin`, registered after `all`, assigned to nobody, with the single capability
//!   `users.manage` and no leaf action. harness.md 14.1 lists `all` only, but an app in which no
//!   role holds `users.manage` does not boot (editorial-access.md 12.1, boot check 4), and the kit
//!   builds its apps through the real provider (harness.md 15.2). The role is the decision D-1 of
//!   the plan of S-07 (run 2026-12-04-b), recorded as a deviation for a person to settle in
//!   harness.md 14.1; no AC reads the role list of `HarnessMini`.
//! - User `uma` ("Uma Lab", `uma@lab.test`, English), role `all` on the site group `lab`.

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

/// The registration of `HarnessMini`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Note>();
    ox.site_group("lab", |group| {
        group.site("lab-en", |site| site.locale("en"));
        group.site("lab-nl", |site| site.locale("nl").prefix("/nl"));
        group.panels("Content", [Panel::tree("Notes").from("/")]);
    });
    ox.role(Role::new("all").allow([View, Edit, Publish, Delete, Move]));
    ox.role(Role::new("lab-admin").capabilities([Capability::UsersManage]));
}
