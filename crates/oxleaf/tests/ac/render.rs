//! Leaf props, the props plan and the renderer contract.

use std::collections::BTreeSet;

use oxleaf::delivery::{
    LeafProps, PageBinding, PropsBuilder, PropsPlan, ResolvedRefs, Variant, map_fields, props_plan,
};
use oxleaf::id::{AssetId, LeafId};
use oxleaf::schema::SchemaDescription;
use oxleaf::site::{Site, SiteRegistry};
use oxleaf::testing::{Fixture, PAGE_HEADER, PropsJsonRenderer, TestApp, fixture_id};
use serde_json::{Map, Value, json};

use crate::publish::{get_live, publish_now, unpublish_now};
use crate::schemas::delivery_mini::{self, FirstExtension, SecondExtension, VariantExtension};
use crate::schemas::faq;

/// The origin of `demo-en` and `demo-nl` in the kit.
const ORIGIN: &str = "http://localhost:8000";

/// The UUID string of a symbolic name.
pub(crate) fn id(name: &str) -> String {
    fixture_id(name).to_string()
}

pub(crate) fn leaf_id(name: &str) -> LeafId {
    LeafId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

pub(crate) fn asset_id(name: &str) -> AssetId {
    AssetId::from_uuid(fixture_id(name)).expect("a fixture id is never nil")
}

pub(crate) fn site(app: &TestApp, handle: &str) -> Site {
    app.resolve::<SiteRegistry>()
        .site(handle)
        .cloned()
        .unwrap_or_else(|| panic!("no site {handle}"))
}

/// `PropsBuilder::page` for a symbolic name, inside the app.
pub(crate) async fn page(
    app: &TestApp,
    name: &str,
    site_handle: &str,
    variant: Variant,
) -> Option<LeafProps> {
    let builder = app.resolve::<PropsBuilder>();
    let site = site(app, site_handle);
    let leaf = leaf_id(name);
    app.scope(async move || builder.page(&site, leaf, variant).await)
        .await
        .unwrap_or_else(|error| panic!("the props of {name} on {site_handle}: {error}"))
}

/// "The leaf props of `name` (`site`, live)": their JSON form.
pub(crate) async fn props(app: &TestApp, name: &str, site_handle: &str) -> Value {
    props_of(app, name, site_handle, Variant::Live).await
}

pub(crate) async fn props_of(
    app: &TestApp,
    name: &str,
    site_handle: &str,
    variant: Variant,
) -> Value {
    let props = page(app, name, site_handle, variant)
        .await
        .unwrap_or_else(|| panic!("{name} has props on {site_handle}"));
    serde_json::to_value(&props).expect("props serialize")
}

/// The block of a `blocks` array with this `_uid`.
fn block<'a>(blocks: &'a Value, uid: &str) -> &'a Value {
    blocks
        .as_array()
        .and_then(|blocks| blocks.iter().find(|block| block["_uid"] == uid))
        .unwrap_or_else(|| panic!("no block {uid} in {blocks:#}"))
}

fn keys(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .map(|object| object.keys().map(String::as_str).collect())
        .unwrap_or_default()
}

fn vectors(file: &str) -> Vec<Value> {
    let path = format!(
        "{}/../../packages/core/test-vectors/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {path}: {error}"));
    serde_json::from_str::<Vec<Value>>(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The names of the cases, checked against the names a file must hold.
pub(crate) fn assert_cases(cases: &[Value], required: &[&str]) {
    let names: BTreeSet<&str> = cases
        .iter()
        .filter_map(|case| case["name"].as_str())
        .collect();
    for name in required {
        assert!(names.contains(name), "the vectors lack the case {name}");
    }
}

pub(crate) fn read_vectors(file: &str) -> Vec<Value> {
    vectors(file)
}

#[laravel::test]
async fn ac_render_01_the_leaf_member_of_about() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.about", "demo-en").await;

    assert_eq!(
        props["leaf"],
        json!({
            "id": id("leaf.about"), "content_type": "page", "title": "About us", "slug": "about",
            "path": "/about", "href": "/about", "url": format!("{ORIGIN}/about"),
            "published_at": "2026-11-10T09:05:00Z"
        })
    );
}

#[laravel::test]
async fn ac_render_02_the_members_come_in_their_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let props = page(&app, "leaf.about", "demo-en", Variant::Live)
        .await
        .expect("props");

    let json: Value = serde_json::from_str(&serde_json::to_string(&props).expect("serializes"))
        .expect("reads back");

    assert_eq!(
        keys(&json),
        [
            "leaf",
            "fields",
            "site",
            "alternates",
            "ancestors",
            "seo",
            "layout",
            "data",
            "preview"
        ]
    );
    assert_eq!(keys(&json["fields"]), ["title", "blocks", "seo"]);
    assert_eq!(json["data"], json!({}));
    assert_eq!(json["preview"], Value::Null);
}

