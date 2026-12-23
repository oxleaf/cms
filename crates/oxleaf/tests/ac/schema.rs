//! SCHEMA: declaring the content model, content type properties and the schema description.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use std::collections::BTreeSet;
use std::sync::Arc;

use oxleaf::Oxleaf;
use oxleaf::prelude::{AssetId, ContentType as _, LeafId};
use oxleaf::schema::{
    AssetFacts, FieldKind, FieldType, LeafFacts, RefLookup, SchemaDescription, SchemaError,
};
use oxleaf::testing::{BootFailure, Fixture, TestApp};
use serde_json::{Value, json};

use crate::schemas::describe;
use crate::schemas::{bare, kitchen, kitchen_shelf, note_memo, page_landing, recursive, shape};
use crate::schemas::{follow, forwarded, titled, twin};

/// The boot failure of an app with the registration.
async fn boot_failure(configure: fn(&mut Oxleaf)) -> BootFailure {
    TestApp::builder()
        .configure(configure)
        .try_build()
        .await
        .err()
        .expect("the app does not boot")
}

/// The member `key` of the JSON object whose `handle` is `handle` in the array `list`.
fn by_handle<'a>(list: &'a Value, handle: &str) -> &'a Value {
    list.as_array()
        .expect("an array")
        .iter()
        .find(|item| item["handle"] == handle)
        .unwrap_or_else(|| panic!("no `{handle}` in {list}"))
}

fn handles(list: &Value) -> Vec<&str> {
    list.as_array()
        .expect("an array")
        .iter()
        .map(|item| item["handle"].as_str().expect("a handle"))
        .collect()
}

/// The JSON of the field `field` of the content type `content_type`.
fn content_type_field<'a>(description: &'a Value, content_type: &str, field: &str) -> &'a Value {
    by_handle(
        &by_handle(&description["content_types"], content_type)["fields"],
        field,
    )
}

/// "Given the UX fixture": the description of an app built from `Fixture::Ux`, and its JSON.
async fn ux() -> (Arc<SchemaDescription>, Value) {
    let app = TestApp::fixture(Fixture::Ux).await;
    let description = app.resolve::<SchemaDescription>();
    let json = description.to_value();
    (description, json)
}

/// The JSON of the field `field` of the block `block`.
fn block_field<'a>(description: &'a Value, block: &str, field: &str) -> &'a Value {
    by_handle(&by_handle(&description["blocks"], block)["fields"], field)
}

#[laravel::test]
async fn ac_schema_03_labels_name_only_the_languages_they_declare() {
    let (_, json) = ux().await;

    assert_eq!(
        content_type_field(&json, "article", "title")["label"],
        json!({ "en": "Title", "nl": "Titel" })
    );
    let site_name = &content_type_field(&json, "settings", "site_name")["label"];
    assert_eq!(site_name, &json!({ "en": "Site name" }));
    assert!(site_name.get("nl").is_none());
}

#[laravel::test]
async fn ac_schema_04_a_plural_label_is_declared_or_derived() {
    let (_, json) = ux().await;

    assert_eq!(
        by_handle(&json["content_types"], "article")["label_plural"],
        json!({ "en": "Articles", "nl": "Artikelen" })
    );
    assert_eq!(
        by_handle(&json["blocks"], "column")["label_plural"]["en"],
        "Columns"
    );
}

#[laravel::test]
async fn ac_schema_05_a_struct_field_takes_its_groups_label_and_a_list_its_humanized_handle() {
    let (_, json) = ux().await;

    assert_eq!(
        content_type_field(&json, "article", "seo")["label"],
        json!({ "en": "SEO" })
    );
    assert_eq!(
        content_type_field(&json, "menu", "items")["label"],
        json!({ "en": "Items" })
    );
}

#[laravel::test]
async fn ac_schema_06_registering_the_content_types_brings_what_they_reach() {
    let (description, json) = ux().await;

    assert_eq!(
        handles(&json["content_types"]),
        ["article", "category", "menu", "page", "settings"]
    );
    assert_eq!(
        handles(&json["blocks"]),
        [
            "column", "columns", "cta", "gallery", "hero", "image", "quote", "text"
        ]
    );
    assert_eq!(
        handles(&json["groups"]),
        ["menu-item", "seo", "social-link"]
    );
    assert_eq!(description.blocks().len(), 8);
    assert_eq!(description.groups().len(), 3);
}

#[laravel::test]
async fn ac_schema_07_a_blocks_field_lists_its_blocks_and_picker_groups_in_order() {
    let (_, json) = ux().await;

    let options = &content_type_field(&json, "page", "blocks")["options"];
    assert_eq!(
        options["blocks"],
        json!([
            "hero", "columns", "text", "quote", "cta", "image", "gallery"
        ])
    );
    let groups: Vec<(&str, &Value)> = options["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|group| {
            (
                group["handle"].as_str().expect("a handle"),
                &group["blocks"],
            )
        })
        .collect();
    assert_eq!(
        groups,
        [
            ("layout", &json!(["hero", "columns"])),
            ("content", &json!(["text", "quote", "cta"])),
            ("media", &json!(["image", "gallery"])),
        ]
    );
    let columns = &block_field(&json, "columns", "columns")["options"];
    assert_eq!(columns["blocks"], json!(["column"]));
    assert_eq!(columns["groups"], json!([]));
}

#[laravel::test]
async fn ac_schema_32_routability_page_and_preview_target_are_described() {
    let (_, json) = ux().await;
    let content_type = |handle: &str| by_handle(&json["content_types"], handle).clone();

    let menu = content_type("menu");
    assert_eq!(menu["routable"], false);
    assert_eq!(menu["page"], Value::Null);
    assert_eq!(menu["preview"], json!({ "target": "path", "path": "/" }));
    assert_eq!(
        content_type("settings")["preview"],
        json!({ "target": "none", "path": null })
    );
    let article = content_type("article");
    assert_eq!(article["routable"], true);
    assert_eq!(article["page"], "Article");
    assert_eq!(article["preview"], json!({ "target": "own", "path": null }));
}

