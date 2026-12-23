//! RTEXT: rich text as stored.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.
//!
//! `apply(input)` means `apply("rich", None, input, the Rich lookup)`. `P(...)` is a paragraph with
//! the given children and `T("x")` a text node without marks.

use oxleaf::prelude::{AssetId, ContentType as _, LeafId};
use oxleaf::schema::{
    Applied, ApplyError, AssetFacts, FieldPath, Fields, LeafFacts, Problem, RefLookup, RefTarget,
    RefVia, Reference, SchemaDescription, rich_text_plain,
};
use oxleaf::storage::Variant;
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::schemas::describe;
use crate::schemas::kitchen::{A_DOC, A_IMAGE, A_IMAGE2, Kitchen, L_KITCHEN, L_PERSON, L_UNKNOWN};
use crate::schemas::media;
use crate::schemas::rich::{self, L_RICH, Rich, RichLookup};

/// The JSON object of a test, as a document.
fn doc(value: Value) -> Fields {
    match value {
        Value::Object(fields) => fields,
        other => panic!("not an object: {other}"),
    }
}

/// `apply(input)` on the field `rich`.
fn apply(description: &SchemaDescription, input: Value) -> Result<Applied, ApplyError> {
    description.apply("rich", None, &doc(input), &RichLookup)
}

/// The result of a write that must pass.
#[track_caller]
fn applied(result: Result<Applied, ApplyError>) -> Applied {
    match result {
        Ok(applied) => applied,
        Err(error) => panic!("expected Applied, got {error}"),
    }
}

/// The problems of a write that must be refused, as JSON.
#[track_caller]
fn refused(result: Result<Applied, ApplyError>) -> Vec<Value> {
    match result {
        Err(ApplyError::Invalid(problems)) => {
            assert!(!problems.is_empty(), "Invalid is never empty");
            as_json(&problems)
        }
        Err(ApplyError::Schema(error)) => panic!("expected Invalid, got {error}"),
        Ok(applied) => panic!(
            "expected Invalid, got Applied with {}",
            Value::Object(applied.document)
        ),
    }
}

fn as_json(problems: &[Problem]) -> Vec<Value> {
    problems
        .iter()
        .map(|problem| serde_json::to_value(problem).expect("serializable"))
        .collect()
}

/// A save-tier problem without arguments, as JSON.
fn save(path: &str, key: &str) -> Value {
    json!({ "path": path, "key": key, "args": {}, "tier": "save" })
}

/// The structural problem `validation.richText`, as JSON.
fn structure(path: &str, reason: &str, at: &str) -> Value {
    json!({
        "path": path,
        "key": "validation.richText",
        "args": { "reason": reason, "at": at },
        "tier": "save"
    })
}

/// The node types the field `basic` (the default profile) allows, as `unknown_node` names them.
const BASIC_NODES: &str =
    "paragraph, heading, bulletList, orderedList, listItem, blockquote, hardBreak, text";

/// The node types the field `full` allows, as `unknown_node` names them.
const FULL_NODES: &str = "paragraph, heading, bulletList, orderedList, listItem, blockquote, codeBlock, horizontalRule, image, hardBreak, text";

/// The marks the field `basic` allows, as `unknown_mark` names them.
const BASIC_MARKS: &str = "link, bold, italic";

/// The problem of an unknown node or mark at `at` of the field `path`, naming what it allows.
fn unknown_type(path: &str, reason: &str, at: &str, allowed: &str) -> Value {
    json!({
        "path": path,
        "key": "validation.richText",
        "args": { "reason": reason, "at": at, "allowed": allowed },
        "tier": "save"
    })
}

/// A `doc` with these children.
fn rich(children: Vec<Value>) -> Value {
    json!({ "type": "doc", "content": children })
}

/// `P(...)`.
fn p(children: Vec<Value>) -> Value {
    json!({ "type": "paragraph", "content": children })
}