#[laravel::test]
async fn ac_render_03_blocks_keep_their_order_and_nesting() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.about", "demo-en").await;

    let blocks = props["fields"]["blocks"].as_array().expect("blocks");
    let uids: Vec<&Value> = blocks.iter().map(|block| &block["_uid"]).collect();
    let expected: Vec<Value> = [
        "uid.aboutHero",
        "uid.aboutText",
        "uid.aboutColumns",
        "uid.aboutQuote",
        "uid.aboutCta",
    ]
    .iter()
    .map(|name| Value::from(id(name)))
    .collect();
    assert_eq!(uids, expected.iter().collect::<Vec<_>>());
    let types: Vec<&str> = blocks
        .iter()
        .map(|block| block["_type"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(types, ["hero", "text", "columns", "quote", "cta"]);
    let columns = blocks[2]["columns"].as_array().expect("columns");
    assert_eq!(columns.len(), 2);
    for column in columns {
        assert_eq!(column["_type"], "column");
        assert!(column["_uid"].is_string(), "{column:#}");
    }
    let content: Vec<&Value> = columns[1]["content"]
        .as_array()
        .expect("content")
        .iter()
        .map(|block| &block["_type"])
        .collect();
    assert_eq!(content, [&json!("text"), &json!("image")]);
}

#[laravel::test]
async fn ac_render_04_the_hero_image_carries_its_data_per_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    for (site, alt) in [
        ("demo-en", "Snowy mountains at sunrise"),
        ("demo-nl", "Besneeuwde bergen bij zonsopgang"),
    ] {
        let props = props(&app, "leaf.about", site).await;
        let image = &block(&props["fields"]["blocks"], &id("uid.aboutHero"))["image"];

        assert_eq!(image["id"], id("asset.heroMountains"), "{site}");
        assert_eq!(image["kind"], "image");
        assert_eq!(image["width"], 2400);
        assert_eq!(image["height"], 1600);
        assert_eq!(image["focal_point"], json!({ "x": 50, "y": 40 }));
        assert_eq!(keys(&image["transforms"]), ["card", "square", "wide"]);
        assert_eq!(image["transforms"]["card"]["width"], 600);
        assert_eq!(image["transforms"]["card"]["height"], 400);
        assert_eq!(image["alt"], alt, "{site}");
    }
}

#[laravel::test]
async fn ac_render_05_an_image_without_dutch_alt_text_has_an_empty_alt() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.about", "demo-nl").await;

    let columns = &block(&props["fields"]["blocks"], &id("uid.aboutColumns"))["columns"];
    let image = &block(&columns[1]["content"], &id("uid.aboutColumn2Image"))["image"];
    assert_eq!(image["id"], id("asset.teamAda"));
    assert_eq!(image["alt"], "");
}

#[laravel::test]
async fn ac_render_06_a_relation_resolves_with_the_targets_fields() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.helloOxleaf", "demo-en").await;

    let category = &props["fields"]["category"];
    assert_eq!(category["id"], id("leaf.catProduct"));
    assert_eq!(category["content_type"], "category");
    assert_eq!(category["title"], "Product");
    assert_eq!(category["href"], "/categories/product");
    assert_eq!(keys(&category["fields"]), ["title", "description"]);
    assert_eq!(category["fields"]["title"], "Product");
}

#[laravel::test]
async fn ac_render_07_a_relation_inside_a_referenced_leaf_has_no_fields() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.helloOxleaf", "demo-en").await;

    let related = props["fields"]["related"].as_array().expect("related");
    assert_eq!(related.len(), 1, "{related:#?}");
    assert_eq!(related[0]["id"], id("leaf.winterSale"));
    assert_eq!(related[0]["href"], "/news/winter-sale");
    assert_eq!(
        related[0]["fields"]["summary"],
        "Big discounts this winter."
    );
    assert!(related[0]["fields"].get("body").is_none(), "{related:#?}");
    assert_eq!(
        related[0]["fields"]["category"]["id"],
        id("leaf.catProduct")
    );
    assert_eq!(related[0]["fields"]["category"]["fields"], Value::Null);
}

#[laravel::test]
async fn ac_render_08_references_resolve_on_the_dutch_site() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.helloOxleaf", "demo-nl").await;

    assert_eq!(
        props["fields"]["category"]["href"],
        "/nl/categorieen/product"
    );
    assert_eq!(
        props["fields"]["related"][0]["href"],
        "/nl/nieuws/winteractie"
    );
    assert_eq!(props["fields"]["related"][0]["title"], "Winteractie");
}

#[laravel::test]
async fn ac_render_09_plain_values_are_the_stored_values() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.helloOxleaf", "demo-en").await;
    let stored = get_live(&app, "leaf.helloOxleaf", "demo-en").await;

    for field in [
        "published_at",
        "format",
        "tags",
        "featured",
        "reading_time",
        "author_email",
    ] {
        assert_eq!(
            props["fields"][field], stored["fields"][field],
            "{field}: {stored:#}"
        );
        assert!(!props["fields"][field].is_null(), "{field}");
    }
    assert_eq!(props["fields"]["cta"], Value::Null);
}

#[laravel::test]
async fn ac_render_10_rich_text_is_the_resolved_document() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.helloOxleaf", "demo-en").await;

    assert_eq!(
        props["fields"]["body"],
        json!({ "type": "doc", "content": [ { "type": "paragraph", "content": [
            { "type": "text", "text": "Welcome to Oxleaf." }
        ] } ] })
    );
}

#[laravel::test]
async fn ac_render_11_a_link_to_a_draft_is_null() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.about", "demo-en").await;

    let cta = block(&props["fields"]["blocks"], &id("uid.aboutCta"));
    assert!(cta.get("link").is_some(), "{cta:#}");
    assert_eq!(cta["link"], Value::Null);
}

#[laravel::test]
async fn ac_render_12_a_link_to_a_published_page_resolves() {
    let app = TestApp::fixture(Fixture::Ux).await;
    publish_now(&app, "paula", "leaf.contact", "demo-en")
        .await
        .expect("paula publishes contact");

    let props = props(&app, "leaf.about", "demo-en").await;

    let link = &block(&props["fields"]["blocks"], &id("uid.aboutCta"))["link"];
    assert_eq!(link["type"], "page", "{link:#}");
    assert_eq!(link["href"], "/contact");
    assert_eq!(link["new_tab"], false);
    assert_eq!(
        link["leaf"],
        json!({ "id": id("leaf.contact"), "content_type": "page", "title": "Contact" })
    );
}

