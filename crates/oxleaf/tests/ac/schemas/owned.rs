//! The schema `Owned` of the tests of owned child leaves: non-routable leaves under a page.
//!
//! - Content types: `page` (routable; children `page`, `product`; `title`), `product` (routable;
//!   children `variant`, `page`; `title`), `variant` (non-routable; children `swatch`; `title`)
//!   and `swatch` (non-routable; no children; `title`).
//! - The group `shop` with `shop-en` (locale `en`, no prefix) on `http://shop.test`, which is also
//!   the admin origin and `APP_URL`.
//! - Roles: `all` with every leaf action and the redirect capabilities, and `shop-admin` with only
//!   `users.manage`, assigned to nobody. User `root` holds `all` on `shop`.
//! - The kit's default renderer, which answers the props as JSON in client-merge mode.
//! - Content ([`content`]), written as the `system` actor at `FIXTURE_NOW` on `shop-en`, every leaf
//!   published: `owned.home` (`/`), `owned.chair` (`/chair`) and `owned.table` (`/table`)
//!   products, `owned.red` (`/chair/red`) a variant of the chair, `owned.matte`
//!   (`/chair/red/matte`) a swatch of that variant, and `owned.spare` (`/_data/spare`) a variant
//!   under `/_data`.

use oxleaf::id::LeafId;
use oxleaf::prelude::*;
use oxleaf::testing::seed::By;
use oxleaf::testing::{FIXTURE_NOW, SeedUser, TestApp, TestAppBuilder, fixture_id};
use serde_json::json;

/// The origin of the site, the admin and `APP_URL`.
pub const ORIGIN: &str = "http://shop.test";

/// `page`: routable; children `page` and `product`.
#[derive(ContentType)]
#[content_type(children(Page, Product))]
pub struct Page {
    pub title: String,
}

/// `product`: routable; children `variant` (owned) and `page`.
#[derive(ContentType)]
#[content_type(children(Variant, Page))]
pub struct Product {
    pub title: String,
}

/// `variant`: non-routable; children `swatch`.
#[derive(ContentType)]
#[content_type(non_routable, children(Swatch))]
pub struct Variant {
    pub title: String,
}

/// `swatch`: non-routable; no children.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Swatch {
    pub title: String,
}

/// The registration of `Owned`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Product>();
    ox.content_type::<Variant>();
    ox.content_type::<Swatch>();
    ox.site_group("shop", |group| {
        group.site("shop-en", |site| site.locale("en"));
    });
    ox.role(
        Role::new("all")
            .allow(LeafAction::ALL)
            .capabilities([Capability::RedirectsView, Capability::RedirectsManage]),
    );
    ox.role(Role::new("shop-admin").capabilities([Capability::UsersManage]));
}

/// "Given the schema `Owned`": its registration, environment and user, no content.
pub fn builder() -> TestAppBuilder {
    TestApp::builder()
        .configure(configure)
        .env("APP_URL", ORIGIN)
        .env("OXLEAF_ADMIN_URL", ORIGIN)
        .env("OXLEAF_SITE_SHOP_EN_URL", ORIGIN)
        .user(root())
}

/// "Given the schema `Owned` with its content": [`builder`] and [`content`].
pub async fn build() -> TestApp {
    let app = builder().build().await;
    content(&app).await;
    app
}

/// The user `root`: `all` on `shop`.
pub fn root() -> SeedUser {
    SeedUser {
        name: "Root",
        email: "root@shop.test",
        admin_language: "en",
        assignments: vec![("all", "shop", None)],
    }
}

/// The id behind an `owned.*` name.
pub fn id(name: &str) -> LeafId {
    LeafId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

/// The content of `Owned`, written as the `system` actor at `FIXTURE_NOW`; every leaf published.
pub async fn content(app: &TestApp) {
    let system = By::System;
    let mut seed = app.seed();
    seed.at(FIXTURE_NOW);
    for (name, content_type, parent, slug, title) in [
        ("owned.home", "page", None, "", "Home"),
        (
            "owned.chair",
            "product",
            Some("owned.home"),
            "chair",
            "Chair",
        ),
        (
            "owned.table",
            "product",
            Some("owned.home"),
            "table",
            "Table",
        ),
        ("owned.red", "variant", Some("owned.chair"), "red", "Red"),
        ("owned.matte", "swatch", Some("owned.red"), "matte", "Matte"),
        ("owned.spare", "variant", None, "spare", "Spare"),
    ] {
        seed.leaf(
            name,
            content_type,
            parent,
            "shop-en",
            slug,
            json!({ "title": title }),
            system,
        )
        .await;
        seed.publish(name, "shop-en", system).await;
    }
}