/// `T("x")`.
fn t(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

/// A text node with marks.
fn marked(text: &str, marks: Value) -> Value {
    json!({ "type": "text", "text": text, "marks": marks })
}

/// A `link` mark with these attributes.
fn link(attrs: Value) -> Value {
    json!({ "type": "link", "attrs": attrs })
}

/// A doc with `P` holding a text node "a" with one `link` mark of these attributes.
fn linked(attrs: Value) -> Value {
    rich(vec![p(vec![marked("a", json!([link(attrs)]))])])
}

/// The empty document: a doc with one empty paragraph.
fn empty() -> Value {
    json!({ "type": "doc", "content": [ { "type": "paragraph" } ] })
}

/// A field of the Rich test schema with an input value.
fn input(field: &str, value: Value) -> Value {
    json!({ field: value })
}

/// The JSON Pointer `/content/0` repeated `depth` times.
fn first_child_at(depth: usize) -> String {
    "/content/0".repeat(depth)
}

/// `n` nested `blockquote` nodes around `P(T("a"))`, in a doc.
fn quotes(n: usize) -> Value {
    let mut node = p(vec![t("a")]);
    for _ in 0..n {
        node = json!({ "type": "blockquote", "content": [node] });
    }
    rich(vec![node])
}

/// The options of a field of `rich` in the canonical JSON of the description.
fn options(description: &Value, field: &str) -> Value {
    let rich = description["content_types"]
        .as_array()
        .expect("content types")
        .iter()
        .find(|def| def["handle"] == "rich")
        .expect("rich is described");
    rich["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .find(|def| def["handle"] == field)
        .unwrap_or_else(|| panic!("rich has no field {field}"))["options"]
        .clone()
}

fn leaf(id: &str) -> RefTarget {
    RefTarget::Leaf(id.parse::<LeafId>().expect("a UUID"))
}

fn asset(id: &str) -> RefTarget {
    RefTarget::Asset(id.parse::<AssetId>().expect("a UUID"))
}

fn reference(field: &str, target: RefTarget, via: RefVia) -> Reference {
    Reference {
        field: FieldPath::from(field),
        schema_path: field.to_owned(),
        target,
        via,
    }
}

/// The `basic` of the stored document `S` of AC-RTEXT-19: content that the profile of `basic`
/// does not allow (a level-5 heading, a table, `underline`, an image, a code block).
fn unsanitized_basic() -> Value {
    json!({ "type": "doc", "content": [
        { "type": "heading", "attrs": { "level": 5 }, "content": [t("H")] },
        { "type": "table", "content": [
            { "type": "tableRow", "content": [
                { "type": "tableCell", "content": [p(vec![t("cell")])] }
            ] }
        ] },
        { "type": "paragraph", "attrs": { "textAlign": "left" }, "content": [
            marked("u", json!([ { "type": "underline" }, { "type": "bold" } ]))
        ] },
        { "type": "image", "attrs": { "asset": A_IMAGE } },
        { "type": "codeBlock", "content": [t("x = 1")] }
    ] })
}

/// The `basic` of AC-RTEXT-19 sanitized for its profile.
fn sanitized_basic() -> Value {
    json!({ "type": "doc", "content": [
        { "type": "heading", "attrs": { "level": 3 }, "content": [t("H")] },
        p(vec![t("cell")]),
        { "type": "paragraph", "content": [marked("u", json!([ { "type": "bold" } ]))] },
        p(vec![t("x = 1")])
    ] })
}

/// The stored document `S` of AC-RTEXT-19.
fn stored_s() -> Fields {
    doc(json!({ "basic": unsanitized_basic() }))
}

/// The publish-tier problem `validation.required` at `must`, as JSON.
fn must_is_required() -> Value {
    json!({ "path": "must", "key": "validation.required", "args": {}, "tier": "publish" })
}

/// The input of AC-RTEXT-03: a text node "x" with the marks `bold`, `link`, `italic`, `bold`.
fn unsorted_marks() -> Value {
    input(
        "basic",
        rich(vec![p(vec![marked(
            "x",
            json!([
                { "type": "bold" },
                { "type": "link", "attrs": { "type": "url", "url": "https://example.com" } },
                { "type": "italic" },
                { "type": "bold" }
            ]),
        )])]),
    )
}

#[laravel::test]
async fn ac_rtext_01_the_description_carries_each_profile_and_the_catalogue() {
    let description = describe(rich::configure).await;

    let value = description.to_value();

    // Compared as text, so the order of the members is checked too.
    assert_eq!(
        serde_json::to_string(&options(&value, "basic")).expect("JSON"),
        r#"{"nodes":["heading","bulletList","orderedList","listItem","blockquote","hardBreak"],"marks":["link","bold","italic"],"heading_levels":[2,3],"link_types":["page","url","email","phone","asset"]}"#
    );
    let full = options(&value, "full");
    assert_eq!(
        full["nodes"],
        json!([
            "heading",
            "bulletList",
            "orderedList",
            "listItem",
            "blockquote",
            "codeBlock",
            "horizontalRule",
            "image",
            "hardBreak"
        ])
    );
    assert_eq!(
        full["marks"],
        json!(["link", "bold", "italic", "underline", "strike", "code"])
    );
    assert_eq!(full["heading_levels"], json!([1, 2, 3, 4, 5, 6]));
    assert_eq!(
        serde_json::to_string(&options(&value, "bare")).expect("JSON"),
        r#"{"nodes":[],"marks":[],"heading_levels":[],"link_types":[]}"#
    );
    assert_eq!(
        value["rich_text"]["mark_order"],
        json!(["link", "bold", "italic", "underline", "strike", "code"])
    );
    assert_eq!(value["rich_text"]["url_schemes"], json!(["http", "https"]));
}

#[laravel::test]
async fn ac_rtext_02_null_and_a_doc_without_content_store_the_empty_document() {
    let description = describe(rich::configure).await;

    for value in [json!(null), json!({ "type": "doc" })] {
        let applied = applied(apply(&description, input("basic", value.clone())));

        assert_eq!(applied.document["basic"], empty(), "{value}");
    }
}

#[laravel::test]
async fn ac_rtext_03_a_mark_set_is_sorted_by_the_mark_order_without_duplicates() {
    let description = describe(rich::configure).await;

    let applied = applied(apply(&description, unsorted_marks()));

    let text = &applied.document["basic"]["content"][0]["content"][0];
    assert_eq!(
        text["marks"],
        json!([
            { "type": "link", "attrs": { "type": "url", "url": "https://example.com", "new_tab": false } },
            { "type": "bold" },
            { "type": "italic" }
        ])
    );
    assert_eq!(text["text"], "x");
}

#[laravel::test]
async fn ac_rtext_04_empty_text_nodes_are_dropped_and_equal_neighbours_merged() {
    let description = describe(rich::configure).await;
    let bold = || json!([ { "type": "bold" } ]);

    let applied = applied(apply(
        &description,
        input(
            "basic",
            rich(vec![p(vec![
                t("a"),
                t(""),
                t("b"),
                marked("c", bold()),
                marked("d", bold()),
            ])]),
        ),
    ));

    assert_eq!(
        applied.document["basic"]["content"][0]["content"],
        json!([t("ab"), marked("cd", bold())])
    );
}

#[laravel::test]
async fn ac_rtext_05_attrs_hold_exactly_the_attributes_of_the_node_type() {
    let description = describe(rich::configure).await;

    let applied = applied(apply(
        &description,
        input(
            "basic",
            json!({ "type": "doc", "content": [
                { "type": "paragraph", "attrs": { "textAlign": "left" }, "content": [t("a")] },
                { "type": "orderedList", "attrs": { "type": null }, "content": [
                    { "type": "listItem", "content": [p(vec![t("b")])] }
                ] }
            ] }),
        ),
    ));

    let content = &applied.document["basic"]["content"];
    let paragraph = content[0].as_object().expect("a paragraph");
    assert!(!paragraph.contains_key("attrs"), "{}", content[0]);
    assert_eq!(content[1]["attrs"], json!({ "start": 1 }));
}

#[laravel::test]
async fn ac_rtext_06_a_site_defined_node_or_a_table_is_an_unknown_node() {
    let description = describe(rich::configure).await;

    for node in [
        json!({ "type": "callout", "content": [p(vec![t("a")])] }),
        json!({ "type": "table" }),
    ] {
        let problems = refused(apply(
            &description,
            input("full", rich(vec![node.clone(), p(vec![t("b")])])),
        ));

        assert_eq!(
            problems,
            [unknown_type(
                "full",
                "unknown_node",
                "/content/0",
                FULL_NODES
            )],
            "{node}"
        );
    }
}

#[laravel::test]
async fn ac_rtext_07_a_node_the_profile_does_not_allow_is_refused() {
    let description = describe(rich::configure).await;

    let problems = refused(apply(
        &description,
        input(
            "basic",
            rich(vec![
                p(vec![t("a")]),
                json!({ "type": "image", "attrs": { "asset": A_IMAGE } }),
            ]),
        ),
    ));

    assert_eq!(
        problems,
        [structure("basic", "node_not_allowed", "/content/1")]
    );
}

#[laravel::test]
async fn ac_rtext_08_a_heading_level_outside_the_profile_is_an_invalid_attribute() {
    let description = describe(rich::configure).await;
    let heading = |level: u8| {
        input(
            "basic",
            rich(vec![
                json!({ "type": "heading", "attrs": { "level": level }, "content": [t("a")] }),
            ]),
        )
    };

    let problems = refused(apply(&description, heading(4)));
    let applied = applied(apply(&description, heading(3)));

    assert_eq!(problems, [structure("basic", "invalid_attr", "/content/0")]);
    assert_eq!(
        applied.document["basic"]["content"][0]["attrs"],
        json!({ "level": 3 })
    );
}

#[laravel::test]
async fn ac_rtext_09_a_mark_the_profile_does_not_allow_or_does_not_know_is_refused() {
    let description = describe(rich::configure).await;
    let with_mark = |mark: &str| {
        input(
            "basic",
            rich(vec![p(vec![marked("a", json!([ { "type": mark } ]))])]),
        )
    };

    let not_allowed = refused(apply(&description, with_mark("underline")));
    let unknown = refused(apply(&description, with_mark("highlight")));

    assert_eq!(
        not_allowed,
        [structure(
            "basic",
            "mark_not_allowed",
            "/content/0/content/0"
        )]
    );
    assert_eq!(
        unknown,
        [unknown_type(
            "basic",
            "unknown_mark",
            "/content/0/content/0",
            BASIC_MARKS
        )]
    );
}

#[laravel::test]
async fn ac_rtext_10_content_that_does_not_match_its_expression_is_invalid_content() {
    let description = describe(rich::configure).await;

    let text_in_doc = refused(apply(&description, input("basic", rich(vec![t("a")]))));
    let quote_first_in_item = refused(apply(
        &description,
        input(
            "basic",
            rich(vec![json!({ "type": "bulletList", "content": [
                { "type": "listItem", "content": [
                    { "type": "blockquote", "content": [p(vec![t("a")])] }
                ] }
            ] })]),
        ),
    ));

    assert_eq!(
        text_in_doc,
        [structure("basic", "invalid_content", "/content/0")]
    );
    assert_eq!(
        quote_first_in_item,
        [structure(
            "basic",
            "invalid_content",
            "/content/0/content/0/content/0"
        )]
    );
}

#[laravel::test]
async fn ac_rtext_11_code_with_another_mark_or_a_mark_in_a_code_block_is_invalid_marks() {
    let description = describe(rich::configure).await;

    let code_and_bold = refused(apply(
        &description,
        input(
            "full",
            rich(vec![p(vec![marked(
                "a",
                json!([ { "type": "code" }, { "type": "bold" } ]),
            )])]),
        ),
    ));
    let bold_in_code_block = refused(apply(
        &description,
        input(
            "full",
            rich(vec![json!({ "type": "codeBlock", "content": [
                marked("a", json!([ { "type": "bold" } ]))
            ] })]),
        ),
    ));

    for problems in [code_and_bold, bold_in_code_block] {
        assert_eq!(
            problems,
            [structure("full", "invalid_marks", "/content/0/content/0")]
        );
    }
}

#[laravel::test]
async fn ac_rtext_12_a_url_link_mark_needs_an_http_or_https_url() {
    let description = describe(rich::configure).await;

    for url in ["javascript:alert(1)", "data:text/html,x", "//example.com"] {
        let problems = refused(apply(
            &description,
            input("basic", linked(json!({ "type": "url", "url": url }))),
        ));

        assert_eq!(problems, [save("basic", "validation.url")], "{url}");
    }
}

#[laravel::test]
async fn ac_rtext_13_a_page_link_mark_is_normalized_and_is_a_reference() {
    let description = describe(rich::configure).await;

    let result = applied(apply(
        &description,
        input(
            "basic",
            linked(json!({
                "type": "page", "leaf": L_RICH.to_uppercase(), "href": "/x", "text": "t"
            })),
        ),
    ));
    let references = description
        .references("rich", &result.document)
        .expect("rich is known");

    assert_eq!(
        result.document["basic"]["content"][0]["content"][0]["marks"],
        json!([ { "type": "link", "attrs": { "type": "page", "leaf": L_RICH } } ])
    );
    assert_eq!(
        references,
        [reference("basic", leaf(L_RICH), RefVia::RichTextLink)]
    );

    // `L_RICH` has no letters, so its upper case is itself: a lettered identifier shows that the
    // leaf is stored in lowercase.
    let lettered = "9B2C7C1E-5A0D-4A53-8F0E-2F3F1C6F7A10";
    let applied = applied(apply(
        &description,
        input("basic", linked(json!({ "type": "page", "leaf": lettered }))),
    ));
    assert_eq!(
        applied.document["basic"]["content"][0]["content"][0]["marks"][0]["attrs"],
        json!({ "type": "page", "leaf": lettered.to_lowercase() })
    );
}

#[laravel::test]
async fn ac_rtext_14_a_page_link_mark_to_a_non_routable_leaf_is_refused() {
    let description = describe(rich::configure).await;

    let person = refused(apply(
        &description,
        input("basic", linked(json!({ "type": "page", "leaf": L_PERSON }))),
    ));
    let unknown = apply(
        &description,
        input(
            "basic",
            linked(json!({ "type": "page", "leaf": L_UNKNOWN })),
        ),
    );

    assert_eq!(person, [save("basic", "validation.targetType")]);
    applied(unknown);
}

#[laravel::test]
async fn ac_rtext_15_a_link_mark_of_a_type_outside_link_types_is_refused() {
    let description = describe(rich::configure).await;

    let problems = refused(apply(
        &description,
        input(
            "mail_only",
            linked(json!({ "type": "url", "url": "https://example.com" })),
        ),
    ));

    assert_eq!(problems, [save("mail_only", "validation.linkType")]);
}

#[laravel::test]
async fn ac_rtext_16_an_image_node_needs_an_image_asset_and_is_a_reference() {
    let description = describe(rich::configure).await;
    let with_image = |image: Value| input("full", rich(vec![p(vec![t("a")]), image]));

    let applied = applied(apply(
        &description,
        with_image(json!({ "type": "image", "attrs": { "asset": A_IMAGE } })),
    ));
    let references = description
        .references("rich", &applied.document)
        .expect("rich is known");
    let document = refused(apply(
        &description,
        with_image(json!({ "type": "image", "attrs": { "asset": A_DOC } })),
    ));
    let without_attrs = refused(apply(&description, with_image(json!({ "type": "image" }))));

    assert_eq!(
        references,
        [reference("full", asset(A_IMAGE), RefVia::RichTextImage)]
    );
    assert_eq!(document, [save("full", "validation.assetType")]);
    assert_eq!(
        without_attrs,
        [structure("full", "invalid_attr", "/content/1")]
    );
}

#[laravel::test]
async fn ac_rtext_17_whitespace_is_stored_as_typed_and_only_line_endings_change() {
    let description = describe(rich::configure).await;

    let applied = applied(apply(
        &description,
        input("basic", rich(vec![p(vec![t("  a  b \r\nc ")])])),
    ));

    assert_eq!(
        applied.document["basic"]["content"][0]["content"][0]["text"],
        "  a  b \nc "
    );
}

#[laravel::test]
async fn ac_rtext_18_a_node_more_than_32_levels_below_doc_is_too_deep() {
    let description = describe(rich::configure).await;

    // 30 quotes: the paragraph is at level 31 and its text node at level 32.
    let level_32 = apply(&description, input("basic", quotes(30)));
    // 31 quotes: the text node is at level 33.
    let level_33 = refused(apply(&description, input("basic", quotes(31))));

    applied(level_32);
    assert_eq!(
        level_33,
        [structure("basic", "too_deep", &first_child_at(33))]
    );
}

#[laravel::test]
async fn ac_rtext_19_read_sanitizes_rich_text_for_the_current_profile() {
    let description = describe(rich::configure).await;

    let read = description
        .read("rich", &stored_s())
        .expect("rich is known");

    // Exactly these children: the heading at the nearest allowed level, the table's paragraph,
    // the paragraph without `attrs` and with only `bold`, the code block as a paragraph; the
    // image is gone.
    assert_eq!(read["basic"], sanitized_basic());
}

#[laravel::test]
async fn ac_rtext_20_stored_rich_text_stays_until_the_field_is_next_written() {
    let description = describe(rich::configure).await;
    let s = stored_s();

    let first =
        applied(description.apply("rich", Some(&s), &doc(json!({ "title": "T" })), &RichLookup));
    let read = description.read("rich", &s).expect("rich is known");
    let second = applied(description.apply(
        "rich",
        Some(&first.document),
        &doc(input("basic", read["basic"].clone())),
        &RichLookup,
    ));

    assert_eq!(first.document["basic"], s["basic"]);
    assert_eq!(first.document["basic"]["content"][1]["type"], "table");
    assert_eq!(second.document["basic"], sanitized_basic());
}

#[laravel::test]
async fn ac_rtext_21_required_rich_text_without_text_or_image_is_a_publish_problem() {
    let description = describe(rich::configure).await;
    let blank = description.blank("rich").expect("rich is known");
    let with_must = |value: Value| {
        let mut document = blank.clone();
        document.insert("must".to_owned(), value);
        document
    };
    let publish = |document: &Fields| {
        as_json(
            &description
                .publish_problems("rich", document)
                .expect("rich is known"),
        )
    };

    let of_blank = publish(&blank);
    let of_blank_text = publish(&with_must(rich(vec![p(vec![
        t("  "),
        json!({ "type": "hardBreak" }),
    ])])));
    let of_text = publish(&with_must(rich(vec![p(vec![t("a")])])));

    assert!(of_blank.contains(&must_is_required()), "{of_blank:?}");
    assert!(
        of_blank_text.contains(&must_is_required()),
        "{of_blank_text:?}"
    );
    assert!(
        of_text.iter().all(|problem| problem["path"] != "must"),
        "{of_text:?}"
    );
}

#[test]
fn ac_rtext_22_plain_text_joins_text_blocks_and_hard_breaks_with_line_feeds() {
    let stored = doc(json!({ "full": rich(vec![
        json!({ "type": "heading", "attrs": { "level": 2 }, "content": [t("Title")] }),
        p(vec![t("a"), json!({ "type": "hardBreak" }), t("b")]),
        json!({ "type": "image", "attrs": { "asset": A_IMAGE } }),
        json!({ "type": "bulletList", "content": [
            { "type": "listItem", "content": [p(vec![t("x")])] },
            { "type": "listItem", "content": [p(vec![t("y")])] }
        ] }),
    ]) }));

    let full = Rich::from_fields(&stored).full;

    assert_eq!(full.plain_text(), "Title\na\nb\nx\ny");
    assert!(!full.is_empty());
}

#[laravel::test]
async fn ac_rtext_23_applying_the_stored_value_again_changes_nothing() {
    let description = describe(rich::configure).await;
    let first = applied(apply(&description, unsorted_marks()));

    let again = applied(description.apply(
        "rich",
        Some(&first.document),
        &doc(input("basic", first.document["basic"].clone())),
        &RichLookup,
    ));

    assert_eq!(again.document, first.document);
    assert!(again.changed.is_empty(), "{:?}", again.changed);
}

#[laravel::test]
async fn ac_rtext_24_a_link_mark_without_a_link_object_is_an_invalid_attribute() {
    let description = describe(rich::configure).await;

    let problems = refused(apply(
        &description,
        input(
            "basic",
            linked(json!({ "href": "https://example.com", "target": "_blank" })),
        ),
    ));

    assert_eq!(
        problems,
        [structure("basic", "invalid_attr", "/content/0/content/0")]
    );
}

#[laravel::test]
async fn ac_rtext_25_html_and_a_root_that_is_not_a_doc_are_refused() {
    let description = describe(rich::configure).await;

    let html = refused(apply(&description, input("basic", json!("<p>Hello</p>"))));
    let paragraph = refused(apply(
        &description,
        input("basic", json!({ "type": "paragraph" })),
    ));

    assert_eq!(html, [save("basic", "validation.type")]);
    assert_eq!(paragraph, [structure("basic", "not_a_document", "")]);
}

#[laravel::test]
async fn ac_rtext_26_marks_on_a_node_that_is_not_text_are_dropped() {
    let description = describe(rich::configure).await;

    let applied = applied(apply(
        &description,
        input(
            "basic",
            rich(vec![p(vec![
                t("a"),
                json!({ "type": "hardBreak", "marks": [ { "type": "bold" } ] }),
                t("b"),
            ])]),
        ),
    ));

    let hard_break = applied.document["basic"]["content"][0]["content"][1]
        .as_object()
        .expect("a node");
    assert_eq!(hard_break.get("type"), Some(&json!("hardBreak")));
    assert!(!hard_break.contains_key("marks"), "{hard_break:?}");
}

/// A document with the hard break, the image and the list of AC-RTEXT-22.
fn mixed() -> Value {
    json!({ "type": "doc", "content": [
        { "type": "heading", "attrs": { "level": 2 }, "content": [ { "type": "text", "text": "Title" } ] },
        { "type": "paragraph", "content": [
            { "type": "text", "text": "a" }, { "type": "hardBreak" }, { "type": "text", "text": "b" }
        ] },
        { "type": "image", "attrs": { "asset": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1" } },
        { "type": "bulletList", "content": [
            { "type": "listItem", "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": "x" } ] } ] },
            { "type": "listItem", "content": [ { "type": "paragraph", "content": [ { "type": "text", "text": "y" } ] } ] }
        ] },
        { "type": "paragraph" },
        { "type": "paragraph", "content": [ { "type": "hardBreak" } ] },
        { "type": "codeBlock", "content": [ { "type": "text", "text": "x = 1" } ] }
    ] })
}

