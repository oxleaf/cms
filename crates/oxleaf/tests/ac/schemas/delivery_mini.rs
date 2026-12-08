//! The schema `DeliveryMini` of the delivery tests: a page name override, renderers and
//! extensions of the test's own.
//!
//! - Site group `mini` with `mini-en` (locale `en`, no prefix) and `mini-nl` (locale `nl`, prefix
//!   `/nl`), both on the origin `http://mini.localhost`, which is also the admin origin and
//!   `APP_URL`.
//! - Content types: `page` (routable; children `page`, `landing-page`): `title` text, required, the
//!   title source; `intro` rich text; `cta` link; `blocks` (Quote, Text); `seo` `Seo`.
//!   `landing-page` (routable; declared page name `Special/Landing`): `title`. `menu`
//!   (non-routable; preview target `/`): `items`, a list of `menu-item` (`label` text, required;
//!   `link` link), and the implicit title field.
//! - Blocks: `quote` (`quote` text, required; `author` text), `text` (`body` rich text).
//! - Roles: `all` (the six leaf actions, `redirects.view`, `redirects.manage`), and `lab-admin` with
//!   only `users.manage`, assigned to nobody: an app in which no role holds `users.manage` does not
//!   boot. User `root` holds `all` on `mini`.
//! - With a renderer, the layout leaf `menu` at `/_data/menu`.
//! - Content ([`content`]), written as the `system` actor at `FIXTURE_NOW`: `mini.home` (`/` on
//!   both sites, "Home" and "Thuis"), `mini.hello` (`/hello` on `mini-en`), `mini.draft` (`/draft`,
//!   never published), `mini.landing` (`/landing`), `mini.menu` (`/_data/menu` on both sites,
//!   titled "Menu", with the items "Home" and "Draft"). Everything but `mini.draft` is published.

use oxleaf::Error;
use oxleaf::delivery::{BoxFuture, LeafProps, PropsContext, PropsExtension, Renderer, Variant};
use oxleaf::prelude::*;
use oxleaf::testing::seed::By;
use oxleaf::testing::{FIXTURE_NOW, SeedUser, TestApp, TestAppBuilder, fixture_id};
use serde_json::{Map, Value, json};

/// The origin of both sites, the admin and `APP_URL`.
pub const ORIGIN: &str = "http://mini.localhost";

/// "Given the schema `DeliveryMini`": its registration, environment and user, with the kit's
/// default renderer and the layout leaf `menu`.
pub fn builder() -> TestAppBuilder {
    without_renderer_builder().delivery(|delivery| {
        delivery.layout_leaf("menu", "/_data/menu");
    })
}

/// [`builder`] with a renderer of the test's own.
pub fn with_renderer(renderer: impl Renderer + 'static) -> TestAppBuilder {
    builder().renderer(renderer)
}

/// The schema built without a call to `Oxleaf::renderer`.
pub fn without_renderer() -> TestAppBuilder {
    without_renderer_builder().without_renderer()
}

/// [`builder`] whose registration also does `extra` in `oxleaf.rs`.
pub fn configured(extra: fn(&mut Oxleaf)) -> TestAppBuilder {
    environment(TestApp::builder().configure(move |ox| {
        configure(ox);
        extra(ox);
    }))
    .user(root())
}

fn without_renderer_builder() -> TestAppBuilder {
    environment(TestApp::builder().configure(configure)).user(root())
}

fn environment(builder: TestAppBuilder) -> TestAppBuilder {
    builder
        .env("APP_URL", ORIGIN)
        .env("OXLEAF_ADMIN_URL", ORIGIN)
        .env("OXLEAF_SITE_MINI_EN_URL", ORIGIN)
        .env("OXLEAF_SITE_MINI_NL_URL", ORIGIN)
}

/// "Given the schema `DeliveryMini` with its seed": [`builder`] and [`content`].
pub async fn build() -> TestApp {
    let app = builder().build().await;
    content(&app).await;
    app
}

/// The user `root`: `all` on `mini`.
pub fn root() -> SeedUser {
    SeedUser {
        name: "Root",
        email: "root@mini.test",
        admin_language: "en",
        assignments: vec![("all", "mini", None)],
    }
}

/// The registration of `DeliveryMini`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<LandingPage>();
    ox.content_type::<Menu>();
    ox.site_group("mini", |group| {
        group.site("mini-en", |site| site.locale("en"));
        group.site("mini-nl", |site| site.locale("nl").prefix("/nl"));
    });
    ox.role(
        Role::new("all")
            .allow(LeafAction::ALL)
            .capabilities([Capability::RedirectsView, Capability::RedirectsManage]),
    );
    ox.role(Role::new("lab-admin").capabilities([Capability::UsersManage]));
}

