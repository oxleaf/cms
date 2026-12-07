//! The schema `Tree` of the tree tests, and the variants that change the allowed child types of
//! one content type.
//!
//! - Content types: `page` (routable; children `page`, `post`; `title`, the title source, and
//!   `code`, shared), `post` (routable; no children; `title`), `folder` (non-routable; children
//!   `folder`, `item`; `title`) and `item` (non-routable; no children; `title`).
//! - The group `main` with `main-en` (locale `en`, no prefix) and `main-de` (locale `de`, prefix
//!   `/de`), both on `http://tree.test`; the group `other` with `other-en` (locale `en`, no
//!   prefix) on `http://other.test`. The admin origin, and `APP_URL`, is `http://tree.test`.
//! - Roles: `all` with every leaf action; `publisher-de` with `view` and `publish`;
//!   `translator-de` with `view` and `translate`; and `tree-admin`, assigned to nobody, with the
//!   single capability `users.manage`: an app in which no role holds it does not boot.
//! - Users: `root` (`all` on `main` and `all` on `other`), `pia` (`publisher-de` on the site
//!   `main-de`) and `tom` (`translator-de` on the site `main-de`).
//! - No content.
//!
//! "Given the schema `Tree`" is [`build`]. Rust types cannot mix routability, so a variant whose
//! allowed child types mix it is registered as a loaded description ([`changed`]).

use oxleaf::prelude::*;
use oxleaf::schema::SchemaDescription;
use oxleaf::testing::{SeedUser, TestApp, TestAppBuilder};
use serde_json::Value;

/// The environment of every app of the schema: the origins of its sites and of the admin.
pub const ENVIRONMENT: [(&str, &str); 5] = [
    ("APP_URL", "http://tree.test"),
    ("OXLEAF_ADMIN_URL", "http://tree.test"),
    ("OXLEAF_SITE_MAIN_EN_URL", "http://tree.test"),
    ("OXLEAF_SITE_MAIN_DE_URL", "http://tree.test"),
    ("OXLEAF_SITE_OTHER_EN_URL", "http://other.test"),
];

/// `page`: routable; children `page` and `post`.
#[derive(ContentType)]
#[content_type(children(Page, Post))]
pub struct Page {
    pub title: String,
    #[shared]
    pub code: String,
}

/// `post`: routable; no children.
#[derive(ContentType)]
pub struct Post {
    pub title: String,
}

/// `folder`: non-routable; children `folder` and `item`.
#[derive(ContentType)]
#[content_type(non_routable, children(Folder, Item))]
pub struct Folder {
    pub title: String,
}

/// `item`: non-routable; no children.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Item {
    pub title: String,
}

/// "Given the schema `Tree`": its registration, its environment and its users, no content.
pub async fn build() -> TestApp {
    builder().build().await
}

/// The builder of [`build`], for a test that changes it first.
pub fn builder() -> TestAppBuilder {
    with_environment(TestApp::builder().configure(configure))
        .user(root())
        .user(pia())
        .user(tom())
}

/// The registration of `Tree`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Post>();
    ox.content_type::<Folder>();
    ox.content_type::<Item>();
    sites_and_roles(ox);
}

/// The site groups and roles of `Tree`.
pub fn sites_and_roles(ox: &mut Oxleaf) {
    ox.site_group("main", |group| {
        group.site("main-en", |site| site.locale("en"));
        group.site("main-de", |site| site.locale("de").prefix("/de"));
    });
    ox.site_group("other", |group| {
        group.site("other-en", |site| site.locale("en"));
    });
    ox.role(Role::new("all").allow(LeafAction::ALL));
    ox.role(Role::new("publisher-de").allow([View, Publish]));
    ox.role(Role::new("translator-de").allow([View, Translate]));
    ox.role(Role::new("tree-admin").capabilities([Capability::UsersManage]));
}

/// The app's builder with the schema's environment.
pub fn with_environment(mut builder: TestAppBuilder) -> TestAppBuilder {
    for (variable, value) in ENVIRONMENT {
        builder = builder.env(variable, value);
    }
    builder
}

/// `Tree` changed so that `parent` also allows the child type `child`: the description of `Tree`
/// with that change, loaded as a description, with the sites and roles of `Tree`.
pub async fn changed(parent: &str, child: &str) -> TestAppBuilder {
    let app = TestApp::builder().configure(configure).build().await;
    let mut description: Value =
        serde_json::from_str(&app.resolve::<SchemaDescription>().to_json()).expect("JSON");
    let content_type = description["content_types"]
        .as_array_mut()
        .expect("content types")
        .iter_mut()
        .find(|content_type| content_type["handle"] == parent)
        .expect("a content type of Tree");
    content_type["children"]
        .as_array_mut()
        .expect("children")
        .push(Value::from(child));
    let json = serde_json::to_string_pretty(&description).expect("JSON") + "\n";
    with_environment(TestApp::builder().configure(move |ox| {
        ox.load_description(&json);
        sites_and_roles(ox);
    }))
}

/// `root`: `all` on the groups `main` and `other`.
pub fn root() -> SeedUser {
    SeedUser {
        name: "Root",
        email: "root@tree.test",
        admin_language: "en",
        assignments: vec![("all", "main", None), ("all", "other", None)],
    }
}

/// `pia`: `publisher-de` on the site `main-de`.
pub fn pia() -> SeedUser {
    SeedUser {
        name: "Pia",
        email: "pia@tree.test",
        admin_language: "en",
        assignments: vec![("publisher-de", "main-de", None)],
    }
}

/// `tom`: `translator-de` on the site `main-de`.
pub fn tom() -> SeedUser {
    SeedUser {
        name: "Tom",
        email: "tom@tree.test",
        admin_language: "en",
        assignments: vec![("translator-de", "main-de", None)],
    }
}