#[laravel::test]
async fn ac_schema_33_children_keep_their_declaration_order() {
    let (_, json) = ux().await;

    assert_eq!(
        by_handle(&json["content_types"], "page")["children"],
        json!(["page", "article", "category"])
    );
    assert_eq!(
        by_handle(&json["content_types"], "article")["children"],
        json!([])
    );
}

#[laravel::test]
async fn ac_schema_34_allows_child_follows_roots_routability_and_children() {
    use oxleaf::schema::ParentKind;

    let (description, _) = ux().await;

    assert!(description.allows_child(ParentKind::TreeRoot, "page"));
    assert!(description.allows_child(ParentKind::DataRoot, "settings"));
    assert!(description.allows_child(ParentKind::Leaf("page"), "article"));
    assert!(!description.allows_child(ParentKind::TreeRoot, "settings"));
    assert!(!description.allows_child(ParentKind::DataRoot, "page"));
    assert!(!description.allows_child(ParentKind::Leaf("article"), "page"));
    assert!(!description.allows_child(ParentKind::Leaf("page"), "no-such-type"));
}

#[laravel::test]
async fn ac_schema_35_a_type_without_a_title_field_gets_the_implicit_one_first() {
    let (_, json) = ux().await;
    let content_type = |handle: &str| by_handle(&json["content_types"], handle).clone();

    let article = content_type("article");
    assert_eq!(article["title"], "title");
    assert!(
        article["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .all(|field| field["implicit"] == false)
    );
    let menu = content_type("menu");
    assert_eq!(menu["title"], "title");
    assert_eq!(handles(&menu["fields"]), ["title", "items"]);
    let title = by_handle(&menu["fields"], "title");
    assert_eq!(title["implicit"], true);
    assert_eq!(title["type"], "text");
    assert_eq!(title["required"], true);
    assert_eq!(title["label"], json!({ "en": "Title", "nl": "Titel" }));
    assert_eq!(title["options"], json!({ "multiline": false, "max": 120 }));
    assert_eq!(
        handles(&content_type("settings")["fields"]),
        ["title", "site_name", "contact_email", "social_links"]
    );
}

#[laravel::test]
async fn ac_schema_38_indexed_shared_and_required_are_described_per_field() {
    let (_, json) = ux().await;
    let flags = |field: &str| {
        let field = content_type_field(&json, "article", field);
        (
            field["indexed"].clone(),
            field["shared"].clone(),
            field["required"].clone(),
        )
    };

    assert_eq!(
        flags("published_at"),
        (json!(true), json!(true), json!(true))
    );
    let (indexed, shared, _) = flags("featured");
    assert_eq!((indexed, shared), (json!(false), json!(true)));
    let (indexed, shared, _) = flags("summary");
    assert_eq!((indexed, shared), (json!(false), json!(false)));
}

#[laravel::test]
async fn ac_schema_40_the_canonical_json_reads_back_to_itself() {
    let (description, _) = ux().await;
    let json = description.to_json();

    let read = SchemaDescription::from_json(&json).expect("the canonical JSON reads back");

    assert_eq!(read.to_json(), json);
}

#[laravel::test]
async fn ac_schema_01_kitchen_registers_its_types_and_what_they_reach() {
    let description = describe(kitchen::configure).await;

    let content_types: Vec<&str> = description
        .content_types()
        .iter()
        .map(|def| def.handle.as_str())
        .collect();
    let blocks: Vec<&str> = description
        .blocks()
        .iter()
        .map(|def| def.handle.as_str())
        .collect();
    let groups: Vec<&str> = description
        .groups()
        .iter()
        .map(|def| def.handle.as_str())
        .collect();

    assert_eq!(content_types, ["kitchen", "person"]);
    assert_eq!(blocks, ["box", "note"]);
    assert_eq!(groups, ["meta", "row"]);
}

#[laravel::test]
async fn ac_schema_02_kitchen_fields_keep_their_declaration_order() {
    let description = describe(kitchen::configure).await;

    let fields: Vec<&str> = description
        .content_type("kitchen")
        .expect("kitchen")
        .fields
        .iter()
        .map(|field| field.handle.as_str())
        .collect();

    assert_eq!(
        fields,
        [
            "title",
            "notes",
            "minutes",
            "stars",
            "ratio",
            "flag",
            "starts_at",
            "day",
            "contact",
            "mode",
            "level",
            "tags",
            "owner",
            "friends",
            "any",
            "cover",
            "gallery",
            "cta",
            "link",
            "body",
            "blocks",
            "meta",
            "rows"
        ]
    );
}

#[laravel::test]
async fn ac_schema_08_a_recursive_block_is_described_once() {
    // Building returns: the app boots.
    let description = describe(recursive::configure).await;

    let blocks: Vec<&str> = description
        .blocks()
        .iter()
        .map(|def| def.handle.as_str())
        .collect();
    assert_eq!(blocks, ["note", "section"]);

    let children = description
        .block("section")
        .and_then(|section| section.field("children"))
        .expect("section.children");
    let FieldKind::Blocks { blocks, .. } = &children.kind else {
        panic!("section.children is {:?}", children.kind);
    };
    assert_eq!(blocks, &["section", "note"]);
}

#[laravel::test]
async fn ac_schema_09_registering_a_type_twice_is_a_no_op() {
    let app = TestApp::builder()
        .configure(|ox| {
            kitchen::configure(ox);
            ox.content_type::<kitchen::Person>();
        })
        .try_build()
        .await;
    let app = match app {
        Ok(app) => app,
        Err(failure) => panic!("the boot failed: {}", failure.message),
    };
    let description = app.resolve::<SchemaDescription>();

    let people = description
        .content_types()
        .iter()
        .filter(|def| def.handle == "person")
        .count();
    assert_eq!(people, 1);
    // Both registrations of `configure` were made: `Kitchen` once, `Person` twice.
    assert!(description.content_type("kitchen").is_some());
}

#[laravel::test]
async fn ac_schema_36_a_declared_title_field_replaces_the_implicit_one() {
    let description = describe(titled::configure).await;
    let book = description.content_type("book").expect("book");

    assert_eq!(book.title, "name");
    let fields: Vec<&str> = book
        .fields
        .iter()
        .map(|field| field.handle.as_str())
        .collect();
    assert_eq!(fields, ["name", "subtitle"]);
    assert!(book.fields.iter().all(|field| !field.implicit));

    // The other type of the schema: a text field named `title` is its title field.
    let audio_book = description.content_type("audio-book").expect("audio-book");
    assert_eq!(audio_book.title, "title");
    assert!(audio_book.fields.iter().all(|field| !field.implicit));
}

#[laravel::test]
async fn ac_schema_37_tabs_place_every_field() {
    let description = describe(kitchen::configure).await;
    let json = description.to_value();
    let kitchen = description.content_type("kitchen").expect("kitchen");
    let person = description.content_type("person").expect("person");

    let tabs: Vec<&str> = kitchen.tabs.iter().map(|tab| tab.handle.as_str()).collect();
    assert_eq!(tabs, ["main", "extra"]);
    assert_eq!(
        kitchen.field("title").and_then(|f| f.tab.as_deref()),
        Some("main")
    );
    assert_eq!(
        kitchen.field("body").and_then(|f| f.tab.as_deref()),
        Some("extra")
    );
    assert_eq!(content_type_field(&json, "kitchen", "title")["tab"], "main");
    assert_eq!(content_type_field(&json, "kitchen", "body")["tab"], "extra");

    assert!(person.tabs.is_empty());
    assert_eq!(
        by_handle(&json["content_types"], "person")["tabs"],
        json!([])
    );
    assert!(!person.fields.is_empty());
    for field in &person.fields {
        assert_eq!(field.tab, None, "person.{}", field.handle);
        assert_eq!(
            content_type_field(&json, "person", &field.handle)["tab"],
            Value::Null
        );
    }
}

#[laravel::test]
async fn ac_schema_39_the_canonical_json_is_byte_identical_across_apps() {
    let first = describe(kitchen::configure).await.to_json();
    let second = describe(kitchen::configure).await.to_json();

    assert_eq!(first, second);
    assert!(first.ends_with("}\n"), "{first}");
    assert!(!first.ends_with("\n\n"));

    let value: Value = serde_json::from_str(&first).expect("JSON");
    let members: Vec<&str> = value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect();
    // serde_json keeps the order it read (`preserve_order`), so this is the order in the text.
    assert_eq!(
        members,
        [
            "oxleaf_schema",
            "content_types",
            "blocks",
            "groups",
            "panels",
            "rich_text"
        ]
    );
    assert_eq!(value["oxleaf_schema"], 1);
    assert_eq!(handles(&value["content_types"]), ["kitchen", "person"]);
    assert_eq!(handles(&value["blocks"]), ["box", "note"]);
}

#[laravel::test]
async fn ac_schema_41_two_content_types_with_one_handle_stop_the_boot() {
    let failure = boot_failure(page_landing::configure).await;

    assert!(
        failure
            .schema_errors
            .contains(&SchemaError::DuplicateHandle {
                kind: "content-type",
                handle: "page".to_owned(),
            }),
        "{:?}",
        failure.schema_errors
    );
    assert!(failure.message.contains("oxleaf: "), "{}", failure.message);
}

#[laravel::test]
async fn ac_schema_42_two_blocks_with_one_handle_stop_the_boot() {
    let failure = boot_failure(note_memo::configure).await;

    assert!(
        failure
            .schema_errors
            .contains(&SchemaError::DuplicateHandle {
                kind: "block",
                handle: "note".to_owned(),
            }),
        "{:?}",
        failure.schema_errors
    );
    assert!(failure.message.contains("oxleaf: "), "{}", failure.message);
}

#[laravel::test]
async fn ac_schema_43_an_unregistered_child_stops_the_boot() {
    let failure = boot_failure(kitchen_shelf::configure).await;

    assert!(
        failure.schema_errors.contains(&SchemaError::UnknownChild {
            content_type: "kitchen".to_owned(),
            child: "shelf".to_owned(),
        }),
        "{:?}",
        failure.schema_errors
    );
    assert!(failure.message.contains("oxleaf: "), "{}", failure.message);
}

#[laravel::test]
async fn ac_schema_44_an_unregistered_relation_target_stops_the_boot() {
    let failure = boot_failure(|ox| {
        ox.content_type::<kitchen::Kitchen>();
        crate::schemas::main_group(ox);
    })
    .await;

    assert!(
        failure
            .schema_errors
            .contains(&SchemaError::UnknownRelationTarget {
                owner: "content-type.kitchen".to_owned(),
                field: "owner".to_owned(),
                target: "person".to_owned(),
            }),
        "{:?}",
        failure.schema_errors
    );
    assert!(failure.message.contains("oxleaf: "), "{}", failure.message);
}

#[laravel::test]
async fn ac_schema_48_the_json_has_the_fifteen_field_types_and_six_members() {
    let description = describe(kitchen::configure).await;
    let value: Value = serde_json::from_str(&description.to_json()).expect("JSON");

    // `Kitchen` holds every field type but `embed`, which `Media` holds.
    let media = describe(crate::schemas::media::configure).await;
    let media: Value = serde_json::from_str(&media.to_json()).expect("JSON");
    let mut types = BTreeSet::new();
    for json in [&value, &media] {
        for kind in ["content_types", "blocks", "groups"] {
            for owner in json[kind].as_array().expect("an array") {
                for field in owner["fields"].as_array().expect("an array") {
                    types.insert(field["type"].as_str().expect("a type").to_owned());
                }
            }
        }
    }
    let fifteen: BTreeSet<String> = [
        "text",
        "rich-text",
        "number",
        "boolean",
        "date-time",
        "email",
        "select",
        "multi-select",
        "relation",
        "asset",
        "link",
        "embed",
        "blocks",
        "struct",
        "list",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(types, fifteen);
    assert_eq!(
        FieldType::ALL
            .iter()
            .map(|field_type| field_type.wire().to_owned())
            .collect::<BTreeSet<_>>(),
        fifteen
    );

    let top = value.as_object().expect("an object");
    let members: BTreeSet<&str> = top.keys().map(String::as_str).collect();
    assert_eq!(
        members,
        BTreeSet::from([
            "oxleaf_schema",
            "content_types",
            "blocks",
            "groups",
            "panels",
            "rich_text"
        ])
    );
    for absent in [
        "globals",
        "singles",
        "sections",
        "folders",
        "datasources",
        "fields",
    ] {
        assert!(!top.contains_key(absent), "{absent}");
    }
}

#[laravel::test]
async fn ac_schema_49_a_twin_has_the_same_fields_as_content_type_and_block() {
    let description = describe(twin::configure).await;
    let value = description.to_value();

    let as_content_type = &by_handle(&value["content_types"], "teaser")["fields"];
    let as_block = &by_handle(&value["blocks"], "teaser")["fields"];

    assert_eq!(as_content_type, as_block);
    assert_eq!(handles(as_content_type), ["title", "link"]);
    // The content type `page` (the struct `TwinPage`) allows the teaser block.
    assert_eq!(
        content_type_field(&value, "page", "blocks")["options"]["blocks"],
        json!(["teaser"])
    );
}

#[laravel::test]
async fn ac_schema_54_width_and_help_are_in_the_description() {
    let description = describe(titled::configure).await;
    let value = description.to_value();

    let subtitle = content_type_field(&value, "book", "subtitle");
    assert_eq!(subtitle["width"], "half");
    assert_eq!(
        subtitle["help"],
        json!({ "en": "Shown on the cover.", "nl": "Staat op de omslag." })
    );

    let name = content_type_field(&value, "book", "name");
    assert_eq!(name["width"], "full");
    assert_eq!(name["help"], Value::Null);
}

#[laravel::test]
async fn ac_schema_55_options_defaults_and_bounds_are_in_the_description() {
    let description = describe(kitchen::configure).await;
    let value = description.to_value();

    let mode = content_type_field(&value, "kitchen", "mode");
    assert_eq!(
        mode["options"]["options"],
        json!([
            { "value": "fast", "label": { "en": "Fast" } },
            { "value": "slow", "label": { "en": "Slow" } }
        ])
    );
    assert_eq!(mode["options"]["nullable"], false);
    assert_eq!(mode["default"], "fast");

    let stars = content_type_field(&value, "kitchen", "stars");
    assert_eq!(stars["default"], 3);
    assert_eq!(
        stars["options"],
        json!({ "integer": true, "min": 1, "max": 5, "nullable": false })
    );
    // Written as integers, not as 1.0 and 5.0.
    assert!(stars["options"]["min"].is_u64() && stars["options"]["max"].is_u64());

    let any = content_type_field(&value, "kitchen", "any");
    assert_eq!(
        any["options"],
        json!({ "to": ["kitchen", "person"], "multiple": false, "min": null, "max": null })
    );
}

#[laravel::test]
async fn ac_schema_65_a_bare_struct_needs_no_other_derive() {
    let description = describe(bare::configure).await;

    let content_type = description.content_type("bare").expect("bare");
    let fields: Vec<&str> = content_type
        .fields
        .iter()
        .map(|field| field.handle.as_str())
        .collect();
    assert_eq!(fields, ["title"]);

    let document = json!({ "title": "x" });
    let value = bare::Bare::from_fields(document.as_object().expect("an object"));
    assert_eq!(value.title, "x");
}

#[laravel::test]
async fn ac_schema_51_site_c_in_small_boots_describes_and_writes_its_shape() {
    let mut builder = TestApp::builder().configure(shape::configure);
    for (variable, origin) in shape::SITE_ORIGINS {
        builder = builder.env(variable, origin);
    }
    let app = match builder.try_build().await {
        Ok(app) => app,
        Err(failure) => panic!("the boot failed: {}", failure.message),
    };
    let description = app.resolve::<SchemaDescription>();
    let value = description.to_value();

    // Blocks two deep below a content type's blocks field.
    let panels = by_handle(
        &by_handle(&value["blocks"], "accordion")["fields"],
        "panels",
    );
    assert_eq!(panels["type"], "blocks");
    assert_eq!(panels["options"]["blocks"], json!(["accordion-panel"]));
    let content = by_handle(
        &by_handle(&value["blocks"], "accordion-panel")["fields"],
        "content",
    );
    assert_eq!(content["type"], "blocks");
    assert_eq!(content["options"]["blocks"], json!(["note"]));

    // A table: a list of structs.
    let specs = content_type_field(&value, "product", "specs");
    assert_eq!(specs["type"], "list");
    assert_eq!(specs["options"]["group"], "spec-row");
    assert_eq!(
        handles(&by_handle(&value["groups"], "spec-row")["fields"]),
        ["label", "value", "unit"]
    );

    // A relation to a non-routable content type.
    let brand = content_type_field(&value, "product", "brand");
    assert_eq!(brand["type"], "relation");
    assert_eq!(brand["options"]["to"], json!(["brand"]));
    assert_eq!(
        by_handle(&value["content_types"], "brand")["routable"],
        false
    );

    // Both site groups, in declaration order, without panels yet.
    assert_eq!(
        value["panels"],
        json!([
            { "site_group": "brand-a", "sections": [] },
            { "site_group": "brand-b", "sections": [] }
        ])
    );

    // A product with one `specs` row and an accordion holding a panel holding a note.
    let specs = json!([
        { "_uid": ROW, "label": "Weight", "value": "2", "unit": "kg" }
    ]);
    let blocks = json!([
        { "_uid": ACCORDION, "_type": "accordion", "panels": [
            { "_uid": PANEL, "_type": "accordion-panel", "heading": "Details", "content": [
                { "_uid": NOTE, "_type": "note", "text": "Fits every drill." }
            ] }
        ] }
    ]);
    let input = json!({ "title": "Drill", "specs": specs, "blocks": blocks });
    let result = description.apply(
        "product",
        None,
        input.as_object().expect("an object"),
        &KnowsNothing,
    );

    let applied = match result {
        Ok(applied) => applied,
        Err(error) => panic!("expected Applied, got {error}"),
    };
    assert_eq!(applied.document["specs"], specs);
    assert_eq!(applied.document["blocks"], blocks);
    assert_eq!(applied.document["brand"], Value::Null);
    assert_eq!(applied.changed, ["title", "specs", "blocks"]);
}

/// Block and item identifiers of the product of AC-SCHEMA-51.
const ROW: &str = "d0000000-0000-4000-8000-000000000001";
const ACCORDION: &str = "d0000000-0000-4000-8000-000000000002";
const PANEL: &str = "d0000000-0000-4000-8000-000000000003";
const NOTE: &str = "d0000000-0000-4000-8000-000000000004";

/// A lookup that knows no leaf and no asset.
struct KnowsNothing;

impl RefLookup for KnowsNothing {
    fn leaf(&self, _id: LeafId) -> Option<LeafFacts> {
        None
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

#[laravel::test]
async fn the_description_reads_back_from_its_canonical_json() {
    let description = describe(kitchen::configure).await;
    let json = description.to_json();

    let read = SchemaDescription::from_json(&json).expect("the canonical JSON reads back");

    assert_eq!(read.to_json(), json);
    assert_eq!(&read, &*description);
}

#[test]
fn from_json_is_strict() {
    let empty = r#"{"oxleaf_schema":1,"content_types":[],"blocks":[],"groups":[],"panels":[],"rich_text":{"mark_order":["link","bold","italic","underline","strike","code"],"url_schemes":["http","https"]}}"#;
    assert!(SchemaDescription::from_json(empty).is_ok());

    let cases = [
        ("[".to_owned(), "not JSON"),
        (r#"{"oxleaf_schema":1}"#.to_owned(), "lacks the member"),
        (
            empty.replace("\"groups\":[]", "\"groups\":[],\"globals\":[]"),
            "unknown member `globals`",
        ),
        (
            empty.replace("\"oxleaf_schema\":1", "\"oxleaf_schema\":2"),
            "`oxleaf_schema` must be 1",
        ),
        (
            empty.replace("\"blocks\":[]", "\"blocks\":{}"),
            "must be an array",
        ),
    ];
    for (json, problem) in cases {
        match SchemaDescription::from_json(&json) {
            Err(SchemaError::InvalidJson(message)) => {
                assert!(message.contains(problem), "{json}: {message}");
            }
            other => panic!("{json}: {other:?}"),
        }
    }
}

#[laravel::test]
async fn an_app_boots_from_a_loaded_description() {
    let expected = describe(kitchen::configure).await.to_json();
    let json = expected.clone();

    // No content type is registered: the loaded description replaces them; the site groups stay.
    let description = describe_with(move |ox| {
        ox.load_description(&json);
        crate::schemas::main_group(ox);
    })
    .await;

    assert_eq!(description.to_json(), expected);
}

#[laravel::test]
async fn a_loaded_description_that_does_not_read_stops_the_boot() {
    let failure = TestApp::builder()
        .configure(|ox| {
            ox.load_description("{\"oxleaf_schema\": 1}");
            crate::schemas::main_group(ox);
        })
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        matches!(
            failure.schema_errors.as_slice(),
            [SchemaError::InvalidJson(_)]
        ),
        "{:?}",
        failure.schema_errors
    );
}

#[laravel::test]
async fn the_boot_error_lists_every_schema_error_on_its_own_line() {
    let failure = boot_failure(|ox| {
        ox.content_type::<kitchen_shelf::Kitchen>();
        ox.content_type::<page_landing::Page>();
        ox.content_type::<page_landing::LandingPage>();
        crate::schemas::main_group(ox);
    })
    .await;

    assert_eq!(
        failure.schema_errors.len(),
        2,
        "{:?}",
        failure.schema_errors
    );
    let message = failure.message;
    let start = message
        .find("oxleaf: the content model is invalid:")
        .unwrap_or_else(|| panic!("{message}"));
    let lines: Vec<&str> = message[start..].lines().collect();
    assert_eq!(lines.len(), 3, "{message}");
    assert!(lines[1].contains("content-type handle `page`"), "{message}");
    assert!(lines[2].contains("`shelf`"), "{message}");
}

#[laravel::test]
async fn kitchen_reads_and_writes_its_stored_shape() {
    use kitchen::{Kitchen, Mode};

    let empty = Kitchen::from_fields(&serde_json::Map::new());
    assert_eq!(empty.stars, 3);
    assert_eq!(empty.mode, Mode::Fast);
    assert_eq!(empty.title, "");
    assert!(empty.blocks.is_empty() && empty.rows.is_empty());
    assert_eq!(empty.meta.keywords, "");

    let stored = json!({
        "title": "Soup", "notes": "", "minutes": 20, "stars": 4, "ratio": 0.5, "flag": true,
        "starts_at": "2026-12-03T09:15:30Z", "day": "2026-02-28", "contact": "ada@oxleaf.test",
        "mode": "slow", "level": "high", "tags": ["red", "blue"],
        "owner": "11111111-1111-4111-8111-111111111111",
        "friends": ["11111111-1111-4111-8111-111111111111"],
        "any": "22222222-2222-4222-8222-222222222222",
        "cover": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1",
        "gallery": ["aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2"],
        "cta": { "type": "url", "url": "https://example.com", "new_tab": false, "text": null },
        "link": { "type": "page", "leaf": "22222222-2222-4222-8222-222222222222", "text": "Go" },
        "body": { "type": "doc", "content": [ { "type": "paragraph" } ] },
        "blocks": [
            { "_uid": "c0000000-0000-4000-8000-000000000001", "_type": "box", "items": [
                { "_uid": "c0000000-0000-4000-8000-000000000002", "_type": "note", "text": "hi",
                  "see": "22222222-2222-4222-8222-222222222222" }
            ] }
        ],
        "meta": { "keywords": "k", "score": 7 },
        "rows": [ { "_uid": "c0000000-0000-4000-8000-000000000003", "name": "r", "amount": null,
                    "doc": "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb" } ]
    });
    let stored = stored.as_object().expect("an object");

    let kitchen = Kitchen::from_fields(stored);
    assert_eq!(kitchen.mode, Mode::Slow);
    assert_eq!(kitchen.blocks.len(), 1);
    let kitchen::KBlock::Box(box_block) = &kitchen.blocks[0].value else {
        panic!("the first block is not a box");
    };
    let kitchen::InnerBlock::Note(note) = &box_block.items[0].value;
    assert_eq!(note.text, "hi");
    assert_eq!(
        note.see.map(|rel| rel.id().to_string()).as_deref(),
        Some("22222222-2222-4222-8222-222222222222")
    );

    // Writing the typed value gives back the stored document.
    assert_eq!(&kitchen.to_fields(), stored);
}

#[laravel::test]
async fn the_seo_group_is_declared_in_the_crate() {
    let description = describe(|ox| {
        ox.content_type::<seo_page::SeoPage>();
        crate::schemas::main_group(ox);
    })
    .await;
    let value = description.to_value();

    let seo = by_handle(&value["groups"], "seo");
    assert_eq!(seo["label"], json!({ "en": "SEO" }));
    assert_eq!(
        handles(&seo["fields"]),
        ["meta_title", "meta_description", "og_image", "no_index"]
    );
    assert_eq!(
        by_handle(&seo["fields"], "meta_title")["label"],
        json!({ "en": "Meta title" })
    );
    assert_eq!(
        by_handle(&seo["fields"], "og_image")["options"],
        json!({ "accept": ["image"], "multiple": false, "min": null, "max": null })
    );
    assert_eq!(
        by_handle(&seo["fields"], "no_index")["label"],
        json!({ "en": "Hide from search engines", "nl": "Verbergen voor zoekmachines" })
    );
    // An embedded struct without its own label takes the group's label.
    let field = content_type_field(&value, "seo-page", "seo");
    assert_eq!(field["label"], json!({ "en": "SEO" }));
    assert_eq!(
        field["default"],
        json!({ "meta_title": "", "meta_description": "", "og_image": null, "no_index": false })
    );
}

/// A content type that embeds the built-in `Seo` group.
mod seo_page {
    use oxleaf::prelude::*;

    #[derive(ContentType)]
    pub struct SeoPage {
        pub title: String,
        pub seo: Seo,
    }
}

/// Boots an app with a registration closure and returns its description.
async fn describe_with(
    configure: impl Fn(&mut Oxleaf) + Send + Sync + 'static,
) -> Arc<SchemaDescription> {
    let app = TestApp::builder().configure(configure).build().await;
    app.resolve::<SchemaDescription>()
}

#[laravel::test]
async fn allows_child_follows_routability_and_children() {
    use oxleaf::schema::ParentKind;

    let description = describe(kitchen::configure).await;

    assert!(description.allows_child(ParentKind::TreeRoot, "kitchen"));
    assert!(description.allows_child(ParentKind::DataRoot, "person"));
    assert!(description.allows_child(ParentKind::Leaf("kitchen"), "kitchen"));

    assert!(!description.allows_child(ParentKind::TreeRoot, "person"));
    assert!(!description.allows_child(ParentKind::DataRoot, "kitchen"));
    assert!(!description.allows_child(ParentKind::Leaf("person"), "kitchen"));
    assert!(!description.allows_child(ParentKind::Leaf("kitchen"), "person"));
    assert!(!description.allows_child(ParentKind::Leaf("kitchen"), "no-such-type"));
    assert!(!description.allows_child(ParentKind::TreeRoot, "no-such-type"));
}

#[laravel::test]
async fn the_environment_check_comes_before_the_schema_check() {
    let failure = TestApp::builder()
        .configure(page_landing::configure)
        .env("OXLEAF_TEST_NOW", "yesterday")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure.message.contains(
            "`OXLEAF_TEST_NOW` is set to `yesterday`, which is invalid: it isn't an RFC 3339 UTC time"
        ),
        "{}",
        failure.message
    );
    assert!(
        !failure.message.contains("content model"),
        "{}",
        failure.message
    );
    assert!(
        failure.schema_errors.is_empty(),
        "{:?}",
        failure.schema_errors
    );
}

/// The wire names of every action and the names of every read of an app's registries.
fn operation_names(app: &TestApp) -> Vec<String> {
    let actions = app.resolve::<oxleaf::action::ActionRegistry>();
    let reads = app.resolve::<oxleaf::action::ReadRegistry>();
    actions
        .all()
        .iter()
        .map(|entry| entry.meta.wire_name.to_owned())
        .chain(reads.all().iter().map(|entry| entry.meta.name.to_owned()))
        .collect()
}

#[laravel::test]
async fn ac_schema_46_no_operation_changes_the_schema() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let names = operation_names(&app);

    // The registries hold the actions and reads built so far, so the check cannot pass empty.
    assert!(names.iter().any(|name| name == "user_invite"), "{names:?}");
    assert!(
        names.iter().any(|name| name == "schema_describe"),
        "{names:?}"
    );
    let schema_writes: Vec<&String> = names
        .iter()
        .filter(|name| {
            ["schema_", "content_type_", "field_", "block_", "panel_"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .filter(|name| *name != "schema_describe")
        .collect();
    assert!(schema_writes.is_empty(), "{schema_writes:?}");
}

#[laravel::test]
async fn ac_schema_64_nothing_is_named_for_forms_or_spam() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<oxleaf::action::ActionRegistry>();
    let schema = app.resolve::<SchemaDescription>();

    let mut names = operation_names(&app);
    names.extend(actions.all().iter().map(|entry| entry.meta.name.to_owned()));
    names.extend(schema.content_types().iter().map(|def| def.handle.clone()));
    names.extend(schema.blocks().iter().map(|def| def.handle.clone()));
    names.extend(schema.groups().iter().map(|def| def.handle.clone()));

    assert!(names.iter().any(|name| name == "InviteUser"), "{names:?}");
    assert!(names.iter().any(|name| name == "article"), "{names:?}");
    let forms: Vec<&String> = names
        .iter()
        .filter(|name| {
            let name = name.to_lowercase();
            ["form", "submission", "captcha", "spam"]
                .iter()
                .any(|word| name.contains(word))
        })
        .collect();
    assert!(forms.is_empty(), "{forms:?}");
}

/// `user` saves `fields` on a leaf of the UX fixture on a site, at the version `user` reads.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn save_on(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    fields: Value,
) -> Result<Value, oxleaf::Error> {
    let leaf = oxleaf::testing::fixture_id(name).to_string();
    let version = app
        .as_user(user)
        .read_json("leaf_get", json!({ "leaf": leaf, "site": site }))
        .await
        .unwrap_or_else(|error| panic!("{user} reads {name}: {error}"))["version"]
        .clone();
    app.as_user(user)
        .dispatch_json(
            "leaf_update",
            json!({ "leaf": leaf, "site": site, "base_version": version, "fields": fields }),
        )
        .await
}

#[laravel::test]
async fn ac_schema_45_an_app_booted_from_the_description_alone_saves_and_validates() {
    let json = TestApp::fixture(Fixture::Ux)
        .await
        .resolve::<SchemaDescription>()
        .to_json();
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .configure(move |ox| {
            ox.load_description(&json);
            oxleaf::testing::ux::site_groups(ox);
            oxleaf::testing::ux::roles(ox);
        })
        .build()
        .await;

    save_on(
        &app,
        "eddie",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "summary": "From a description." }),
    )
    .await
    .expect("eddie saves the summary");
    let read = app
        .as_user("eddie")
        .read_json(
            "leaf_get",
            json!({
                "leaf": oxleaf::testing::fixture_id("leaf.helloOxleaf").to_string(),
                "site": "demo-en",
            }),
        )
        .await
        .expect("eddie reads the article");
    let refused = save_on(
        &app,
        "eddie",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "author_email": "not-an-email" }),
    )
    .await
    .expect_err("not an email");

    assert_eq!(read["fields"]["summary"], "From a description.", "{read:#}");
    assert_eq!(
        refused.kind,
        oxleaf::ErrorKind::ValidationFailed,
        "{refused}"
    );
    let problems = refused.to_json()["error"]["problems"].clone();
    assert!(
        problems
            .as_array()
            .expect("problems")
            .iter()
            .any(
                |problem| problem["path"] == "author_email" && problem["key"] == "validation.email"
            ),
        "{problems:#}"
    );
}