#[test]
fn rich_text_plain_is_the_plain_text_of_section_7_7() {
    // One `\n` per hard break and between text blocks; text blocks without text add nothing.
    assert_eq!(rich_text_plain(&mixed()), "Title\na\nb\nx\ny\nx = 1");
    assert_eq!(
        rich_text_plain(&json!({ "type": "doc", "content": [ { "type": "paragraph" } ] })),
        ""
    );
    assert_eq!(rich_text_plain(&json!("<p>Hello</p>")), "");
    assert_eq!(rich_text_plain(&json!(null)), "");
}

#[test]
fn rich_text_plain_and_plain_text_agree() {
    let mut stored = Fields::new();
    stored.insert("body".to_owned(), mixed());

    // `body` has the default profile: the typed read drops the image and turns the code block into
    // a paragraph, which leaves the plain text as it is.
    let body = Kitchen::from_fields(&stored).body;

    assert_eq!(body.plain_text(), rich_text_plain(&mixed()));
    assert_eq!(body.plain_text(), rich_text_plain(body.as_value()));
    assert!(!body.is_empty());
}

/// The problem of one rich text input value, or `None` when it is applied.
fn first_problem(description: &SchemaDescription, field: &str, value: Value) -> Option<Value> {
    match apply(description, input(field, value)) {
        Ok(_) => None,
        Err(ApplyError::Invalid(problems)) => {
            let problems = as_json(&problems);
            assert_eq!(problems.len(), 1, "one problem per value: {problems:?}");
            problems.into_iter().next()
        }
        Err(ApplyError::Schema(error)) => panic!("{error}"),
    }
}

