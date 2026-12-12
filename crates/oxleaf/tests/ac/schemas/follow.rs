//! The schemas `Follow` and `Follow32` of following a site, and their content.
//!
//! `Follow`:
//!
//! - `page`: routable; children `page` and `memo`; the fields `title`, `intro`, `code` (shared),
//!   `local_note` (does not follow), `body` (rich text), `blocks` (`hero`, `text`, `group`; at most
//!   6), `links` (a list of `link-row`) and `own_blocks` (`text`; does not follow).
//! - `memo`: routable, no children, `follows = false` as the type's default; `title`, `text` and
//!   `pinned` (follows).
//! - Blocks `hero` (`heading`, `subheading`, `level`), `text` (`body`, `note` that does not
//!   follow) and `group` (`items`, blocks `text`); the field group `link-row` (`label`, `weight`).
//! - The group `hq`: `hq-de` (`de`, `/de`), `hq-en` (`en`), `shop-en` (`en-GB`, `/shop`, follows
//!   `hq-en`) and `hq-nl` (`nl`, `/nl`, follows `hq-en`), all on `http://follow.test`.
//! - Roles `all` (every leaf action), `translator` (`view`, `translate`), `viewer` (`view`), and
//!   `follow-admin` (`users.manage`, assigned to nobody); users `root` (`all` on `hq`), `tom`
//!   (`translator` on `hq-en`) and `vic` (`viewer` on `hq-nl`).
//!
//! `Follow/base` ([`base`]): the home leaf `follow.base` created on `hq-en` and enabled as a copy
//! on the three other sites, and the `memo` `follow.memo` under it on `hq-en`, enabled on `hq-nl`.
//! Every document is at version 1 with one revision.
//!
//! `Follow32` ([`wide`]): the group `wide` of `wide-00` and `wide-01` to `wide-31`, each of which
//! follows `wide-00`; its content `wide.note` (on every site) and `wide.solo` (on `wide-00` only).

use oxleaf::id::LeafId;
use oxleaf::prelude::*;
use oxleaf::testing::{SeedUser, TestApp, TestAppBuilder, fixture_id};
use serde_json::{Value, json};

/// The origin of every site and of the admin.
pub const ORIGIN: &str = "http://follow.test";

/// `page` of `Follow`.
#[derive(ContentType)]
#[content_type(children(Page, Memo))]
pub struct Page {
    pub title: String,
    pub intro: String,
    #[shared]
    pub code: String,
    #[field(follows = false)]
    pub local_note: String,
    pub body: RichText,
    #[field(max = 6)]
    pub blocks: Blocks<PageBlock>,
    pub links: List<LinkRow>,
    #[field(follows = false)]
    pub own_blocks: Blocks<OwnBlock>,
}

/// `memo` of `Follow`: its own fields do not follow, except `pinned`.
#[derive(ContentType)]
#[content_type(follows = false)]
pub struct Memo {
    pub title: String,
    pub text: String,
    #[field(follows = true)]
    pub pinned: String,
}

/// The block `hero`.
#[derive(Block)]
pub struct Hero {
    pub heading: String,
    pub subheading: String,
    pub level: Option<i64>,
}

/// The block `text`.
#[derive(Block)]
pub struct Text {
    pub body: String,
    #[field(follows = false)]
    pub note: String,
}

/// The block `group`.
#[derive(Block)]
pub struct Group {
    pub items: Blocks<GroupItem>,
}

/// The blocks of `page.blocks`.
#[derive(BlockSet)]
pub enum PageBlock {
    Hero(Hero),
    Text(Text),
    Group(Group),
}

/// The blocks of `page.own_blocks`.
#[derive(BlockSet)]
pub enum OwnBlock {
    Text(Text),
}

/// The blocks of `group.items`.
#[derive(BlockSet)]
pub enum GroupItem {
    Text(Text),
}

/// The field group `link-row`.
#[derive(FieldGroup)]
pub struct LinkRow {
    pub label: String,
    pub weight: Option<i64>,
}