#[laravel::test]
async fn ac_schema_47_an_editor_extends_an_option_list_without_a_schema_change() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = app.resolve::<SchemaDescription>().to_json();

    let category = app
        .as_user("eddie")
        .dispatch_json(
            "leaf_create",
            json!({
                "site": "demo-en", "content_type": "category",
                "parent": oxleaf::testing::fixture_id("leaf.categories").to_string(),
                "slug": "design", "fields": { "title": "Design" },
            }),
        )
        .await
        .expect("eddie creates a category");
    let id = category["leaf"].clone();
    save_on(
        &app,
        "eddie",
        "leaf.releaseNotes",
        "demo-en",
        json!({ "category": id }),
    )
    .await
    .expect("eddie picks the new category");

    let read = app
        .as_user("eddie")
        .read_json(
            "leaf_get",
            json!({
                "leaf": oxleaf::testing::fixture_id("leaf.releaseNotes").to_string(),
                "site": "demo-en",
            }),
        )
        .await
        .expect("eddie reads the release notes");
    assert_eq!(read["fields"]["category"], id, "{read:#}");
    assert_eq!(app.resolve::<SchemaDescription>().to_json(), before);
}

/// Every field object of a description's JSON, with its owner: `page.local_note`, `block text.note`.
fn field_objects(description: &Value) -> Vec<(String, Value)> {
    let mut found = Vec::new();
    for (kind, owners) in [
        ("", &description["content_types"]),
        ("block ", &description["blocks"]),
        ("group ", &description["groups"]),
    ] {
        for owner in owners.as_array().expect("owners") {
            for field in owner["fields"].as_array().expect("fields") {
                found.push((
                    format!(
                        "{kind}{}.{}",
                        owner["handle"].as_str().expect("a handle"),
                        field["handle"].as_str().expect("a handle")
                    ),
                    field.clone(),
                ));
            }
        }
    }
    found
}