#[laravel::test]
async fn a_rich_text_value_gets_one_problem_and_the_other_fields_are_still_checked() {
    let description = describe(rich::configure).await;

    let problems = refused(apply(
        &description,
        json!({
            "title": 5,
            "basic": rich(vec![json!({ "type": "callout" }), p(vec![t("a\u{0}")]), t("x")]),
            "full": linked(json!({ "type": "url", "url": "javascript:alert(1)" })),
            "mail_only": "<p>Hi</p>",
        }),
    ));

    assert_eq!(
        problems,
        [
            save("title", "validation.type"),
            unknown_type("basic", "unknown_node", "/content/0", BASIC_NODES),
            save("full", "validation.url"),
            save("mail_only", "validation.type"),
        ]
    );
}

#[laravel::test]
async fn the_walk_reports_the_first_problem_in_the_order_of_plan_d7() {
    let description = describe(rich::configure).await;
    let basic = |value: Value| first_problem(&description, "basic", value);

    // An earlier sibling before a later one.
    assert_eq!(
        basic(rich(vec![
            p(vec![marked("a", json!([ { "type": "underline" } ]))]),
            json!({ "type": "callout" }),
        ])),
        Some(structure(
            "basic",
            "mark_not_allowed",
            "/content/0/content/0"
        ))
    );
    // A node's own attributes before its children.
    assert_eq!(
        basic(rich(vec![json!({
            "type": "heading", "attrs": { "level": 9 }, "content": [ { "type": "callout" } ]
        })])),
        Some(structure("basic", "invalid_attr", "/content/0"))
    );
    // A child's own problem before its parent's content expression.
    assert_eq!(
        basic(rich(vec![
            p(vec![marked("a", json!([ { "type": "highlight" } ]))]),
            t("x"),
        ])),
        Some(unknown_type(
            "basic",
            "unknown_mark",
            "/content/0/content/0",
            BASIC_MARKS
        ))
    );
    // The parent's content expression when its children are fine.
    assert_eq!(
        basic(rich(vec![p(vec![p(vec![t("a")])])])),
        Some(structure(
            "basic",
            "invalid_content",
            "/content/0/content/0"
        ))
    );
    // A text node's marks before its text.
    assert_eq!(
        basic(rich(vec![p(vec![marked(
            "a\u{7}",
            json!([ { "type": "strike" } ])
        )])])),
        Some(structure(
            "basic",
            "mark_not_allowed",
            "/content/0/content/0"
        ))
    );
    // Its text before the depth limit and the lookups.
    assert_eq!(
        basic(rich(vec![p(vec![marked(
            "a\u{0}",
            json!([link(json!({ "type": "page", "leaf": L_PERSON }))])
        )])])),
        Some(save("basic", "validation.controlCharacter"))
    );
    // The link object before its type, its type before its target.
    assert_eq!(
        basic(linked(json!({ "type": "url" }))),
        Some(structure("basic", "invalid_attr", "/content/0/content/0"))
    );
    assert_eq!(
        first_problem(
            &description,
            "mail_only",
            linked(json!({ "type": "url", "url": "javascript:alert(1)" }))
        ),
        Some(save("mail_only", "validation.linkType"))
    );
    // A node's own rules before the depth limit: the text node at level 33 has an unknown mark.
    let mut deep = rich(vec![p(vec![marked(
        "a",
        json!([ { "type": "highlight" } ]),
    )])]);
    for _ in 0..31 {
        let inner = deep["content"][0].clone();
        deep = rich(vec![json!({ "type": "blockquote", "content": [inner] })]);
    }
    assert_eq!(
        basic(deep),
        Some(unknown_type(
            "basic",
            "unknown_mark",
            &first_child_at(33),
            BASIC_MARKS
        ))
    );
}

#[laravel::test]
async fn node_attributes_follow_the_table_of_7_3() {
    let description = describe(rich::configure).await;
    let ordered = |attrs: Value| {
        rich(vec![
            json!({ "type": "orderedList", "attrs": attrs, "content": [
            { "type": "listItem", "content": [p(vec![t("a")])] }
        ] }),
        ])
    };
    let code = |attrs: Value| {
        rich(vec![
            json!({ "type": "codeBlock", "attrs": attrs, "content": [t("x = 1")] }),
        ])
    };
    let invalid = Some(structure("basic", "invalid_attr", "/content/0"));
    let invalid_full = Some(structure("full", "invalid_attr", "/content/0"));

    for start in [
        json!(0),
        json!(100_000),
        json!(-1),
        json!(1.5),
        json!("3"),
        json!(null),
    ] {
        assert_eq!(
            first_problem(&description, "basic", ordered(json!({ "start": start }))),
            invalid,
            "start {start}"
        );
    }
    for (start, stored) in [(json!(1), 1), (json!(99_999), 99_999), (json!(2.0), 2)] {
        let applied = applied(apply(
            &description,
            input("basic", ordered(json!({ "start": start }))),
        ));
        assert_eq!(
            applied.document["basic"]["content"][0]["attrs"],
            json!({ "start": stored })
        );
    }
    assert_eq!(
        first_problem(&description, "basic", ordered(json!("start"))),
        invalid
    );

    for language in [
        json!("Rust"),
        json!(""),
        json!("c++"),
        json!(5),
        json!("a".repeat(33)),
    ] {
        assert_eq!(
            first_problem(&description, "full", code(json!({ "language": language }))),
            invalid_full,
            "language {language}"
        );
    }
    for (attrs, stored) in [
        (json!({ "language": "rust" }), json!("rust")),
        (json!({ "language": null }), json!(null)),
        (json!({}), json!(null)),
    ] {
        let applied = applied(apply(&description, input("full", code(attrs))));
        assert_eq!(
            applied.document["full"]["content"][0]["attrs"],
            json!({ "language": stored })
        );
    }

    let image = |asset: Value| {
        rich(vec![
            json!({ "type": "image", "attrs": { "asset": asset } }),
        ])
    };
    for asset in [
        json!("x"),
        json!(5),
        json!(null),
        json!(A_IMAGE.replace('-', "")),
    ] {
        assert_eq!(
            first_problem(&description, "full", image(asset.clone())),
            invalid_full,
            "asset {asset}"
        );
    }
    let uppercase = applied(apply(
        &description,
        input("full", image(json!(A_IMAGE.to_uppercase()))),
    ));
    assert_eq!(
        uppercase.document["full"]["content"][0],
        json!({ "type": "image", "attrs": { "asset": A_IMAGE } })
    );

    // A heading needs a level; `attrs` that is not an object is an invalid attribute where the
    // node type has attributes and is dropped where it has none.
    assert_eq!(
        first_problem(
            &description,
            "basic",
            rich(vec![json!({ "type": "heading", "content": [t("a")] })])
        ),
        invalid
    );
    assert_eq!(
        first_problem(
            &description,
            "basic",
            rich(vec![
                json!({ "type": "heading", "attrs": [2], "content": [t("a")] })
            ])
        ),
        invalid
    );
    let applied = applied(apply(
        &description,
        input(
            "basic",
            rich(vec![
                json!({ "type": "paragraph", "attrs": "left", "content": [t("a")] }),
            ]),
        ),
    ));
    assert_eq!(applied.document["basic"], rich(vec![p(vec![t("a")])]));
}