/// "Given the schema `Follow`", without content.
pub fn builder() -> TestAppBuilder {
    let mut builder = TestApp::builder()
        .configure(configure)
        .user(root())
        .user(tom())
        .user(vic());
    for (variable, value) in [
        ("APP_URL", ORIGIN),
        ("OXLEAF_ADMIN_URL", ORIGIN),
        ("OXLEAF_SITE_HQ_DE_URL", ORIGIN),
        ("OXLEAF_SITE_HQ_EN_URL", ORIGIN),
        ("OXLEAF_SITE_SHOP_EN_URL", ORIGIN),
        ("OXLEAF_SITE_HQ_NL_URL", ORIGIN),
    ] {
        builder = builder.env(variable, value);
    }
    builder
}

/// The registration of `Follow`.
pub fn configure(ox: &mut Oxleaf) {
    ox.content_type::<Page>();
    ox.content_type::<Memo>();
    ox.site_group("hq", |group| {
        group.site("hq-de", |site| site.locale("de").prefix("/de"));
        group.site("hq-en", |site| site.locale("en"));
        group.site("shop-en", |site| {
            site.locale("en-GB").prefix("/shop").follows("hq-en")
        });
        group.site("hq-nl", |site| {
            site.locale("nl").prefix("/nl").follows("hq-en")
        });
    });
    ox.role(Role::new("all").allow(LeafAction::ALL));
    ox.role(Role::new("translator").allow([View, Translate]));
    ox.role(Role::new("viewer").allow([View]));
    ox.role(Role::new("follow-admin").capabilities([Capability::UsersManage]));
}

/// `root`: `all` on the group `hq`.
pub fn root() -> SeedUser {
    SeedUser {
        name: "Root",
        email: "root@follow.test",
        admin_language: "en",
        assignments: vec![("all", "hq", None)],
    }
}

/// `tom`: `translator` on the site `hq-en`.
pub fn tom() -> SeedUser {
    SeedUser {
        name: "Tom",
        email: "tom@follow.test",
        admin_language: "en",
        assignments: vec![("translator", "hq-en", None)],
    }
}

/// `vic`: `viewer` on the site `hq-nl`.
pub fn vic() -> SeedUser {
    SeedUser {
        name: "Vic",
        email: "vic@follow.test",
        admin_language: "en",
        assignments: vec![("viewer", "hq-nl", None)],
    }
}

/// `uid.<name>` of the schema `Follow`: `fixture_id("follow.uid.<name>")`.
pub fn uid(name: &str) -> String {
    fixture_id(&format!("follow.uid.{name}")).to_string()
}

/// A rich text document of one paragraph.
pub fn paragraph(text: &str) -> Value {
    json!({ "type": "doc", "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": text } ] } ] })
}

/// A `text` block.
pub fn text_block(name: &str, body: &str, note: &str) -> Value {
    json!({ "_type": "text", "_uid": uid(name), "body": body, "note": note })
}

/// The fields of `follow.base` in `Follow/base`.
pub fn base_fields() -> Value {
    json!({
        "title": "Base",
        "intro": "Intro",
        "code": "C-1",
        "local_note": "Note",
        "body": paragraph("Body"),
        "blocks": [
            { "_type": "hero", "_uid": uid("h"), "heading": "Welcome", "subheading": "", "level": 1 },
            text_block("a", "Alpha", "n-a"),
            text_block("b", "Beta", ""),
            { "_type": "group", "_uid": uid("g"), "items": [
                { "_type": "text", "_uid": uid("g1"), "body": "Inner one", "note": "" },
                { "_type": "text", "_uid": uid("g2"), "body": "Inner two", "note": "" },
            ] },
        ],
        "links": [
            { "_uid": uid("l1"), "label": "One", "weight": 1 },
            { "_uid": uid("l2"), "label": "Two", "weight": 2 },
        ],
        "own_blocks": [ text_block("o1", "Own", "") ],
    })
}

/// The leaves of `Follow/base`.
pub struct Base {
    pub base: LeafId,
    pub memo: LeafId,
}

