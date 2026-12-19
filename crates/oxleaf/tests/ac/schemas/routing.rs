//! The schema `Routing` of the tests of leaf routes and page handlers (delivery.md 2.9).
//!
//! - Content types: `page` (routable; children `page`, `product`, `listing`; `title`),
//!   `product` (routable; children `page`; `title`) and `listing` (routable; `title`).
//! - The group `shop` with `shop-en` (locale `en`, no prefix) and `shop-nl` (locale `nl`, prefix
//!   `/nl`), both on `http://routes.test`, which is also the admin origin and `APP_URL`.
//! - Roles: `all` with every leaf action and the redirect capabilities, and `shop-admin` with only
//!   `users.manage`, assigned to nobody. User `root` holds `all` on `shop`.
//! - The kit's default renderer, and the routes of [`register`]: `product` has the route `quote`
//!   (`quote`, `offerte` for `nl`, rendered with the page `ProductQuote`), the route `gallery`
//!   (`photos/{number:int}`) and a page handler that adds `data.handled` `true`; `listing` has
//!   the route `page` (`p{page:int}`) whose handler redirects page 1 to the listing, answers
//!   not found above page 3 and adds `data.page` otherwise.
//! - Content ([`content`]), written as the `system` actor at `FIXTURE_NOW`, every leaf published:
//!   `routing.home` (`/` on both sites), the products `routing.chair` (`/chair`, `/nl/stoel`)
//!   and `routing.table` (`/table` on `shop-en`), the page `routing.tableQuote` (`/table/quote`
//!   on `shop-en`), the listing `routing.news` (`/news`, `/nl/nieuws`) and the page
//!   `routing.shop` (`/shop`, `/nl/winkel`).

use oxleaf::Error;
use oxleaf::delivery::{BoxFuture, Delivery, LeafProps, PageContext, PageOutcome};
use oxleaf::id::LeafId;
use oxleaf::prelude::*;
use oxleaf::testing::seed::By;
use oxleaf::testing::{FIXTURE_NOW, SeedUser, TestApp, TestAppBuilder, fixture_id};
use serde_json::{Value, json};

/// The origin of both sites, the admin and `APP_URL`.
pub const ORIGIN: &str = "http://routes.test";

/// `page`: routable.
#[derive(ContentType)]
#[content_type(children(Page, Product, Listing))]
pub struct Page {
    pub title: String,
}

/// `product`: routable, with routes.
#[derive(ContentType)]
#[content_type(children(Page))]
pub struct Product {
    pub title: String,
}

/// `listing`: routable, with a paginated route.
#[derive(ContentType)]
pub struct Listing {
    pub title: String,
}

/// The registration of `Routing` without its routes.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Product>();
    ox.content_type::<Listing>();
    ox.site_group("shop", |group| {
        group.site("shop-en", |site| site.locale("en"));
        group.site("shop-nl", |site| site.locale("nl").prefix("/nl"));
    });
    ox.role(
        Role::new("all")
            .allow(LeafAction::ALL)
            .capabilities([Capability::RedirectsView, Capability::RedirectsManage]),
    );
    ox.role(Role::new("shop-admin").capabilities([Capability::UsersManage]));
}

/// The page handler of `product`: adds `data.handled`.
fn product_page<'a>(
    _cx: &'a PageContext<'a>,
    mut props: LeafProps,
) -> BoxFuture<'a, Result<PageOutcome, Error>> {
    Box::pin(async move {
        props.data.insert("handled".to_owned(), Value::Bool(true));
        Ok(PageOutcome::render(props))
    })
}

/// The handler of `listing`'s route `page`.
fn listing_page<'a>(
    cx: &'a PageContext<'a>,
    mut props: LeafProps,
) -> BoxFuture<'a, Result<PageOutcome, Error>> {
    Box::pin(async move {
        let page = cx.param("page").and_then(Value::as_u64).unwrap_or(1);
        if page == 1 {
            return Ok(PageOutcome::redirect(
                props.leaf.href.as_deref().unwrap_or("/"),
            ));
        }
        if page > 3 {
            return Ok(PageOutcome::NotFound);
        }
        props.data.insert("page".to_owned(), Value::from(page));
        Ok(PageOutcome::render(props))
    })
}

/// The routes of `Routing`.
pub fn register(delivery: &mut Delivery) {
    delivery.routes("product", |routes| {
        let _ = routes
            .route("quote", "quote")
            .locale("nl", "offerte")
            .page("ProductQuote");
        let _ = routes.route("gallery", "photos/{number:int}");
        routes.handler(product_page);
    });
    delivery.routes("listing", |routes| {
        let _ = routes.route("page", "p{page:int}").handler(listing_page);
    });
}

/// "Given the schema `Routing`" without its routes.
pub fn without_routes() -> TestAppBuilder {
    TestApp::builder()
        .configure(configure)
        .env("APP_URL", ORIGIN)
        .env("OXLEAF_ADMIN_URL", ORIGIN)
        .env("OXLEAF_SITE_SHOP_EN_URL", ORIGIN)
        .env("OXLEAF_SITE_SHOP_NL_URL", ORIGIN)
        .user(root())
}

/// "Given the schema `Routing`": its registration, routes, environment and user, no content.
pub fn builder() -> TestAppBuilder {
    without_routes().delivery(register)
}

/// "Given the schema `Routing` with its content": [`builder`] and [`content`].
pub async fn build() -> TestApp {
    let app = builder().build().await;
    content(&app).await;
    app
}

/// The user `root`: `all` on `shop`.
pub fn root() -> SeedUser {
    SeedUser {
        name: "Root",
        email: "root@routes.test",
        admin_language: "en",
        assignments: vec![("all", "shop", None)],
    }
}

/// The id behind a `routing.*` name.
pub fn id(name: &str) -> LeafId {
    LeafId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

/// A leaf of the content: name, content type, parent, English slug, Dutch slug.
type Seeded = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
    Option<&'static str>,
);

/// The content of `Routing`, written as the `system` actor at `FIXTURE_NOW`; every leaf
/// published.
pub async fn content(app: &TestApp) {
    let system = By::System;
    let mut seed = app.seed();
    seed.at(FIXTURE_NOW);
    // (name, content type, parent, English slug, Dutch slug when it has a Dutch page)
    let leaves: [Seeded; 6] = [
        ("routing.home", "page", None, "", Some("")),
        (
            "routing.chair",
            "product",
            Some("routing.home"),
            "chair",
            Some("stoel"),
        ),
        (
            "routing.table",
            "product",
            Some("routing.home"),
            "table",
            None,
        ),
        (
            "routing.tableQuote",
            "page",
            Some("routing.table"),
            "quote",
            None,
        ),
        (
            "routing.news",
            "listing",
            Some("routing.home"),
            "news",
            Some("nieuws"),
        ),
        (
            "routing.shop",
            "page",
            Some("routing.home"),
            "shop",
            Some("winkel"),
        ),
    ];
    for (name, content_type, parent, slug, dutch) in leaves {
        let title = json!({ "title": name.trim_start_matches("routing.") });
        seed.leaf(
            name,
            content_type,
            parent,
            "shop-en",
            slug,
            title.clone(),
            system,
        )
        .await;
        seed.publish(name, "shop-en", system).await;
        if let Some(dutch) = dutch {
            seed.localize(name, "shop-nl", dutch, title, system).await;
            seed.publish(name, "shop-nl", system).await;
        }
    }
}