#[laravel::test]
async fn ac_schema_66_follows_is_false_exactly_where_it_is_declared_or_defaulted() {
    let description = describe(follow::configure).await;
    let opted_out = [
        "page.local_note",
        "page.own_blocks",
        "block text.note",
        "memo.title",
        "memo.text",
    ];

    let mut seen = Vec::new();
    for def in description.content_types() {
        for field in &def.fields {
            seen.push((format!("{}.{}", def.handle, field.handle), field.follows));
        }
    }
    for def in description.blocks() {
        for field in &def.fields {
            seen.push((
                format!("block {}.{}", def.handle, field.handle),
                field.follows,
            ));
        }
    }
    for def in description.groups() {
        for field in &def.fields {
            seen.push((
                format!("group {}.{}", def.handle, field.handle),
                field.follows,
            ));
        }
    }
    assert!(
        seen.iter()
            .any(|(name, follows)| name == "memo.pinned" && *follows)
    );
    for (name, follows) in &seen {
        assert_eq!(*follows, !opted_out.contains(&name.as_str()), "{name}");
    }

    let json: Value = serde_json::from_str(&description.to_json()).expect("JSON");
    let mut with_member = Vec::new();
    for (name, field) in field_objects(&json) {
        let keys: Vec<&String> = field.as_object().expect("a field object").keys().collect();
        if let Some(index) = keys.iter().position(|key| *key == "follows") {
            assert_eq!(field["follows"], false, "{name}");
            assert_eq!(keys[index - 1], "shared", "{name}: {keys:?}");
            with_member.push(name);
        }
    }
    with_member.sort();
    let mut expected: Vec<String> = opted_out.iter().map(|name| (*name).to_owned()).collect();
    expected.sort();
    assert_eq!(with_member, expected);

    let (ux, _) = ux().await;
    assert!(!ux.to_json().contains("\"follows\""));
}