#[laravel::test]
async fn ac_render_13_an_unpublished_relation_drops_out() {
    let app = TestApp::fixture(Fixture::Ux).await;
    unpublish_now(&app, "paula", "leaf.winterSale", "demo-en")
        .await
        .expect("paula unpublishes the winter sale");

    let props = props(&app, "leaf.helloOxleaf", "demo-en").await;

    assert_eq!(props["fields"]["related"], json!([]));
}

#[laravel::test]
async fn ac_render_15_site_and_alternates() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.about", "demo-en").await;

    assert_eq!(
        props["site"],
        json!({ "handle": "demo-en", "name": "English", "locale": "en", "group": "demo",
                "url": format!("{ORIGIN}/") })
    );
    assert_eq!(
        props["alternates"],
        json!([
            { "site": "demo-en", "name": "English", "locale": "en",
              "url": format!("{ORIGIN}/about"), "current": true },
            { "site": "demo-nl", "name": "Nederlands", "locale": "nl",
              "url": format!("{ORIGIN}/nl/over-ons"), "current": false }
        ])
    );
}

#[laravel::test]
async fn ac_render_16_alternates_and_ancestors_of_team() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.team", "demo-en").await;

    let alternates = props["alternates"].as_array().expect("alternates");
    assert_eq!(alternates.len(), 1, "{alternates:#?}");
    assert_eq!(alternates[0]["site"], "demo-en");
    let ancestors = props["ancestors"].as_array().expect("ancestors");
    assert_eq!(ancestors.len(), 2, "{ancestors:#?}");
    assert_eq!(ancestors[0]["id"], id("leaf.home"));
    assert_eq!(ancestors[1]["id"], id("leaf.about"));
    assert_eq!(ancestors[0]["href"], "/");
    assert_eq!(ancestors[1]["href"], "/about");
    for ancestor in ancestors {
        assert!(ancestor.get("fields").is_some(), "{ancestor:#}");
        assert_eq!(ancestor["fields"], Value::Null);
    }
}

#[laravel::test]
async fn ac_render_17_the_dutch_root_ends_with_a_slash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.home", "demo-nl").await;

    assert_eq!(props["leaf"]["href"], "/nl/");
    assert!(
        props["site"]["url"]
            .as_str()
            .is_some_and(|url| url.ends_with("/nl/")),
        "{:#}",
        props["site"]
    );
}

#[laravel::test]
async fn ac_render_18_the_layout_leaves_of_demo() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.about", "demo-en").await;

    let menu = &props["layout"]["main_menu"];
    assert_eq!(menu["leaf"]["id"], id("leaf.mainMenu"));
    let items = menu["fields"]["items"].as_array().expect("items");
    let labels: Vec<&str> = items
        .iter()
        .map(|item| item["label"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(labels, ["Home", "About us", "News", "Contact"]);
    for item in items {
        assert!(item["_uid"].is_string(), "{item:#}");
    }
    let hrefs: Vec<&Value> = items[..3]
        .iter()
        .map(|item| &item["link"]["href"])
        .collect();
    assert_eq!(hrefs, [&json!("/"), &json!("/about"), &json!("/news")]);
    assert!(items[3].get("link").is_some(), "{:#}", items[3]);
    assert_eq!(items[3]["link"], Value::Null);
    assert_eq!(
        props["layout"]["settings"]["fields"]["site_name"],
        "Oxleaf Demo"
    );
}

#[laravel::test]
async fn ac_render_19_brand_b_has_settings_but_no_menu() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let props = props(&app, "leaf.bAbout", "brand-b-en").await;

    assert!(props["layout"].get("main_menu").is_some(), "{props:#}");
    assert_eq!(props["layout"]["main_menu"], Value::Null);
    assert_eq!(
        props["layout"]["settings"]["leaf"]["id"],
        id("leaf.bSettings")
    );
}

#[laravel::test]
async fn ac_render_20_the_draft_variant_shows_the_working_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let live = props_of(&app, "leaf.about", "demo-nl", Variant::Live).await;
    let draft = props_of(&app, "leaf.about", "demo-nl", Variant::Draft).await;

    let quote = id("uid.aboutQuote");
    let draft_quote = &block(&draft["fields"]["blocks"], &quote)["quote"];
    let live_quote = &block(&live["fields"]["blocks"], &quote)["quote"];
    assert_eq!(draft_quote, "Snel in gebruik, snel live.");
    assert!(live_quote.is_string(), "{live_quote:#}");
    assert_ne!(live_quote, draft_quote);
    let without_quote = |props: &Value| {
        let mut fields = props["fields"].clone();
        for block in fields["blocks"].as_array_mut().expect("blocks") {
            if block["_uid"] == quote {
                block["quote"] = Value::Null;
            }
        }
        fields
    };
    assert_eq!(without_quote(&draft), without_quote(&live));
}

#[laravel::test]
async fn ac_render_22_extensions_merge_into_data_in_order() {
    let app = delivery_mini::builder()
        .delivery(|delivery| {
            delivery
                .extend("page", FirstExtension)
                .extend("page", SecondExtension);
        })
        .build()
        .await;
    delivery_mini::content(&app).await;

    let props = props(&app, "mini.hello", "mini-en").await;

    let data = &props["data"];
    assert_eq!(keys(data), ["answer", "who", "cards"], "{data:#}");
    assert_eq!(data["answer"], 42);
    assert_eq!(data["who"], "second");
    let cards = data["cards"].as_array().expect("cards");
    assert_eq!(cards.len(), 1, "{cards:#?}");
    assert_eq!(cards[0]["id"], id("mini.home"));
    assert_eq!(cards[0]["title"], "Home");
    assert_eq!(cards[0]["href"], "/");
    assert!(cards[0]["fields"].is_object(), "{cards:#?}");
    assert_eq!(cards[0]["fields"]["title"], "Home");
}

fn invalid_layout_key(ox: &mut oxleaf::Oxleaf) {
    ox.renderer(PropsJsonRenderer::new())
        .layout_leaf("Main-Menu", "/_data/menu");
}