/// The UUID behind a `mini.*` name.
pub fn id(name: &str) -> LeafId {
    LeafId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

/// The content of `DeliveryMini`, written as the `system` actor at `FIXTURE_NOW`.
pub async fn content(app: &TestApp) {
    let system = By::System;
    let mut seed = app.seed();
    seed.at(FIXTURE_NOW);
    seed.leaf(
        "mini.home",
        "page",
        None,
        "mini-en",
        "",
        json!({ "title": "Home" }),
        system,
    )
    .await;
    seed.publish("mini.home", "mini-en", system).await;
    seed.localize(
        "mini.home",
        "mini-nl",
        "",
        json!({ "title": "Thuis" }),
        system,
    )
    .await;
    seed.publish("mini.home", "mini-nl", system).await;
    seed.leaf(
        "mini.hello",
        "page",
        Some("mini.home"),
        "mini-en",
        "hello",
        hello(),
        system,
    )
    .await;
    seed.publish("mini.hello", "mini-en", system).await;
    seed.leaf(
        "mini.draft",
        "page",
        Some("mini.home"),
        "mini-en",
        "draft",
        json!({ "title": "Draft" }),
        system,
    )
    .await;
    seed.leaf(
        "mini.landing",
        "landing-page",
        Some("mini.home"),
        "mini-en",
        "landing",
        json!({ "title": "Landing" }),
        system,
    )
    .await;
    seed.publish("mini.landing", "mini-en", system).await;
    seed.leaf("mini.menu", "menu", None, "mini-en", "menu", menu(), system)
        .await;
    seed.publish("mini.menu", "mini-en", system).await;
    seed.localize("mini.menu", "mini-nl", "menu", menu(), system)
        .await;
    seed.publish("mini.menu", "mini-nl", system).await;
}

/// The `_uid` `00000000-0000-4000-8000-00000000000N`.
pub fn uid(n: u8) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn hello() -> Value {
    json!({
        "title": "Hello",
        "intro": {
            "type": "doc",
            "content": [ { "type": "paragraph", "content": [
                { "type": "text", "text": "Hi " },
                { "type": "text", "text": "there", "marks": [ { "type": "bold" } ] }
            ] } ]
        },
        "cta": { "type": "url", "url": "https://example.com", "new_tab": true, "text": null },
        "blocks": [
            { "_uid": uid(1), "_type": "quote", "quote": "Fast & simple" },
            {
                "_uid": uid(2), "_type": "text",
                "body": { "type": "doc", "content": [ { "type": "paragraph", "content": [
                    { "type": "text", "text": "Body text" }
                ] } ] }
            }
        ]
    })
}

fn menu() -> Value {
    json!({
        "title": "Menu",
        "items": [
            { "_uid": uid(3), "label": "Home", "link": { "type": "page", "leaf": "@id:mini.home", "text": null } },
            { "_uid": uid(4), "label": "Draft", "link": { "type": "page", "leaf": "@id:mini.draft", "text": null } }
        ]
    })
}

/// The first extension: `{ "answer": 42, "who": "first" }`.
pub struct FirstExtension;

impl PropsExtension for FirstExtension {
    fn extend<'a>(
        &'a self,
        _cx: &'a PropsContext<'a>,
        _props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>> {
        Box::pin(async { Ok(object(json!({ "answer": 42, "who": "first" }))) })
    }
}

/// The second extension: `{ "who": "second", "cards": <the leaf refs of [mini.home]> }`.
pub struct SecondExtension;

impl PropsExtension for SecondExtension {
    fn extend<'a>(
        &'a self,
        cx: &'a PropsContext<'a>,
        _props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>> {
        Box::pin(async move {
            let cards = cx.leaf_refs(&[id("mini.home")]).await?;
            Ok(object(json!({
                "who": "second",
                "cards": serde_json::to_value(cards).expect("leaf refs serialize"),
            })))
        })
    }
}

/// The third extension: `{ "variant": "draft" }` in preview, else `{ "variant": "live" }`.
pub struct VariantExtension;

impl PropsExtension for VariantExtension {
    fn extend<'a>(
        &'a self,
        cx: &'a PropsContext<'a>,
        _props: &'a LeafProps,
    ) -> BoxFuture<'a, Result<Map<String, Value>, Error>> {
        let variant = if cx.variant() == Variant::Draft {
            "draft"
        } else {
            "live"
        };
        Box::pin(async move { Ok(object(json!({ "variant": variant }))) })
    }
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// `page` of `DeliveryMini`.
#[derive(ContentType)]
#[content_type(children(Page, LandingPage))]
pub struct Page {
    #[field(required)]
    pub title: String,
    pub intro: RichText,
    pub cta: Option<Link>,
    pub blocks: Blocks<MiniBlock>,
    pub seo: Seo,
}

/// `landing-page` of `DeliveryMini`.
#[derive(ContentType)]
#[content_type(page = "Special/Landing")]
pub struct LandingPage {
    #[field(required)]
    pub title: String,
}

/// `menu` of `DeliveryMini`.
#[derive(ContentType)]
#[content_type(non_routable, preview = "/")]
pub struct Menu {
    pub items: List<MenuItem>,
}

/// One item of a menu.
#[derive(FieldGroup)]
pub struct MenuItem {
    #[field(required)]
    pub label: String,
    pub link: Option<Link>,
}

/// The blocks of a page.
#[derive(BlockSet)]
pub enum MiniBlock {
    Quote(Quote),
    Text(Text),
}

#[derive(Block)]
pub struct Quote {
    #[field(required)]
    pub quote: String,
    pub author: String,
}

#[derive(Block)]
pub struct Text {
    pub body: RichText,
}