#[laravel::test]
async fn content_and_marks_are_arrays_and_text_is_a_string() {
    let description = describe(rich::configure).await;
    let basic = |value: Value| first_problem(&description, "basic", value);

    assert_eq!(
        basic(rich(vec![json!({ "type": "paragraph", "content": "a" })])),
        Some(structure("basic", "invalid_content", "/content/0"))
    );
    assert_eq!(
        basic(rich(vec![json!({ "type": "paragraph", "content": null })])),
        Some(structure("basic", "invalid_content", "/content/0"))
    );
    assert_eq!(
        basic(json!({ "type": "doc", "content": { "type": "paragraph" } })),
        Some(structure("basic", "invalid_content", ""))
    );
    assert_eq!(
        basic(rich(vec![p(vec![marked("a", json!({ "type": "bold" }))])])),
        Some(structure(
            "basic",
            "invalid_content",
            "/content/0/content/0"
        ))
    );
    assert_eq!(
        basic(rich(vec![p(vec![json!({ "type": "text", "text": 5 })])])),
        Some(structure("basic", "invalid_text", "/content/0/content/0"))
    );
    assert_eq!(
        basic(rich(vec![p(vec![json!({ "type": "text" })])])),
        Some(structure("basic", "invalid_text", "/content/0/content/0"))
    );
    // A mark that is not an object, or has no known type, is an unknown mark.
    assert_eq!(
        basic(rich(vec![p(vec![marked("a", json!(["bold"]))])])),
        Some(unknown_type(
            "basic",
            "unknown_mark",
            "/content/0/content/0",
            BASIC_MARKS
        ))
    );
    // An element of `content` that is not an object, or a node without a known type.
    assert_eq!(
        basic(rich(vec![json!("text")])),
        Some(structure("basic", "invalid_content", "/content/0"))
    );
    assert_eq!(
        basic(rich(vec![json!({ "content": [] })])),
        Some(unknown_type(
            "basic",
            "unknown_node",
            "/content/0",
            BASIC_NODES
        ))
    );
    assert_eq!(
        basic(rich(vec![json!({ "type": "Paragraph" })])),
        Some(unknown_type(
            "basic",
            "unknown_node",
            "/content/0",
            BASIC_NODES
        ))
    );
    // Marks on a node that is not text are dropped without being checked.
    assert_eq!(
        basic(rich(vec![p(vec![
            json!({ "type": "hardBreak", "marks": "bold" })
        ])])),
        None
    );
}

#[laravel::test]
async fn the_content_expressions_of_7_3() {
    let description = describe(rich::configure).await;
    let basic = |value: Value| first_problem(&description, "basic", value);
    let full = |value: Value| first_problem(&description, "full", value);
    let item = |children: Vec<Value>| json!({ "type": "listItem", "content": children });
    let list = |items: Vec<Value>| json!({ "type": "bulletList", "content": items });

    // A required child missing: `at` is the node itself.
    assert_eq!(
        basic(rich(vec![list(vec![])])),
        Some(structure("basic", "invalid_content", "/content/0"))
    );
    assert_eq!(
        basic(rich(vec![list(vec![item(vec![])])])),
        Some(structure(
            "basic",
            "invalid_content",
            "/content/0/content/0"
        ))
    );
    assert_eq!(
        basic(rich(vec![json!({ "type": "blockquote" })])),
        Some(structure("basic", "invalid_content", "/content/0"))
    );
    // The first child that does not fit.
    assert_eq!(
        basic(rich(vec![list(vec![
            item(vec![p(vec![t("a")])]),
            p(vec![t("b")])
        ])])),
        Some(structure(
            "basic",
            "invalid_content",
            "/content/0/content/1"
        ))
    );
    assert_eq!(
        basic(rich(vec![list(vec![item(vec![p(vec![t("a")]), t("b")])])])),
        Some(structure(
            "basic",
            "invalid_content",
            "/content/0/content/0/content/1"
        ))
    );
    assert_eq!(
        basic(rich(vec![p(vec![
            json!({ "type": "hardBreak", "content": [t("a")] })
        ])])),
        Some(structure(
            "basic",
            "invalid_content",
            "/content/0/content/0/content/0"
        ))
    );
    assert_eq!(
        full(rich(vec![json!({ "type": "codeBlock", "content": [
            t("a"), { "type": "hardBreak" }
        ] })])),
        Some(structure("full", "invalid_content", "/content/0/content/1"))
    );
    assert_eq!(
        full(rich(vec![
            json!({ "type": "horizontalRule", "content": [p(vec![])] })
        ])),
        Some(structure("full", "invalid_content", "/content/0/content/0"))
    );
    assert_eq!(
        basic(rich(vec![
            json!({ "type": "doc", "content": [p(vec![t("a")])] })
        ])),
        Some(structure("basic", "invalid_content", "/content/0"))
    );
    // What fits.
    assert_eq!(
        basic(rich(vec![list(vec![item(vec![
            p(vec![t("a")]),
            list(vec![item(vec![p(vec![])])]),
            json!({ "type": "blockquote", "content": [p(vec![t("q")])] }),
        ])])])),
        None
    );
    assert_eq!(
        full(rich(vec![
            json!({ "type": "codeBlock" }),
            json!({ "type": "horizontalRule" }),
            json!({ "type": "heading", "attrs": { "level": 1 } }),
        ])),
        None
    );
    // An empty text node is dropped, so it never fits or fails a position.
    assert_eq!(basic(rich(vec![t("")])), None);
    let applied = applied(apply(&description, input("basic", rich(vec![t("")]))));
    assert_eq!(applied.document["basic"], empty());
    assert_eq!(
        basic(rich(vec![list(vec![t(""), item(vec![p(vec![t("a")])])])])),
        None
    );
    // `bare` allows paragraphs and text only.
    assert_eq!(
        first_problem(
            &description,
            "bare",
            rich(vec![p(vec![t("a"), json!({ "type": "hardBreak" })])])
        ),
        Some(structure(
            "bare",
            "node_not_allowed",
            "/content/0/content/1"
        ))
    );
}

#[laravel::test]
async fn link_marks_follow_the_rules_of_a_link_field() {
    let description = describe(rich::configure).await;
    let basic = |attrs: Value| first_problem(&description, "basic", linked(attrs));

    assert_eq!(
        basic(json!({ "type": "email", "email": "not-an-email" })),
        Some(save("basic", "validation.email"))
    );
    assert_eq!(
        basic(json!({ "type": "phone", "phone": "12ab" })),
        Some(save("basic", "validation.phone"))
    );
    for incomplete in [
        json!({ "type": "page" }),
        json!({ "type": "page", "leaf": "person-1" }),
        json!({ "type": "url", "url": " " }),
        json!({ "type": "url", "url": "https://example.com", "new_tab": "yes" }),
        json!({ "type": "fax", "fax": "123456" }),
    ] {
        assert_eq!(
            basic(incomplete.clone()),
            Some(structure("basic", "invalid_attr", "/content/0/content/0")),
            "{incomplete}"
        );
    }
    let attrs_of = |value: Value| {
        let applied = applied(apply(&description, input("basic", linked(value))));
        applied.document["basic"]["content"][0]["content"][0]["marks"][0]["attrs"].clone()
    };
    assert_eq!(
        attrs_of(
            json!({ "type": "url", "url": " https://example.com/A ", "new_tab": true, "text": "x" })
        ),
        json!({ "type": "url", "url": "https://example.com/A", "new_tab": true })
    );
    assert_eq!(
        attrs_of(json!({ "type": "email", "email": " hi@example.com ", "text": 5 })),
        json!({ "type": "email", "email": "hi@example.com" })
    );
    assert_eq!(
        attrs_of(json!({ "type": "phone", "phone": "+31 20 123 4567", "url": "x" })),
        json!({ "type": "phone", "phone": "+31 20 123 4567" })
    );
    // A page link mark to a routable leaf, or to one the lookup does not know (`L_KITCHEN` is
    // unknown to the Rich lookup), is stored.
    for target in [L_RICH, L_KITCHEN, L_UNKNOWN] {
        assert_eq!(basic(json!({ "type": "page", "leaf": target })), None);
    }
    // `bare` has no link mark.
    assert_eq!(
        first_problem(
            &description,
            "bare",
            linked(json!({ "type": "url", "url": "https://example.com" }))
        ),
        Some(structure(
            "bare",
            "mark_not_allowed",
            "/content/0/content/0"
        ))
    );
}