fn duplicate_layout_key(ox: &mut oxleaf::Oxleaf) {
    ox.renderer(PropsJsonRenderer::new())
        .layout_leaf("menu", "/_data/menu")
        .layout_leaf("menu", "/_data/menu");
}

fn unknown_extension_type(ox: &mut oxleaf::Oxleaf) {
    ox.renderer(PropsJsonRenderer::new())
        .extend("no-such-type", FirstExtension);
}

fn non_routable_extension_type(ox: &mut oxleaf::Oxleaf) {
    ox.renderer(PropsJsonRenderer::new())
        .extend("menu", FirstExtension);
}

fn two_renderers(ox: &mut oxleaf::Oxleaf) {
    ox.renderer(PropsJsonRenderer::new());
    ox.renderer(PropsJsonRenderer::new());
}

#[laravel::test]
async fn ac_render_23_invalid_delivery_registrations_stop_the_boot() {
    for (extra, named) in [
        (invalid_layout_key as fn(&mut oxleaf::Oxleaf), "Main-Menu"),
        (duplicate_layout_key, "menu"),
        (unknown_extension_type, "no-such-type"),
    ] {
        let failure = delivery_mini::configured(extra)
            .try_build()
            .await
            .err()
            .unwrap_or_else(|| panic!("the app with {named} boots"));
        assert!(
            failure.message.starts_with("oxleaf: "),
            "{}",
            failure.message
        );
        assert!(failure.message.contains(named), "{}", failure.message);
    }
}

#[laravel::test]
async fn an_extension_of_a_non_routable_type_stops_the_boot() {
    let failure = delivery_mini::configured(non_routable_extension_type)
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(failure.message.contains("`menu`"), "{}", failure.message);
}

/// A plan, a document's fields and resolved references give the expected props values.
fn map_case(case: &Value) -> (Value, Value) {
    let plan: PropsPlan = serde_json::from_value(case["plan"].clone()).expect("a plan");
    let refs: ResolvedRefs = serde_json::from_value(case["refs"].clone()).expect("refs");
    let fields: Map<String, Value> = case["fields"].as_object().cloned().expect("fields");
    let mapped = map_fields(&plan, &fields, &refs);
    (
        serde_json::to_value(&mapped).expect("serializes"),
        case["expected"].clone(),
    )
}

#[test]
fn ac_render_24_map_fields_gives_every_expected_value_of_the_shared_vectors() {
    let cases = read_vectors("props.json");
    assert_cases(
        &cases,
        &[
            "plain-values",
            "empty-values",
            "relation-single-resolved",
            "relation-single-missing",
            "relation-multiple-drops-missing",
            "relation-second-level-has-null-fields",
            "relation-full-takes-the-full-form",
            "asset-single-and-multiple",
            "asset-missing",
            "link-page-resolved",
            "link-page-missing",
            "link-url-new-tab",
            "link-url-bad-scheme",
            "link-email-and-phone",
            "embed-field",
            "asset-page-anchor-links",
            "rich-text-field",
            "blocks-nested-two-deep",
            "blocks-unknown-type-dropped",
            "struct-and-list",
            "undeclared-key-dropped",
        ],
    );
    for case in &cases {
        let (mapped, expected) = map_case(case);
        assert_eq!(mapped, expected, "case {}", case["name"]);
        let text = serde_json::to_string(&mapped).expect("serializes");
        let expected_keys: Vec<&str> = keys(&expected);
        assert_eq!(
            keys(&mapped),
            expected_keys,
            "the order of {}: {text}",
            case["name"]
        );
    }
}

#[laravel::test]
async fn ac_render_25_the_props_plan_of_article() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let schema = app.resolve::<SchemaDescription>();

    let plan = props_plan(&schema, "article").expect("a plan");
    let json = serde_json::to_value(&plan).expect("serializes");

    assert_eq!(json["title_field"], "title");
    assert_eq!(json["seo_field"], "seo");
    let handles: Vec<&str> = plan
        .root
        .iter()
        .map(|field| field.handle.as_str())
        .collect();
    assert_eq!(
        handles,
        [
            "title",
            "summary",
            "published_at",
            "category",
            "format",
            "tags",
            "featured",
            "reading_time",
            "author_email",
            "hero_image",
            "body",
            "cta",
            "related",
            "seo"
        ]
    );
    let field = |handle: &str| {
        json["root"]
            .as_array()
            .and_then(|root| root.iter().find(|field| field["handle"] == handle))
            .cloned()
            .unwrap_or_else(|| panic!("no field {handle}"))
    };
    assert_eq!(
        field("category"),
        json!({ "handle": "category", "type": "relation" })
    );
    assert_eq!(
        field("related"),
        json!({ "handle": "related", "type": "relation", "multiple": true })
    );
    assert_eq!(
        field("body"),
        json!({ "handle": "body", "type": "rich-text" })
    );
    assert_eq!(
        field("seo"),
        json!({ "handle": "seo", "type": "struct", "of": "seo" })
    );
    assert_eq!(json["structs"]["seo"].as_array().map(Vec::len), Some(4));
}

/// `GET path` on `mini-en`.
async fn mini_get(app: &TestApp, path: &str) -> oxleaf::testing::TestResponse {
    app.request("GET", path).site("mini-en").send().await
}

#[laravel::test]
async fn ac_render_27_the_declared_page_name_reaches_page_name() {
    let app = delivery_mini::build().await;

    let hello = mini_get(&app, "/hello").await;
    let landing = mini_get(&app, "/landing").await;

    assert_eq!(hello.status, 200, "{}", hello.text());
    assert_eq!(hello.header(PAGE_HEADER), Some("page"));
    assert_eq!(landing.status, 200, "{}", landing.text());
    assert_eq!(landing.header(PAGE_HEADER), Some("Special/Landing"));
}

