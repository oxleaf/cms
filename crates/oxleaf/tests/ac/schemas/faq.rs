//! The schema `Faq` of the tests of relations declared `full`: their targets resolve in props with
//! all their fields, rich text and blocks included.
//!
//! - Content types: `page` (routable; children `page`; `title`, `faq` a multiple relation to
//!   `question` declared `full`, `related` a multiple relation to `question`, `blocks` with the
//!   block `faq-list`), `question` (non-routable; `title`, `answer` rich text, `topic` a relation to
//!   `topic`, `follow_up` a relation to `question` declared `full`) and `topic` (non-routable;
//!   `title`, `blurb` text).
//! - Block `faq-list`: `items`, a multiple relation to `question` declared `full`.
//! - The group `help` with `help-en` (locale `en`, no prefix) on `http://faq.test`, which is also
//!   the admin origin and `APP_URL`.
//! - Roles: `all` with every leaf action, and `help-admin` with only `users.manage`, assigned to
//!   nobody. User `root` holds `all` on `help`.
//! - The kit's default renderer.
//! - Content ([`content`]), written as the `system` actor at `FIXTURE_NOW` on `help-en`, every leaf
//!   published: the topic `faq.orders` ("Orders"); the questions `faq.shipping` (its answer links
//!   to the home page; topic `faq.orders`; follow-up `faq.returns`), `faq.returns` and
//!   `faq.payment`, each with the topic `faq.orders`; and the home page `faq.home` (`/`) with `faq`
//!   `[faq.shipping, faq.returns]`, `related` `[faq.shipping]` and one `faq-list` block whose
//!   `items` are `[faq.payment]`.

use oxleaf::id::LeafId;
use oxleaf::prelude::*;
use oxleaf::testing::seed::By;
use oxleaf::testing::{FIXTURE_NOW, SeedUser, TestApp, TestAppBuilder, fixture_id};
use serde_json::{Value, json};

/// The origin of the site, the admin and `APP_URL`.
pub const ORIGIN: &str = "http://faq.test";

/// `page`: routable, with questions in full and in the first-level form.
#[derive(ContentType)]
#[content_type(children(Page))]
pub struct Page {
    pub title: String,
    /// The questions the page answers, in full.
    #[field(full)]
    pub faq: Vec<Rel<Question>>,
    /// Related questions, in the first-level form.
    pub related: Vec<Rel<Question>>,
    pub blocks: Blocks<PageBlock>,
}

/// The blocks of a page.
#[derive(BlockSet)]
pub enum PageBlock {
    FaqList(FaqList),
}

/// `faq-list`: questions in full.
#[derive(Block)]
pub struct FaqList {
    #[field(full)]
    pub items: Vec<Rel<Question>>,
}

/// `question`: non-routable, with a rich text answer.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Question {
    pub title: String,
    pub answer: RichText,
    pub topic: Option<Rel<Topic>>,
    /// Declared `full`, but inside a referenced question it stays a first-level reference.
    #[field(full)]
    pub follow_up: Option<Rel<Question>>,
}

/// `topic`: non-routable.
#[derive(ContentType)]
#[content_type(non_routable)]
pub struct Topic {
    pub title: String,
    pub blurb: String,
}

/// The registration of `Faq`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Question>();
    ox.content_type::<Topic>();
    ox.site_group("help", |group| {
        group.site("help-en", |site| site.locale("en"));
    });
    ox.role(Role::new("all").allow(LeafAction::ALL));
    ox.role(Role::new("help-admin").capabilities([Capability::UsersManage]));
}

/// "Given the schema `Faq`": its registration, environment and user, no content.
pub fn builder() -> TestAppBuilder {
    TestApp::builder()
        .configure(configure)
        .env("APP_URL", ORIGIN)
        .env("OXLEAF_ADMIN_URL", ORIGIN)
        .env("OXLEAF_SITE_HELP_EN_URL", ORIGIN)
        .user(root())
}

/// "Given the schema `Faq` with its content": [`builder`] and [`content`].
pub async fn build() -> TestApp {
    let app = builder().build().await;
    content(&app).await;
    app
}

/// The user `root`: `all` on `help`.
pub fn root() -> SeedUser {
    SeedUser {
        name: "Root",
        email: "root@faq.test",
        admin_language: "en",
        assignments: vec![("all", "help", None)],
    }
}

/// The id behind a `faq.*` name.
pub fn id(name: &str) -> LeafId {
    LeafId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

/// A rich text document of one paragraph.
pub fn paragraph(content: Value) -> Value {
    json!({ "type": "doc", "content": [ { "type": "paragraph", "content": content } ] })
}

/// The content of `Faq`, written as the `system` actor at `FIXTURE_NOW`; every leaf published.
pub async fn content(app: &TestApp) {
    let system = By::System;
    let mut seed = app.seed();
    seed.at(FIXTURE_NOW);
    let leaves = [
        (
            "faq.orders",
            "topic",
            None,
            "orders",
            json!({ "title": "Orders", "blurb": "About orders" }),
        ),
        (
            "faq.home",
            "page",
            None,
            "",
            json!({
                "title": "Home",
                "faq": ["@id:faq.shipping", "@id:faq.returns"],
                "related": ["@id:faq.shipping"],
                "blocks": [ {
                    "_uid": "00000000-0000-4000-8000-000000000001",
                    "_type": "faq-list",
                    "items": ["@id:faq.payment"],
                } ],
            }),
        ),
        (
            "faq.shipping",
            "question",
            None,
            "shipping",
            json!({
                "title": "Shipping",
                "answer": paragraph(json!([
                    { "type": "text", "text": "See " },
                    {
                        "type": "text", "text": "home",
                        "marks": [ { "type": "link", "attrs": { "type": "page", "leaf": "@id:faq.home" } } ],
                    },
                ])),
                "topic": "@id:faq.orders",
                "follow_up": "@id:faq.returns",
            }),
        ),
        (
            "faq.returns",
            "question",
            None,
            "returns",
            json!({
                "title": "Returns",
                "answer": paragraph(json!([ { "type": "text", "text": "Within 30 days." } ])),
                "topic": "@id:faq.orders",
            }),
        ),
        (
            "faq.payment",
            "question",
            None,
            "payment",
            json!({
                "title": "Payment",
                "answer": paragraph(json!([ { "type": "text", "text": "By card." } ])),
                "topic": "@id:faq.orders",
            }),
        ),
    ];
    for (name, content_type, parent, slug, fields) in leaves {
        seed.leaf(name, content_type, parent, "help-en", slug, fields, system)
            .await;
        seed.publish(name, "help-en", system).await;
    }
}