#[laravel::test]
async fn canonicalization_drops_what_7_4_drops_and_keeps_the_text() {
    let description = describe(rich::configure).await;
    let url = |url: &str| link(json!({ "type": "url", "url": url }));

    let applied = applied(apply(
        &description,
        input(
            "full",
            json!({ "type": "doc", "editor": 1, "content": [
                { "type": "paragraph", "id": "p1", "text": "ignored", "marks": [ { "type": "bold" } ], "content": [
                    { "type": "text", "text": " a\r", "marks": [], "content": [] },
                    { "type": "text", "text": "b ", "marks": [ { "type": "bold", "attrs": { "x": 1 }, "extra": true } ] },
                    { "type": "text", "text": "c", "marks": [ { "type": "bold" } ] },
                    marked("d", json!([url("https://a.example")])),
                    marked("e", json!([url("https://a.example")])),
                    marked("f", json!([url("https://b.example")]))
                ] },
                { "type": "codeBlock", "attrs": { "language": "rust", "wrap": true }, "content": [
                    t("fn main() {\r\n}\r"), t("")
                ] },
                { "type": "horizontalRule", "attrs": { "x": 1 }, "content": [] },
                { "type": "heading", "attrs": { "level": 6.0, "id": "h" } }
            ] }),
        ),
    ));

    let url_mark = |url: &str| json!([ { "type": "link", "attrs": { "type": "url", "url": url, "new_tab": false } } ]);
    assert_eq!(
        applied.document["full"],
        json!({ "type": "doc", "content": [
            { "type": "paragraph", "content": [
                t(" a\n"),
                marked("b c", json!([ { "type": "bold" } ])),
                marked("de", url_mark("https://a.example")),
                marked("f", url_mark("https://b.example"))
            ] },
            { "type": "codeBlock", "attrs": { "language": "rust" }, "content": [ t("fn main() {\n}\n") ] },
            { "type": "horizontalRule" },
            { "type": "heading", "attrs": { "level": 6 } }
        ] })
    );
}

#[laravel::test]
async fn applying_the_read_form_of_rich_text_changes_nothing() {
    let description = describe(rich::configure).await;
    let value = json!({ "type": "doc", "content": [
        { "type": "heading", "attrs": { "level": 2, "textAlign": "left" }, "content": [t("Title")] },
        p(vec![
            t("a "), t("b"),
            marked("c", json!([ { "type": "italic" }, link(json!({ "type": "page", "leaf": L_RICH.to_uppercase() })) ])),
            json!({ "type": "hardBreak" }),
            t("\r\nd")
        ]),
        { "type": "orderedList", "attrs": { "start": 4.0 }, "content": [
            { "type": "listItem", "content": [p(vec![t("x")]), { "type": "blockquote", "content": [p(vec![])] }] }
        ] }
    ] });
    let first = applied(apply(&description, input("basic", value)));

    let read = description
        .read("rich", &first.document)
        .expect("rich is known");
    let again = applied(description.apply("rich", Some(&first.document), &read, &RichLookup));

    assert_eq!(again.document, first.document);
    assert!(again.changed.is_empty(), "{:?}", again.changed);
}

#[laravel::test]
async fn references_of_rich_text_come_in_document_order_once_each() {
    let description = describe(rich::configure).await;
    let page = |leaf: &str| link(json!({ "type": "page", "leaf": leaf }));
    let stored = doc(json!({
        "basic": rich(vec![p(vec![marked("k", json!([page(L_KITCHEN)]))])]),
        "full": rich(vec![
            p(vec![
                marked("a", json!([ { "type": "bold" }, page(L_RICH) ])),
                marked("b", json!([link(json!({ "type": "url", "url": "https://example.com" }))])),
                json!({ "type": "hardBreak", "marks": [page(L_PERSON)] }),
            ]),
            json!({ "type": "image", "attrs": { "asset": A_IMAGE2.to_uppercase() } }),
            p(vec![marked("c", json!([page(&L_RICH.to_uppercase())]))]),
            json!({ "type": "image", "attrs": { "asset": A_IMAGE2 } }),
            json!({ "type": "bulletList", "content": [
                { "type": "listItem", "content": [p(vec![marked("d", json!([page(L_UNKNOWN)]))])] }
            ] }),
            json!({ "type": "image", "attrs": { "asset": "not-a-uuid" } }),
        ]),
        "must": "not rich text",
    }));

    let references = description
        .references("rich", &stored)
        .expect("rich is known");

    assert_eq!(
        references,
        [
            reference("basic", leaf(L_KITCHEN), RefVia::RichTextLink),
            reference("full", leaf(L_RICH), RefVia::RichTextLink),
            reference("full", asset(A_IMAGE2), RefVia::RichTextImage),
            reference("full", leaf(L_UNKNOWN), RefVia::RichTextLink),
        ]
    );
}

#[laravel::test]
async fn problems_checks_the_rich_text_of_a_stored_document() {
    let description = describe(rich::configure).await;
    let stored = doc(json!({
        "title": "T",
        "full": rich(vec![json!({ "type": "image", "attrs": { "asset": A_DOC } })]),
    }));

    let problems = description
        .problems("rich", &stored, &RichLookup)
        .expect("rich is known");

    assert_eq!(
        as_json(&problems),
        [
            save("full", "validation.assetType"),
            json!({ "path": "must", "key": "validation.required", "args": {}, "tier": "publish" }),
        ]
    );
}

/// A lookup that knows no target, so that no lookup rule of the validator can report.
struct KnowsNothing;

impl RefLookup for KnowsNothing {
    fn leaf(&self, _id: LeafId) -> Option<LeafFacts> {
        None
    }

    fn asset(&self, _id: AssetId) -> Option<AssetFacts> {
        None
    }
}

/// `n` nested lists, each item holding a paragraph and the next list, around `P(T("z"))`.
fn nested_lists(n: usize) -> Value {
    let mut node = p(vec![t("z")]);
    for _ in 0..n {
        node = json!({ "type": "bulletList", "content": [
            { "type": "listItem", "content": [p(vec![t("i")]), node] }
        ] });
    }
    rich(vec![node])
}

/// Stored rich text values that break the validator's rules in the ways sanitizing repairs.
fn unsanitized_values() -> Vec<Value> {
    vec![
        unsanitized_basic(),
        json!("<p>Hello</p>"),
        json!({ "type": "paragraph", "content": [t("a")] }),
        json!({ "type": "doc", "content": [
            t("loose"), { "type": "hardBreak" }, 7, null, { "type": "text" }, { "content": [t("x")] }
        ] }),
        rich(vec![p(vec![
            marked(
                "a",
                json!([ { "type": "code" }, { "type": "bold" }, { "type": "strike" }, { "type": "highlight" } ]),
            ),
            marked(
                "b",
                json!([ link(json!({ "type": "url", "url": "javascript:alert(1)" })), { "type": "italic" } ]),
            ),
            marked(
                "c",
                json!([
                    link(json!({ "type": "email", "email": "ada@oxleaf.test" })),
                    link(json!({ "type": "phone", "phone": "+31 20 123 4567" }))
                ]),
            ),
            marked(
                "d",
                json!([ link(json!({ "type": "page", "leaf": L_PERSON.to_uppercase() })), { "type": "underline" } ]),
            ),
            marked(
                "e",
                json!([link(
                    json!({ "type": "url", "url": "https://example.com", "new_tab": "yes" })
                )]),
            ),
            t("f\u{0}g\r\nh"),
            json!({ "type": "text", "text": 5 }),
        ])]),
        rich(vec![
            json!({ "type": "codeBlock", "attrs": { "language": "C#" }, "content": [
                marked("x", json!([ { "type": "bold" } ])), { "type": "hardBreak" }, t("y")
            ] }),
            json!({ "type": "orderedList", "attrs": { "start": 0, "type": "a" }, "content": [
                { "type": "listItem", "content": [ { "type": "blockquote", "content": [p(vec![t("q")])] } ] },
                p(vec![t("stray")]),
                { "type": "listItem" }
            ] }),
            json!({ "type": "bulletList", "content": [] }),
            json!({ "type": "blockquote", "content": [
                t("inline"), { "type": "listItem", "content": [p(vec![t("li")])] }
            ] }),
            json!({ "type": "heading", "attrs": { "level": 7 }, "content": [p(vec![t("nested")])] }),
            json!({ "type": "image", "attrs": { "asset": A_IMAGE.to_uppercase() } }),
            json!({ "type": "image", "attrs": { "asset": "nope" } }),
            json!({ "type": "horizontalRule", "content": [p(vec![t("hr")])] }),
            json!({ "type": "callout", "content": [ t("c"), { "type": "mention" } ] }),
            json!({ "type": "doc", "content": [p(vec![t("inner doc")])] }),
        ]),
        quotes(40),
        nested_lists(16),
    ]
}