#[laravel::test]
async fn ac_render_28_the_not_found_page_gets_the_site_and_the_layout() {
    let app = delivery_mini::builder()
        .delivery(|delivery| {
            delivery.not_found_page("lost");
        })
        .build()
        .await;
    delivery_mini::content(&app).await;

    let response = mini_get(&app, "/nope").await;

    assert_eq!(response.status, 404, "{}", response.text());
    assert_eq!(response.header(PAGE_HEADER), Some("lost"));
    let body = response.json();
    assert_eq!(keys(&body), ["site", "layout"]);
    assert_eq!(body["site"]["handle"], json!("mini-en"));
    assert_eq!(
        body["layout"]["menu"]["leaf"]["id"],
        json!(delivery_mini::id("mini.menu").to_string())
    );
    // The same site and live layout a page of the site gets.
    let page = props_of_mini(&app, "mini.hello").await;
    assert_eq!(body["site"], page["site"]);
    assert_eq!(body["layout"], page["layout"]);
}

#[laravel::test]
async fn ac_render_29_without_a_not_found_page_the_framework_answers() {
    let app = delivery_mini::build().await;

    let response = mini_get(&app, "/nope").await;

    assert_eq!(response.status, 404, "{}", response.text());
    assert_eq!(response.header(PAGE_HEADER), None);
}

#[laravel::test]
async fn ac_render_31_a_failing_render_is_a_server_error() {
    let app = delivery_mini::with_renderer(PropsJsonRenderer::new().failing_render())
        .build()
        .await;
    delivery_mini::content(&app).await;

    let response = mini_get(&app, "/hello").await;

    assert_eq!(response.status, 500, "{}", response.text());
    assert_eq!(response.header(PAGE_HEADER), None);
}

/// The live leaf props of a leaf of `DeliveryMini` on `mini-en`.
async fn props_of_mini(app: &TestApp, name: &str) -> Value {
    let builder = app.resolve::<PropsBuilder>();
    let site = site(app, "mini-en");
    let leaf = delivery_mini::id(name);
    let props = app
        .scope(async move || builder.page(&site, leaf, Variant::Live).await)
        .await
        .expect("the props build")
        .expect("the leaf has a live version");
    serde_json::to_value(&props).expect("props serialize")
}

#[laravel::test]
async fn ac_render_30_a_second_renderer_stops_the_boot() {
    let failure = delivery_mini::configured(two_renderers)
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure.message.contains("a renderer is already registered"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_render_32_validate_gets_one_binding_per_routable_type() {
    let renderer = PropsJsonRenderer::new();
    let validations = renderer.validations();

    let app = delivery_mini::with_renderer(renderer).build().await;
    delivery_mini::content(&app).await;

    let calls = validations.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let (bindings, not_found) = &calls[0];
    let mut bindings = bindings.clone();
    bindings.sort_by(|a, b| a.content_type.cmp(&b.content_type));
    assert_eq!(
        bindings,
        [
            PageBinding {
                content_type: "landing-page".to_owned(),
                page: "Special/Landing".to_owned()
            },
            PageBinding {
                content_type: "page".to_owned(),
                page: "page".to_owned()
            },
        ]
    );
    assert_eq!(*not_found, None);
}

#[laravel::test]
async fn ac_render_33_a_failing_validation_stops_the_boot() {
    let failure =
        delivery_mini::with_renderer(PropsJsonRenderer::new().failing_validate("no page"))
            .try_build()
            .await
            .err()
            .expect("the app does not boot");

    assert!(failure.message.contains("no page"), "{}", failure.message);
}

#[laravel::test]
async fn the_not_found_page_reaches_validate_as_the_renderer_names_it() {
    let renderer = PropsJsonRenderer::new();
    let validations = renderer.validations();

    let _app = delivery_mini::with_renderer(renderer)
        .delivery(|delivery| {
            delivery.not_found_page("lost");
        })
        .build()
        .await;

    assert_eq!(validations.calls()[0].1.as_deref(), Some("lost"));
}

#[laravel::test]
async fn without_a_renderer_the_app_boots_and_props_still_build() {
    let app = delivery_mini::without_renderer().build().await;
    delivery_mini::content(&app).await;

    let props = props(&app, "mini.hello", "mini-en").await;

    assert_eq!(props["leaf"]["id"], id("mini.hello"));
    assert_eq!(props["layout"], json!({}));
}

#[laravel::test]
async fn page_returns_none_for_a_draft_a_disabled_and_a_missing_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;

    assert!(
        page(&app, "leaf.contact", "demo-en", Variant::Live)
            .await
            .is_none()
    );
    assert!(
        page(&app, "leaf.team", "demo-nl", Variant::Draft)
            .await
            .is_none()
    );
    assert!(
        page(&app, "leaf.nothing", "demo-en", Variant::Live)
            .await
            .is_none()
    );
}

#[laravel::test]
async fn leaf_refs_keep_the_input_order_and_leave_out_what_does_not_resolve() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let builder = app.resolve::<PropsBuilder>();
    let demo = site(&app, "demo-en");
    let ids = [
        leaf_id("leaf.winterSale"),
        leaf_id("leaf.contact"),
        leaf_id("leaf.catProduct"),
    ];

    let refs = app
        .scope(async move || builder.leaf_refs(&demo, &ids).await)
        .await
        .expect("leaf refs");

    let found: Vec<LeafId> = refs.iter().map(|leaf| leaf.id).collect();
    assert_eq!(
        found,
        [leaf_id("leaf.winterSale"), leaf_id("leaf.catProduct")]
    );
    assert!(refs.iter().all(|leaf| leaf.fields.is_some()));
}