#[laravel::test]
async fn ac_schema_68_a_field_object_without_follows_follows() {
    let description = describe(follow::configure).await;
    let json = description.to_json();

    let read = SchemaDescription::from_json(&json).expect("the canonical JSON reads back");
    assert_eq!(read.to_json(), json);

    let mut value: Value = serde_json::from_str(&json).expect("JSON");
    let page = value["content_types"]
        .as_array_mut()
        .expect("content types")
        .iter_mut()
        .find(|def| def["handle"] == "page")
        .expect("page");
    let local_note = page["fields"]
        .as_array_mut()
        .expect("fields")
        .iter_mut()
        .find(|field| field["handle"] == "local_note")
        .expect("local_note");
    local_note
        .as_object_mut()
        .expect("an object")
        .remove("follows")
        .expect("local_note has the member follows");
    let without = serde_json::to_string_pretty(&value).expect("JSON") + "\n";

    let read = SchemaDescription::from_json(&without).expect("it reads without the member");
    let field = read
        .content_type("page")
        .and_then(|def| def.field("local_note"))
        .expect("page.local_note");
    assert!(field.follows);
}

#[laravel::test]
async fn monospace_is_an_opt_in_editor_hint_and_round_trips() {
    #[derive(oxleaf::ContentType)]
    struct Snippet {
        pub title: String,
        #[field(multiline, monospace)]
        pub code: String,
        #[field(multiline)]
        pub description: String,
    }

    let schema = describe_with(|ox| {
        ox.content_type::<Snippet>();
        crate::schemas::main_group(ox);
    })
    .await;
    let value: Value = serde_json::from_str(&schema.to_json()).expect("schema");
    let code = content_type_field(&value, "snippet", "code");
    let plain = content_type_field(&value, "snippet", "description");
    assert_eq!(
        code["options"],
        json!({ "multiline": true, "max": null, "monospace": true })
    );
    assert_eq!(plain["options"], json!({ "multiline": true, "max": null }));
    let read = SchemaDescription::from_json(&schema.to_json()).expect("read type");
    assert_eq!(read.to_json(), schema.to_json());
    assert!(
        SchemaDescription::from_json(
            &schema
                .to_json()
                .replace("\"multiline\": true", "\"multiline\": false")
        )
        .is_err()
    );
}