/// "Given the schema `Follow` with the content `Follow/base`".
pub async fn base() -> (TestApp, Base) {
    let app = builder().build().await;
    let base = with_base(&app).await;
    (app, base)
}

/// Writes `Follow/base` into an app of the schema `Follow`.
pub async fn with_base(app: &TestApp) -> Base {
    let root = app.as_user("root");
    let created = root
        .dispatch_json(
            "leaf_create",
            json!({ "site": "hq-en", "content_type": "page", "fields": base_fields() }),
        )
        .await
        .expect("root creates follow.base");
    let base: LeafId = serde_json::from_value(created["leaf"].clone()).expect("a leaf id");
    for site in ["hq-de", "shop-en", "hq-nl"] {
        root.dispatch_json(
            "leaf_enable",
            json!({ "leaf": base, "site": site, "start_from": "copy", "source": "hq-en" }),
        )
        .await
        .unwrap_or_else(|error| panic!("root enables follow.base on {site}: {error}"));
    }
    let created = root
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "hq-en", "content_type": "memo", "parent": base,
                "fields": { "title": "Memo", "text": "T", "pinned": "P" },
            }),
        )
        .await
        .expect("root creates follow.memo");
    let memo: LeafId = serde_json::from_value(created["leaf"].clone()).expect("a leaf id");
    root.dispatch_json(
        "leaf_enable",
        json!({ "leaf": memo, "site": "hq-nl", "start_from": "copy", "source": "hq-en" }),
    )
    .await
    .expect("root enables follow.memo on hq-nl");
    Base { base, memo }
}

/// `note` of `Follow32`.
#[derive(ContentType)]
#[content_type(children(Note))]
pub struct Note {
    pub title: String,
    pub text: String,
}

/// The registration of `Follow32`.
pub fn configure_wide(ox: &mut Oxleaf) {
    ox.content_type::<Note>();
    ox.site_group("wide", |group| {
        group.site("wide-00", |site| site.locale("en"));
        for n in 1..32 {
            let handle = format!("wide-{n:02}");
            let prefix = format!("/s{n:02}");
            group.site(&handle, |site| {
                site.locale("en").prefix(&prefix).follows("wide-00")
            });
        }
    });
    ox.role(Role::new("all").allow(LeafAction::ALL));
    ox.role(Role::new("wide-admin").capabilities([Capability::UsersManage]));
}

/// The leaves of `Follow32/base`.
pub struct Wide {
    pub note: LeafId,
    pub solo: LeafId,
}

/// "Given the schema `Follow32` with the content `Follow32/base`".
pub async fn wide() -> (TestApp, Wide) {
    let mut builder = TestApp::builder()
        .configure(configure_wide)
        .user(SeedUser {
            name: "Root",
            email: "root@wide.test",
            admin_language: "en",
            assignments: vec![("all", "wide", None)],
        })
        .env("APP_URL", "http://wide.test")
        .env("OXLEAF_ADMIN_URL", "http://wide.test");
    for n in 0..32 {
        builder = builder.env(&format!("OXLEAF_SITE_WIDE_{n:02}_URL"), "http://wide.test");
    }
    let app = builder.build().await;
    let root = app.as_user("root");
    let created = root
        .dispatch_json(
            "leaf_create",
            json!({ "site": "wide-00", "content_type": "note", "fields": { "title": "Wide", "text": "A" } }),
        )
        .await
        .expect("root creates wide.note");
    let note: LeafId = serde_json::from_value(created["leaf"].clone()).expect("a leaf id");
    for n in 1..32 {
        let site = format!("wide-{n:02}");
        root.dispatch_json(
            "leaf_enable",
            json!({ "leaf": note, "site": site, "start_from": "copy" }),
        )
        .await
        .unwrap_or_else(|error| panic!("root enables wide.note on {site}: {error}"));
    }
    let created = root
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "wide-00", "content_type": "note", "parent": note,
                "fields": { "title": "Solo", "text": "A" },
            }),
        )
        .await
        .expect("root creates wide.solo");
    let solo: LeafId = serde_json::from_value(created["leaf"].clone()).expect("a leaf id");
    (app, Wide { note, solo })
}