#[laravel::test]
async fn the_seo_member_falls_back_to_the_leaf() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("APP_ENV", "production")
        .build()
        .await;

    let hello = props(&app, "leaf.helloOxleaf", "demo-en").await;
    let about = props(&app, "leaf.about", "demo-en").await;

    assert_eq!(
        hello["seo"],
        json!({ "title": "Hello Oxleaf", "description": null,
                "canonical": format!("{ORIGIN}/news/hello-oxleaf"), "robots": null, "og_image": null })
    );
    assert_eq!(about["seo"]["title"], "About us");
}

#[laravel::test]
async fn delivery_mini_pages_carry_the_menu_and_extensions_see_the_live_variant() {
    let plain = delivery_mini::build().await;
    let extended = delivery_mini::builder()
        .delivery(|delivery| {
            delivery.extend("page", VariantExtension);
        })
        .build()
        .await;
    delivery_mini::content(&extended).await;

    let hello = props(&plain, "mini.hello", "mini-en").await;
    let variant = props(&extended, "mini.hello", "mini-en").await;

    assert_eq!(hello["layout"]["menu"]["leaf"]["id"], id("mini.menu"));
    let items = &hello["layout"]["menu"]["fields"]["items"];
    assert_eq!(items[0]["link"]["href"], "/");
    assert_eq!(items[1]["link"], Value::Null);
    assert_eq!(
        hello["fields"]["cta"],
        json!({ "type": "url", "href": "https://example.com", "text": null, "new_tab": true })
    );
    assert_eq!(variant["data"], json!({ "variant": "live" }));
}

#[laravel::test]
async fn ac_render_14_a_restored_leaf_renders_its_trashed_asset_as_absent() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::restore_as(&app, "paula", "leaf.oldPromo")
        .await
        .expect("restored");

    let props = props(&app, "leaf.oldPromo", "demo-en").await;

    assert_eq!(props["fields"]["hero_image"], Value::Null, "{props:#}");
    assert_eq!(props["fields"]["category"]["id"], id("leaf.catCommunity"));
}

#[laravel::test]
async fn ac_render_21_no_props_without_a_live_version_or_in_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let contact = page(&app, "leaf.contact", "demo-en", Variant::Live).await;
    let team = page(&app, "leaf.team", "demo-nl", Variant::Draft).await;
    let old_promo = page(&app, "leaf.oldPromo", "demo-en", Variant::Live).await;

    assert!(contact.is_none());
    assert!(team.is_none());
    assert!(old_promo.is_none());
}

#[laravel::test]
async fn ac_render_26_leaf_refs_leave_out_drafts_and_the_trash() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let builder = app.resolve::<PropsBuilder>();
    let demo = site(&app, "demo-en");
    let ids = [
        leaf_id("leaf.winterSale"),
        leaf_id("leaf.contact"),
        leaf_id("leaf.oldPromo"),
        leaf_id("leaf.catProduct"),
    ];

    let refs = app
        .scope(async move || builder.leaf_refs(&demo, &ids).await)
        .await
        .expect("leaf refs");

    let found: Vec<LeafId> = refs.iter().map(|leaf| leaf.id).collect();
    assert_eq!(
        found,
        [leaf_id("leaf.winterSale"), leaf_id("leaf.catProduct")]
    );
    assert!(refs.iter().all(|leaf| leaf.fields.is_some()));
}

/// The live leaf props of `faq.home` on `help-en`, and the storage statements they took.
async fn props_of_faq(app: &TestApp) -> (Value, u64) {
    let builder = app.resolve::<PropsBuilder>();
    let storage = app.storage();
    let site = site(app, "help-en");
    let leaf = faq::id("faq.home");
    let before = storage.statements_executed();
    let props = app
        .scope(async move || builder.page(&site, leaf, Variant::Live).await)
        .await
        .expect("the props build")
        .expect("the leaf has a live version");
    let statements = storage.statements_executed() - before;
    (
        serde_json::to_value(&props).expect("props serialize"),
        statements,
    )
}

#[laravel::test]
async fn ac_render_34_a_full_relation_resolves_its_targets_with_every_field() {
    let app = faq::build().await;

    let (props, _) = props_of_faq(&app).await;

    let fields = &props["fields"];
    let shipping = &fields["faq"][0];
    assert_eq!(shipping["id"], json!(faq::id("faq.shipping")));
    assert_eq!(shipping["href"], Value::Null);
    assert_eq!(
        shipping["fields"]["answer"],
        faq::paragraph(json!([
            { "type": "text", "text": "See " },
            {
                "type": "text", "text": "home",
                "marks": [ { "type": "link", "attrs": {
                    "href": "/", "new_tab": false, "leaf": faq::id("faq.home").to_string(),
                } } ],
            },
        ])),
        "{shipping:#}"
    );
    assert_eq!(shipping["fields"]["topic"]["title"], "Orders");
    assert_eq!(shipping["fields"]["topic"]["fields"], Value::Null);
    assert_eq!(
        shipping["fields"]["follow_up"]["id"],
        json!(faq::id("faq.returns"))
    );
    assert_eq!(shipping["fields"]["follow_up"]["fields"], Value::Null);
    assert_eq!(fields["faq"][1]["title"], "Returns");
    assert_eq!(
        fields["blocks"][0]["items"][0]["fields"]["answer"],
        faq::paragraph(json!([ { "type": "text", "text": "By card." } ]))
    );
    let related = fields["related"][0]["fields"]
        .as_object()
        .expect("related fields");
    assert!(!related.contains_key("answer"), "{related:?}");
    assert_eq!(related["topic"]["fields"], Value::Null);
}