#[laravel::test]
async fn ac_schema_76_a_table_says_so_in_its_options() {
    #[derive(oxleaf::FieldGroup)]
    struct Spec {
        #[field(required, max = 60)]
        pub label: String,
        pub amount: Option<f64>,
        pub since: Option<laravel::time::civil::Date>,
        pub contact: Option<oxleaf::schema::Email>,
        pub visible: bool,
    }
    #[derive(oxleaf::ContentType)]
    struct Product {
        pub title: String,
        #[field(table, max = 20)]
        pub specs: oxleaf::schema::List<Spec>,
        pub cards: oxleaf::schema::List<Spec>,
    }

    let schema = describe_with(|ox| {
        ox.content_type::<Product>();
        crate::schemas::main_group(ox);
    })
    .await;
    let json: Value = serde_json::from_str(&schema.to_json()).expect("JSON");

    assert_eq!(
        options_of(&json, "product", "specs"),
        json!({ "group": "spec", "min": null, "max": 20, "table": true })
    );
    assert_eq!(
        options_of(&json, "product", "cards"),
        json!({ "group": "spec", "min": null, "max": null })
    );
    let read = SchemaDescription::from_json(&schema.to_json()).expect("it reads back");
    assert_eq!(read.to_json(), schema.to_json());
    let refused = schema
        .to_json()
        .replacen("\"table\": true", "\"table\": false", 1);
    assert!(SchemaDescription::from_json(&refused).is_err());
}