#[laravel::test]
async fn sanitized_values_pass_the_rules_of_7_5_except_the_lookups() {
    let description = describe(rich::configure).await;

    for field in ["basic", "full", "bare", "mail_only", "must"] {
        for value in unsanitized_values() {
            let read = description
                .read("rich", &doc(input(field, value.clone())))
                .expect("rich is known");
            let sanitized = read[field].clone();

            // The validator finds nothing, and canonicalization changes nothing.
            match description.apply(
                "rich",
                None,
                &doc(input(field, sanitized.clone())),
                &KnowsNothing,
            ) {
                Ok(applied) => assert_eq!(
                    applied.document[field], sanitized,
                    "{field}: {value} is not canonical once sanitized"
                ),
                Err(error) => panic!("{field}: {value} sanitized to {sanitized}: {error}"),
            }
            assert_eq!(
                description.read("rich", &read).expect("rich is known"),
                read,
                "{field}: reading {value} twice"
            );
        }
    }

    // The lookups are not part of sanitizing: a page link to a non-routable leaf stays.
    let stored = doc(input(
        "basic",
        rich(vec![p(vec![marked(
            "d",
            json!([link(json!({ "type": "page", "leaf": L_PERSON }))]),
        )])]),
    ));
    let read = description.read("rich", &stored).expect("rich is known");
    assert_eq!(read["basic"], stored["basic"]);
    assert_eq!(
        refused(description.apply(
            "rich",
            None,
            &doc(input("basic", read["basic"].clone())),
            &RichLookup
        )),
        [save("basic", "validation.targetType")]
    );
}

#[laravel::test]
async fn the_typed_read_of_rich_text_is_its_read_form() {
    let description = describe(rich::configure).await;

    for value in unsanitized_values() {
        let stored = doc(json!({
            "basic": value, "full": value, "bare": value, "mail_only": value, "must": value
        }));
        let read = description.read("rich", &stored).expect("rich is known");

        let typed = Rich::from_fields(&stored);

        for (field, typed) in [
            ("basic", &typed.basic),
            ("full", &typed.full),
            ("bare", &typed.bare),
            ("mail_only", &typed.mail_only),
            ("must", &typed.must),
        ] {
            assert_eq!(typed.as_value(), &read[field], "{field}: {value}");
        }
    }
    let typed = Rich::from_fields(&stored_s());
    assert_eq!(typed.basic.as_value(), &sanitized_basic());
}

#[laravel::test]
async fn same_problems_references_and_the_publish_tier_see_the_sanitized_value() {
    let description = describe(rich::configure).await;
    let s = stored_s();

    assert!(
        description
            .same("rich", &s, &doc(json!({ "basic": sanitized_basic() })))
            .expect("rich is known")
    );
    // The stored value breaks the validator's rules; its read form does not. The image that `basic` does not
    // allow is no reference.
    let problems = as_json(
        &description
            .problems("rich", &s, &RichLookup)
            .expect("rich is known"),
    );
    assert!(
        problems.iter().all(|problem| problem["path"] != "basic"),
        "{problems:?}"
    );
    assert_eq!(
        description.references("rich", &s).expect("rich is known"),
        []
    );

    // A required field whose only content its profile does not allow is empty.
    let image = doc(json!({
        "title": "T",
        "must": rich(vec![json!({ "type": "image", "attrs": { "asset": A_IMAGE } })]),
    }));
    let code = doc(json!({
        "title": "T",
        "must": rich(vec![json!({ "type": "codeBlock", "content": [t("x")] })]),
    }));
    assert_eq!(
        as_json(
            &description
                .publish_problems("rich", &image)
                .expect("rich is known")
        ),
        [must_is_required()]
    );
    assert_eq!(
        description
            .publish_problems("rich", &code)
            .expect("rich is known"),
        []
    );
    assert!(Rich::from_fields(&image).must.is_empty());
    assert_eq!(Rich::from_fields(&code).must.plain_text(), "x");
}

#[test]
fn plain_text_and_emptiness_follow_section_7_7() {
    let hard_break = || json!({ "type": "hardBreak" });
    let value = rich(vec![
        p(vec![hard_break(), t("a"), hard_break(), hard_break()]),
        p(vec![hard_break()]),
        json!({ "type": "heading", "attrs": { "level": 2 } }),
        json!({ "type": "blockquote", "content": [p(vec![t(" ")])] }),
        json!({ "type": "codeBlock", "content": [t("x\ny")] }),
    ]);

    // A text block without text adds nothing, not even its hard breaks.
    assert_eq!(rich_text_plain(&value), "\na\n\n\n \nx\ny");
    assert_eq!(rich_text_plain(&empty()), "");

    let typed = |value: Value| Rich::from_fields(&doc(json!({ "full": value }))).full;
    assert!(typed(empty()).is_empty());
    assert!(typed(rich(vec![p(vec![t(" \t\r\n"), hard_break()])])).is_empty());
    assert!(!typed(rich(vec![p(vec![t("\u{A0}")])])).is_empty());
    assert!(
        !typed(rich(vec![
            json!({ "type": "image", "attrs": { "asset": A_IMAGE } })
        ]))
        .is_empty()
    );
}

/// The working draft of `leaf.helloOxleaf` on `demo-en`, as `eddie` reads it.
async fn hello_draft(app: &TestApp) -> Value {
    app.as_user("eddie")
        .read_json(
            "leaf_get",
            json!({ "leaf": app.id("leaf.helloOxleaf").to_string(), "site": "demo-en" }),
        )
        .await
        .expect("eddie reads the article")
}

/// `eddie` saves `body` on `leaf.helloOxleaf` (`demo-en`) at the version he reads.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn save_body(app: &TestApp, body: Value) -> Result<Value, oxleaf::Error> {
    let version = hello_draft(app).await["version"].clone();
    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": app.id("leaf.helloOxleaf").to_string(), "site": "demo-en",
                "base_version": version, "fields": { "body": body },
            }),
        )
        .await
}

#[laravel::test]
async fn ac_rtext_27_a_javascript_link_is_refused_by_the_dispatcher() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = hello_draft(&app).await;

    let error = save_body(
        &app,
        rich(vec![p(vec![marked(
            "Welcome",
            json!([link(json!({ "type": "url", "url": "javascript:alert(1)" }))]),
        )])]),
    )
    .await
    .expect_err("a javascript URL");

    assert_eq!(error.kind, oxleaf::ErrorKind::ValidationFailed, "{error}");
    let problems = error.to_json()["error"]["problems"].clone();
    assert!(
        problems
            .as_array()
            .expect("problems")
            .iter()
            .any(|problem| problem["path"] == "body" && problem["key"] == "validation.url"),
        "{problems:#}"
    );
    let after = hello_draft(&app).await;
    assert_eq!(after["fields"]["body"], before["fields"]["body"]);
    assert_eq!(after["version"], before["version"]);
}

#[laravel::test]
async fn asset_links_in_a_field_and_a_mark_resolve_and_block_deletion() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let pdf = app.id("asset.priceList").to_string();
    let article = app.id("leaf.helloOxleaf").to_string();
    let ada = app.as_user("ada");
    let version = hello_draft(&app).await["version"].clone();
    let target = json!({ "type": "asset", "asset": pdf, "new_tab": true });
    ada.dispatch_json(
        "leaf_update",
        json!({
            "leaf": article, "site": "demo-en", "base_version": version,
            "fields": { "body": linked(target.clone()), "cta": target },
        }),
    )
    .await
    .expect("save an article with two file links");

    let usages = ada
        .read_json("asset_usages", json!({ "asset": pdf }))
        .await
        .expect("file usages");
    assert_eq!(usages["total"], 1, "{usages:#}");
    assert_eq!(usages["items"][0]["field_paths"], json!(["body", "cta"]));
    let error = crate::bin::asset_delete(&ada, &pdf)
        .await
        .expect_err("the draft uses the PDF");
    assert_eq!(error.kind, oxleaf::ErrorKind::InUse);

    crate::publish::publish_now(&app, "ada", "leaf.helloOxleaf", "demo-en")
        .await
        .expect("publish");
    let props = crate::render::props(&app, "leaf.helloOxleaf", "demo-en").await;
    let cta = &props["fields"]["cta"];
    assert_eq!(cta["type"], "asset", "{cta:#}");
    assert_eq!(cta["asset"]["id"], pdf);
    assert_eq!(cta["asset"]["filename"], "price-list.pdf");
    assert_eq!(cta["asset"]["media_type"], "application/pdf");
    assert_eq!(cta["new_tab"], true);
    assert!(
        cta["href"]
            .as_str()
            .is_some_and(|url| url.contains("price-list.pdf")),
        "{cta:#}"
    );
    let mark = &props["fields"]["body"]["content"][0]["content"][0]["marks"][0]["attrs"];
    assert_eq!(mark["asset"], cta["asset"]);
    assert_eq!(mark["href"], cta["href"]);
    assert_eq!(mark["new_tab"], true);
}