#[laravel::test]
async fn ac_render_35_a_full_relation_reads_no_more_for_more_targets() {
    let app = faq::build().await;
    let (_, two) = props_of_faq(&app).await;
    let root = app.as_user("root");
    let home = faq::id("faq.home").to_string();
    let detail = root
        .read_json("leaf_get", json!({ "leaf": home, "site": "help-en" }))
        .await
        .expect("root reads home");
    root.dispatch_json(
        "leaf_update",
        json!({
            "leaf": home, "site": "help-en", "base_version": detail["version"],
            "fields": { "faq": [faq::id("faq.shipping").to_string()] },
        }),
    )
    .await
    .expect("root saves home");
    let detail = root
        .read_json("leaf_get", json!({ "leaf": home, "site": "help-en" }))
        .await
        .expect("root reads home");
    root.dispatch_json(
        "leaf_publish",
        json!({ "leaf": home, "site": "help-en", "base_version": detail["version"] }),
    )
    .await
    .expect("root publishes home");

    let (props, one) = props_of_faq(&app).await;

    assert_eq!(props["fields"]["faq"].as_array().map(Vec::len), Some(1));
    assert_eq!(one, two);
}

/// A catalogue reads its products and then all their variants in one batch.
struct Catalogue;

impl oxleaf::delivery::PropsExtension for Catalogue {
    fn extend<'a>(
        &'a self,
        cx: &'a oxleaf::delivery::PropsContext<'a>,
        page: &'a LeafProps,
    ) -> oxleaf::delivery::BoxFuture<'a, Result<Map<String, Value>, oxleaf::Error>> {
        use crate::schemas::owned::{Product, Variant};
        use oxleaf::Leaf;

        Box::pin(async move {
            let storage = laravel::resolve::<dyn oxleaf::storage::Storage>()
                .await
                .unwrap();
            let products = Leaf::<Product>::query()
                .site(cx.site())
                .children_of(page.leaf.id)
                .where_has_children::<Variant>(|q| q)
                .summaries(&*storage)
                .await?;
            let parents: Vec<_> = products.iter().map(|product| product.id).collect();
            let variants = Leaf::<Variant>::query()
                .site(cx.site())
                .children_of_any(&parents)
                .get(&*storage)
                .await?;
            let titles: Vec<_> = variants
                .into_iter()
                .map(|variant| variant.fields.title)
                .collect();
            Ok(Map::from_iter([("variants".into(), json!(titles))]))
        })
    }
}

#[laravel::test]
async fn ac_render_36_a_catalogue_batches_owned_children_for_one_twelve_and_a_hundred_products() {
    use crate::schemas::owned;
    use oxleaf::testing::seed::By;

    let app = owned::builder()
        .configure(|ox| {
            owned::configure(ox);
            ox.renderer(PropsJsonRenderer::new())
                .extend("page", Catalogue);
        })
        .build()
        .await;
    let mut seed = app.seed();
    seed.leaf(
        "catalogue",
        "page",
        None,
        "shop-en",
        "",
        json!({ "title": "Catalogue" }),
        By::System,
    )
    .await;
    seed.publish("catalogue", "shop-en", By::System).await;
    let mut counts = Vec::new();
    for i in 1..=100 {
        let product = format!("product-{i}");
        let variant = format!("variant-{i}");
        for (name, kind, parent) in [
            (&product, "product", "catalogue"),
            (&variant, "variant", &product),
        ] {
            seed.leaf(
                name,
                kind,
                Some(parent),
                "shop-en",
                name,
                json!({ "title": name }),
                By::System,
            )
            .await;
            seed.publish(name, "shop-en", By::System).await;
        }
        if matches!(i, 1 | 12 | 100) {
            let (page, count) = app
                .count_statements(props(&app, "catalogue", "shop-en"))
                .await;
            assert_eq!(page["ancestors"], json!([]));
            assert_eq!(page["alternates"][0]["site"], "shop-en");
            let titles = page["data"]["variants"].as_array().unwrap();
            assert_eq!(titles.len(), i);
            assert!(titles.contains(&json!(variant)));
            counts.push(count);
        }
    }
    assert!(counts[0] <= 4, "catalogue statements: {counts:?}");
    assert_eq!(counts, [counts[0]; 3]);
}

#[laravel::test]
async fn ac_render_37_one_and_twenty_full_answers_have_the_same_statement_budget() {
    use oxleaf::testing::seed::By;

    let app = faq::builder().build().await;
    let mut seed = app.seed();
    seed.leaf(
        "topic",
        "topic",
        None,
        "help-en",
        "orders",
        json!({ "title": "Orders" }),
        By::System,
    )
    .await;
    seed.publish("topic", "help-en", By::System).await;
    seed.leaf(
        "faq-root",
        "page",
        None,
        "help-en",
        "",
        json!({ "title": "Help" }),
        By::System,
    )
    .await;
    seed.publish("faq-root", "help-en", By::System).await;
    let mut questions = Vec::new();
    let mut counts = Vec::new();
    for i in 1..=20 {
        let name = format!("question-{i}");
        let answer = faq::paragraph(json!([{ "type": "text", "text": format!("Answer {i}") }]));
        seed.leaf(
            &name,
            "question",
            None,
            "help-en",
            &name,
            json!({
                "title": name, "answer": answer, "topic": "@id:topic"
            }),
            By::System,
        )
        .await;
        seed.publish(&name, "help-en", By::System).await;
        questions.push(format!("@id:{name}"));
        if matches!(i, 1 | 20) {
            let page = format!("faq-{i}");
            seed.leaf(
                &page,
                "page",
                Some("faq-root"),
                "help-en",
                &page,
                json!({ "title": "FAQ", "faq": questions }),
                By::System,
            )
            .await;
            seed.publish(&page, "help-en", By::System).await;
            let (page, count) = app.count_statements(props(&app, &page, "help-en")).await;
            assert_eq!(page["ancestors"][0]["id"], id("faq-root"));
            assert_eq!(page["alternates"][0]["current"], true);
            let faq = page["fields"]["faq"].as_array().unwrap();
            assert_eq!(faq.len(), i);
            assert_eq!(faq[i - 1]["fields"]["answer"], answer);
            assert_eq!(faq[i - 1]["fields"]["topic"]["title"], "Orders");
            counts.push(count);
        }
    }
    assert!(counts[0] <= 7, "FAQ statements: {counts:?}");
    assert_eq!(counts, [counts[0]; 2]);
}