/// The `options` of a field of a content type in the description's JSON form.
fn options_of(json: &Value, content_type: &str, field: &str) -> Value {
    json["content_types"]
        .as_array()
        .expect("content types")
        .iter()
        .find(|def| def["handle"] == content_type)
        .and_then(|def| def["fields"].as_array())
        .and_then(|fields| fields.iter().find(|def| def["handle"] == field))
        .unwrap_or_else(|| panic!("no field {content_type}.{field}"))["options"]
        .clone()
}

#[laravel::test]
async fn ac_schema_69_a_full_relation_says_so_in_its_options() {
    let description = describe(crate::schemas::faq::configure).await;
    let json: Value = serde_json::from_str(&description.to_json()).expect("JSON");

    assert_eq!(
        options_of(&json, "page", "faq"),
        json!({ "to": ["question"], "multiple": true, "min": null, "max": null, "full": true })
    );
    assert_eq!(
        options_of(&json, "page", "related"),
        json!({ "to": ["question"], "multiple": true, "min": null, "max": null })
    );
    let read = SchemaDescription::from_json(&description.to_json()).expect("it reads back");
    assert_eq!(read.to_json(), description.to_json());
    let refused = description
        .to_json()
        .replacen("\"full\": true", "\"full\": false", 1);
    assert!(SchemaDescription::from_json(&refused).is_err());
}