#[laravel::test]
async fn a_page_mark_keeps_its_suffix_when_the_target_moves() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let leaf = app.id("leaf.team");
    let target = json!({
        "type": "page", "leaf": leaf, "suffix": "?view=list#people", "new_tab": true
    });
    save_body(&app, linked(target))
        .await
        .expect("save the link");
    crate::publish::publish_now(&app, "ada", "leaf.helloOxleaf", "demo-en")
        .await
        .expect("publish the article");
    let mark = async || {
        let props = crate::render::props(&app, "leaf.helloOxleaf", "demo-en").await;
        props["fields"]["body"]["content"][0]["content"][0]["marks"][0]["attrs"].clone()
    };
    assert_eq!(mark().await["href"], "/about/team?view=list#people");
    app.as_user("paula")
        .dispatch_json(
            "leaf_move",
            json!({ "leaf": leaf, "parent": app.id("leaf.home") }),
        )
        .await
        .expect("move Team to the root");
    assert_eq!(
        mark().await,
        json!({ "href": "/team?view=list#people", "leaf": leaf, "new_tab": true })
    );
}

#[laravel::test]
async fn link_marks_validate_suffixes_and_apply_the_same_profile_to_assets() {
    let description = describe(rich::configure).await;
    for (field, attrs, problem) in [
        (
            "basic",
            json!({ "type": "page", "leaf": L_RICH, "suffix": "/rss.xml" }),
            "validation.urlSuffix",
        ),
        (
            "basic",
            json!({ "type": "url", "url": "/rss.xml" }),
            "validation.url",
        ),
        (
            "mail_only",
            json!({ "type": "asset", "asset": A_DOC }),
            "validation.linkType",
        ),
    ] {
        assert_eq!(
            refused(apply(&description, input(field, linked(attrs)))),
            [save(field, problem)]
        );
    }
}

#[laravel::test]
async fn ac_rtext_28_a_page_link_in_a_saved_body_is_a_reference() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let contact = app.id("leaf.contact").to_string();

    save_body(
        &app,
        rich(vec![p(vec![
            marked(
                "Welcome",
                json!([link(json!({ "type": "page", "leaf": contact }))]),
            ),
            t(" to Oxleaf."),
        ])]),
    )
    .await
    .expect("a page link to a leaf of the group");

    let hello = LeafId::from_uuid(app.id("leaf.helloOxleaf")).expect("never nil");
    let stored = app
        .storage()
        .load(hello, "demo-en", Variant::Draft)
        .await
        .expect("a read")
        .expect("the working draft");
    let references = app
        .resolve::<SchemaDescription>()
        .references("article", &stored.document.fields)
        .expect("a known content type");
    let target = RefTarget::Leaf(LeafId::from_uuid(app.id("leaf.contact")).expect("never nil"));
    assert!(
        references
            .iter()
            .any(|reference| reference.field.as_str() == "body"
                && reference.target == target
                && reference.via == RefVia::RichTextLink),
        "{references:#?}"
    );
}

#[laravel::test]
async fn ac_rtext_29_an_unknown_node_or_mark_names_the_types_the_field_allows() {
    let description = describe(rich::configure).await;
    let basic = |value: Value| refused(apply(&description, input("basic", value)));

    // The names of the field rules (`bullet_list`) are not the stored names (`bulletList`).
    assert_eq!(
        basic(rich(vec![json!({
            "type": "bullet_list",
            "content": [ { "type": "list_item", "content": [p(vec![t("a")])] } ]
        })])),
        [unknown_type(
            "basic",
            "unknown_node",
            "/content/0",
            BASIC_NODES
        )]
    );
    assert_eq!(
        basic(rich(vec![p(vec![marked(
            "a",
            json!([ { "type": "highlight" } ])
        )])])),
        [unknown_type(
            "basic",
            "unknown_mark",
            "/content/0/content/0",
            BASIC_MARKS
        )]
    );
}

/// The description of the content type `story`, whose `body` allows videos.
async fn story() -> std::sync::Arc<SchemaDescription> {
    describe(|ox| {
        ox.content_type::<media::Story>();
        crate::schemas::main_group(ox);
    })
    .await
}

fn apply_story(description: &SchemaDescription, body: Value) -> Result<Applied, ApplyError> {
    description.apply("story", None, &doc(json!({ "body": body })), &RichLookup)
}

fn embed(attrs: Value) -> Value {
    json!({ "type": "embed", "attrs": attrs })
}

const VIDEO: &str = "https://youtu.be/dQw4w9WgXcQ?t=90";

/// The attributes of [`VIDEO`] with the title "Launch", as stored.
fn stored_video() -> Value {
    json!({
        "provider": "youtube", "id": "dQw4w9WgXcQ",
        "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "start": 90, "hash": null,
        "title": "Launch", "caption": null, "aspect_ratio": "16/9", "duration": null,
        "poster": null, "status": "pending", "fetched_at": null
    })
}

#[laravel::test]
async fn ac_rtext_30_an_embed_is_stored_as_the_value_of_an_embed_field() {
    let description = story().await;
    let input = json!({ "url": VIDEO, "title": " Launch ", "poster": A_IMAGE, "width": 640 });

    let written = applied(apply_story(
        &description,
        rich(vec![p(vec![t("a")]), embed(input)]),
    ));
    let again = description
        .apply(
            "story",
            Some(&written.document),
            &doc(json!({ "body": written.document["body"] })),
            &RichLookup,
        )
        .expect("applied");

    let mut attrs = stored_video();
    attrs["poster"] = json!({ "asset": A_IMAGE, "source": "custom" });
    let body = &written.document["body"];
    assert_eq!(body["content"][1], embed(attrs));
    assert!(again.changed.is_empty(), "{:?}", again.changed);
    assert_eq!(
        description
            .references("story", &written.document)
            .expect("story is known"),
        [reference("body", asset(A_IMAGE), RefVia::RichTextImage)]
    );
    // A video is content, but no text.
    assert_eq!(rich_text_plain(body), "a");
    assert_eq!(
        description.content_type("story").expect("story").fields[1]
            .kind
            .options()["nodes"],
        json!([
            "heading",
            "bulletList",
            "orderedList",
            "listItem",
            "blockquote",
            "embed",
            "hardBreak"
        ])
    );
}

#[laravel::test]
async fn ac_rtext_31_an_embed_node_is_refused_for_what_an_embed_field_refuses() {
    let description = story().await;
    let problem = |key: &str, args: Value| json!({ "path": "body", "key": key, "args": args, "tier": "save" });
    for (attrs, expected) in [
        (json!(null), structure("body", "invalid_attr", "/content/0")),
        (
            json!({ "url": 5 }),
            structure("body", "invalid_attr", "/content/0"),
        ),
        (
            json!({ "url": VIDEO, "poster": "x" }),
            structure("body", "invalid_attr", "/content/0"),
        ),
        (
            json!({ "url": "https://example.com/video" }),
            save("body", "validation.embedProvider"),
        ),
        (
            json!({ "url": VIDEO, "title": "a".repeat(201) }),
            problem("validation.maxLength", json!({ "max": 200 })),
        ),
        (
            json!({ "url": VIDEO, "caption": "a".repeat(501) }),
            problem("validation.maxLength", json!({ "max": 500 })),
        ),
        (
            json!({ "url": VIDEO, "title": "a\u{1}" }),
            save("body", "validation.controlCharacter"),
        ),
        (
            json!({ "url": VIDEO, "poster": A_DOC }),
            save("body", "validation.assetType"),
        ),
    ] {
        let problems = refused(apply_story(&description, rich(vec![embed(attrs.clone())])));
        assert_eq!(problems, [expected], "{attrs}");
    }

    let elsewhere = describe(rich::configure).await;
    let not_allowed = refused(apply(
        &elsewhere,
        input("full", rich(vec![embed(json!({ "url": VIDEO }))])),
    ));
    assert_eq!(
        not_allowed,
        [structure("full", "node_not_allowed", "/content/0")]
    );
}

#[laravel::test]
async fn ac_rtext_32_a_video_without_a_title_is_not_published_and_one_without_a_video_is_not_read()
{
    let description = story().await;
    let untitled = applied(apply_story(
        &description,
        rich(vec![
            embed(json!({ "url": VIDEO })),
            embed(json!({ "url": VIDEO, "title": "  " })),
        ]),
    ));

    let problems = description
        .publish_problems("story", &untitled.document)
        .expect("story is known");
    let mut odd = stored_video();
    odd["aspect_ratio"] = json!("wide");
    odd["html"] = json!("<iframe>");
    let read = description
        .read(
            "story",
            &doc(json!({ "body": rich(vec![
                embed(odd),
                embed(json!({ "provider": "dailymotion", "id": "x", "url": "https://x.test" })),
                json!({ "type": "embed" })
            ]) })),
        )
        .expect("story is known");

    let title: Vec<Value> = as_json(&problems)
        .into_iter()
        .filter(|problem| problem["path"] == "body")
        .collect();
    assert_eq!(
        title,
        [json!({ "path": "body", "key": "validation.embedTitle", "args": {}, "tier": "publish" })]
    );
    assert_eq!(read["body"], rich(vec![embed(stored_video())]));
}