#[laravel::test]
async fn ac_render_38_layout_paths_share_one_read_and_keep_their_keys() {
    let mut counts = Vec::new();
    for extra in [false, true] {
        let app = delivery_mini::builder()
            .delivery(move |delivery| {
                if extra {
                    delivery
                        .layout_leaf("landing", "/landing")
                        .layout_leaf("also_menu", "/_data/menu")
                        .layout_leaf("draft", "/draft")
                        .layout_leaf("missing", "/missing");
                }
            })
            .build()
            .await;
        delivery_mini::content(&app).await;
        let (page, count) = app
            .count_statements(props(&app, "mini.hello", "mini-en"))
            .await;
        let layout = &page["layout"];
        assert_eq!(layout["menu"]["leaf"]["id"], id("mini.menu"));
        if extra {
            assert_eq!(layout["landing"]["leaf"]["id"], id("mini.landing"));
            assert_eq!(layout["also_menu"], layout["menu"]);
            assert_eq!(layout.get("draft"), Some(&Value::Null));
            assert_eq!(layout.get("missing"), Some(&Value::Null));
        }
        counts.push(count);
    }
    assert!(counts[0] <= 7, "layout statements: {counts:?}");
    assert_eq!(counts[0], counts[1]);
}

#[laravel::test]
async fn ac_render_39_an_editable_not_found_leaf_uses_the_sites_live_page_props() {
    let app = delivery_mini::builder()
        .env("APP_ENV", "production")
        .delivery(|delivery| {
            delivery
                .not_found_leaf("mini-en", "/hello")
                .not_found_leaf("mini-nl", "/");
        })
        .build()
        .await;
    delivery_mini::content(&app).await;
    let missing = mini_get(&app, "/missing").await;
    let live = mini_get(&app, "/hello").await;
    assert_eq!(missing.status, 404, "{}", missing.text());
    assert_eq!(missing.header(PAGE_HEADER), Some("page"));
    assert_eq!(missing.header("x-robots-tag"), Some("noindex"));
    assert_eq!(missing.header("cache-control"), Some("private, no-cache"));
    assert_eq!(missing.header("set-cookie"), None);
    assert_eq!(live.status, 200);
    let mut expected = live.json();
    assert_eq!(expected["seo"]["robots"], Value::Null);
    expected["seo"]["robots"] = json!("noindex");
    assert_eq!(missing.json(), expected);

    let dutch = app.request("GET", "/missing").site("mini-nl").send().await;
    assert_eq!(dutch.status, 404);
    assert_eq!(dutch.json()["leaf"]["title"], "Thuis");
    let head = app.request("HEAD", "/missing").site("mini-en").send().await;
    assert_eq!(head.status, 404);
    assert!(head.body.is_empty());
    assert_eq!(head.header("x-robots-tag"), Some("noindex"));
}

#[laravel::test]
async fn ac_render_40_an_unavailable_not_found_leaf_keeps_the_existing_fallback() {
    let app = delivery_mini::builder()
        .delivery(|delivery| {
            delivery
                .not_found_page("lost")
                .not_found_leaf("mini-en", "/draft")
                .not_found_leaf("mini-nl", "/missing");
        })
        .build()
        .await;
    delivery_mini::content(&app).await;
    for site in ["mini-en", "mini-nl"] {
        let response = app.request("GET", "/missing").site(site).send().await;
        assert_eq!(response.status, 404);
        assert_eq!(response.header(PAGE_HEADER), Some("lost"));
        let live = props(&app, "mini.home", site).await;
        assert_eq!(
            response.json(),
            json!({
                "site": live["site"],
                "layout": live["layout"],
            })
        );
    }

    let app = delivery_mini::builder()
        .delivery(|delivery| {
            delivery.not_found_leaf("mini-en", "/gone");
        })
        .build()
        .await;
    let response = mini_get(&app, "/missing").await;
    assert_eq!(response.status, 404);
    assert_eq!(response.header(PAGE_HEADER), None);
}

#[laravel::test]
async fn ac_render_41_not_found_leaf_configuration_is_checked_at_boot() {
    for (site, path, reason) in [
        ("other", "/404", "unknown site"),
        ("mini-en", "https://example.test/404", "page path"),
        ("mini-en", "/_data/menu", "page path"),
        ("mini-en", "/404?query", "page path"),
        ("mini-en", "/second", "registered twice"),
    ] {
        let error = delivery_mini::builder()
            .delivery(move |d| {
                d.not_found_leaf("mini-en", "/404")
                    .not_found_leaf(site, path);
            })
            .try_build()
            .await
            .err()
            .expect("bad registration");
        assert!(
            error.message.contains("not_found_leaf") && error.message.contains(reason),
            "{}",
            error.message
        );
    }
}

#[laravel::test]
async fn ac_render_42_a_handler_not_found_uses_the_error_leaf_without_dispatching_its_handler() {
    use crate::schemas::routing;

    let app = routing::builder()
        .delivery(|delivery| {
            delivery.not_found_leaf("shop-en", "/chair");
        })
        .build()
        .await;
    routing::content(&app).await;
    let response = app.request("GET", "/news/p4").site("shop-en").send().await;
    assert_eq!(response.status, 404);
    let props = response.json();
    assert_eq!(props["leaf"]["id"], json!(routing::id("routing.chair")));
    assert!(props["data"].get("handled").is_none());
    assert_eq!(props["preview"], Value::Null);
    assert!(props.get("route").is_none());
}