#[laravel::test]
async fn ac_schema_71_an_embed_field_is_described_with_empty_options() {
    let description = describe(crate::schemas::media::configure).await;
    let json: Value = serde_json::from_str(&description.to_json()).expect("JSON");

    let fields = json["content_types"][0]["fields"]
        .as_array()
        .expect("fields");
    let video = fields
        .iter()
        .find(|field| field["handle"] == "video")
        .expect("video");
    assert_eq!(video["type"], "embed");
    assert_eq!(video["options"], json!({}));
    assert_eq!(video["required"], true);
    assert_eq!(video["default"], Value::Null);
    let read = SchemaDescription::from_json(&description.to_json()).expect("it reads back");
    assert_eq!(read.to_json(), description.to_json());
}

#[laravel::test]
async fn ac_schema_73_labels_forwarded_by_declarative_macros_are_read_through() {
    let description = describe(forwarded::configure).await;
    let json = description.to_value();

    let teaser = by_handle(&json["blocks"], "teaser");
    assert_eq!(
        teaser["label"],
        json!({ "en": "Teaser", "nl": "Uitgelicht" })
    );
    assert_eq!(teaser["label_plural"]["en"], "Teaser blocks");
    assert_eq!(
        teaser["help"],
        json!({ "en": "One product in the spotlight." })
    );
    assert_eq!(
        block_field(&json, "teaser", "heading")["label"],
        json!({ "en": "Heading", "nl": "Uitgelicht" })
    );
    assert_eq!(
        by_handle(&json["content_types"], "card")["tabs"],
        json!([{ "handle": "main", "label": { "en": "Main", "nl": "Inhoud" } }])
    );
    assert_eq!(
        content_type_field(&json, "card", "blocks")["options"]["groups"],
        json!([{
            "handle": "product",
            "label": { "en": "Product", "nl": "Productblokken" },
            "blocks": ["teaser"],
        }])
    );
}
