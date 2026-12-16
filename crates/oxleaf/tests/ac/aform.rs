//! AFORM: the admin's forms, the layer below them: the validation, rich text and slug vectors that
//! the admin's own checks compare with.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use oxleaf::testing::{Db, Fixture, TestApp, fixture_id};
use serde_json::{Value, json};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn inputs() -> Value {
    let text = std::fs::read_to_string(root().join("admin/tests/vectors/inputs.json"))
        .expect("the committed inputs");
    serde_json::from_str(&text).expect("JSON")
}

/// One expected problem as the AC names it: path, key, tier and arguments.
fn problem(path: &str, key: &str, tier: &str, args: Value) -> Value {
    json!({ "path": path, "key": key, "tier": tier, "args": args })
}

/// A field path string from its segments; a segment that names a fixture block or item (`uid.…`)
/// stands for its identifier.
fn path_of(segments: &[&str]) -> String {
    segments
        .iter()
        .map(|segment| {
            if segment.starts_with("uid.") {
                fixture_id(segment).to_string()
            } else {
                (*segment).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[laravel::test]
async fn ac_aform_14_the_validation_vectors_hold_the_problems_of_the_validator() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let out = std::env::temp_dir().join(format!("oxleaf-aform-14-{}", std::process::id()));
    std::fs::create_dir_all(&out).expect("a directory");
    let inputs = root().join("admin/tests/vectors/inputs.json");
    let output = app
        .bin("starter")
        .args(&[
            "oxleaf:admin:contract",
            "--out",
            out.to_str().expect("a path"),
            "--vectors",
            inputs.to_str().expect("a path"),
        ])
        .run()
        .await;
    assert_eq!(output.exit_code, 0, "{}\n{}", output.stdout, output.stderr);
    let file: Value = serde_json::from_slice(
        &std::fs::read(out.join("vectors.gen.json")).expect("vectors.gen.json written"),
    )
    .expect("JSON");
    std::fs::remove_dir_all(&out).expect("removed");

    let hero = app.id("uid.aboutHero");
    let columns = app.id("uid.aboutColumns");
    let summary = problem(
        "summary",
        "validation.maxLength",
        "save",
        json!({ "max": 300 }),
    );
    let title = problem("title", "validation.required", "publish", json!({}));
    let reading = problem(
        "reading_time",
        "validation.intRange",
        "save",
        json!({ "min": 1, "max": 60 }),
    );
    let expected: HashMap<&str, Vec<Value>> = HashMap::from([
        ("V01", vec![summary.clone()]),
        ("V02", vec![reading.clone()]),
        ("V03", vec![reading]),
        (
            "V04",
            vec![problem(
                "author_email",
                "validation.email",
                "save",
                json!({}),
            )],
        ),
        (
            "V05",
            vec![problem(
                "seo.meta_title",
                "validation.maxLength",
                "save",
                json!({ "max": 60 }),
            )],
        ),
        (
            "V06",
            vec![problem(
                &format!("blocks.{hero}.heading"),
                "validation.maxLength",
                "save",
                json!({ "max": 80 }),
            )],
        ),
        (
            "V07",
            vec![problem(
                "category",
                "validation.required",
                "publish",
                json!({}),
            )],
        ),
        (
            "V08",
            vec![problem(
                &format!("blocks.{columns}.columns"),
                "blocks.min",
                "publish",
                json!({ "min": 2, "block": "column" }),
            )],
        ),
        ("V09", vec![]),
        ("V10", vec![title.clone()]),
        ("V11", vec![summary, title]),
        (
            "V12",
            vec![
                problem("legacy_note", "validation.unknownField", "save", json!({})),
                problem(
                    &format!("blocks.{hero}.legacy"),
                    "validation.unknownField",
                    "save",
                    json!({}),
                ),
                problem("seo.legacy", "validation.unknownField", "save", json!({})),
            ],
        ),
        // The parity vectors of 12.4: each rule family the admin's validator implements.
        (
            "V13",
            vec![
                problem("title", "validation.singleLine", "save", json!({})),
                problem("summary", "validation.controlCharacter", "save", json!({})),
            ],
        ),
        ("V14", vec![]),
        (
            "V15",
            vec![
                problem("title", "validation.type", "save", json!({})),
                problem("category", "validation.type", "save", json!({})),
                problem("tags", "validation.type", "save", json!({})),
                problem("featured", "validation.type", "save", json!({})),
                problem(
                    "reading_time",
                    "validation.intRange",
                    "save",
                    json!({ "max": 60, "min": 1 }),
                ),
                problem("author_email", "validation.type", "save", json!({})),
                problem("hero_image", "validation.type", "save", json!({})),
                problem("body", "validation.type", "save", json!({})),
                problem("cta", "validation.type", "save", json!({})),
                problem("seo", "validation.type", "save", json!({})),
            ],
        ),
        ("V16", vec![]),
        (
            "V17",
            vec![
                problem("format", "validation.option", "save", json!({})),
                problem("tags", "validation.option", "save", json!({})),
                problem("related", "validation.duplicate", "save", json!({})),
            ],
        ),
        (
            "V18",
            vec![
                problem("format", "validation.option", "save", json!({})),
                problem(
                    "related",
                    "validation.maxChoices",
                    "save",
                    json!({ "max": 3 }),
                ),
            ],
        ),
        ("V19", vec![]),
        ("V20", vec![]),
        (
            "V21",
            vec![problem(
                "published_at",
                "validation.dateTime",
                "save",
                json!({}),
            )],
        ),
        (
            "V22",
            vec![problem(
                "published_at",
                "validation.dateTime",
                "save",
                json!({}),
            )],
        ),
        (
            "V23",
            vec![problem(
                "published_at",
                "validation.dateTime",
                "save",
                json!({}),
            )],
        ),
        (
            "V24",
            vec![
                problem(
                    &path_of(&["items", "uid.menuItem1", "link"]),
                    "validation.url",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem2", "link"]),
                    "validation.phone",
                    "save",
                    json!({}),
                ),
            ],
        ),
        (
            "V25",
            vec![
                problem(
                    &path_of(&["items", "uid.menuItem1", "link"]),
                    "validation.type",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem2", "link"]),
                    "validation.type",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem3", "link"]),
                    "validation.maxLength",
                    "save",
                    json!({ "max": 200 }),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem4", "link"]),
                    "validation.required",
                    "publish",
                    json!({}),
                ),
            ],
        ),
        (
            "V26",
            vec![
                problem(
                    &path_of(&["items", "uid.menuItem1", "link"]),
                    "validation.controlCharacter",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem2", "link"]),
                    "validation.url",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem3", "link"]),
                    "validation.url",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem4", "link"]),
                    "validation.type",
                    "save",
                    json!({}),
                ),
            ],
        ),
        (
            "V27",
            vec![
                problem(
                    &path_of(&["items", "uid.menuItem2", "link"]),
                    "validation.email",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["items", "uid.menuItem3", "link"]),
                    "validation.email",
                    "save",
                    json!({}),
                ),
            ],
        ),
        (
            "V28",
            vec![problem("items", "blocks.max", "save", json!({ "max": 8 }))],
        ),
        (
            "V29",
            vec![problem(
                &path_of(&["social_links", "uid.socialGithub", "network"]),
                "validation.required",
                "publish",
                json!({}),
            )],
        ),
        (
            "V30",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutHero", "images"]),
                    "validation.minItems",
                    "publish",
                    json!({ "min": 2 }),
                ),
                problem(
                    &path_of(&["blocks", "uid.aboutQuote", "images"]),
                    "validation.duplicate",
                    "save",
                    json!({}),
                ),
            ],
        ),
        (
            "V31",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutHero", "images"]),
                    "validation.duplicate",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&["blocks", "uid.aboutHero", "images"]),
                    "blocks.max",
                    "save",
                    json!({ "max": 6 }),
                ),
            ],
        ),
        (
            "V32",
            vec![
                problem("blocks", "validation.uid", "save", json!({})),
                problem(
                    &path_of(&["blocks", "uid.aboutHero"]),
                    "blocks.notAllowed",
                    "save",
                    json!({ "block": "column" }),
                ),
            ],
        ),
        (
            "V33",
            vec![
                problem("blocks", "validation.uid", "save", json!({})),
                problem(
                    &path_of(&["blocks", "uid.aboutHero"]),
                    "validation.uid",
                    "save",
                    json!({}),
                ),
            ],
        ),
        (
            "V34",
            vec![problem(
                &path_of(&["blocks", "uid.aboutColumns", "columns"]),
                "blocks.max",
                "save",
                json!({ "max": 4 }),
            )],
        ),
        (
            "V35",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutText", "body"]),
                    "validation.richText",
                    "save",
                    json!({
                        "at": "/content/0",
                        "reason": "unknown_node",
                        "allowed": "paragraph, heading, bulletList, orderedList, listItem, blockquote, hardBreak, text"
                    }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn1",
                        "content",
                        "uid.aboutColumn1Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0", "reason": "node_not_allowed" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn2",
                        "content",
                        "uid.aboutColumn2Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0/content/0", "reason": "mark_not_allowed" }),
                ),
            ],
        ),
        (
            "V36",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutText", "body"]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0", "reason": "invalid_attr" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn1",
                        "content",
                        "uid.aboutColumn1Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0", "reason": "invalid_content" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn2",
                        "content",
                        "uid.aboutColumn2Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0", "reason": "invalid_content" }),
                ),
            ],
        ),
        (
            "V37",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutText", "body"]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0/content/0", "reason": "invalid_text" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn1",
                        "content",
                        "uid.aboutColumn1Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({
                        "at": "/content/0/content/0",
                        "reason": "unknown_mark",
                        "allowed": "link, bold, italic"
                    }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn2",
                        "content",
                        "uid.aboutColumn2Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "", "reason": "not_a_document" }),
                ),
            ],
        ),
        (
            "V38",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutText", "body"]),
                    "validation.url",
                    "save",
                    json!({}),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn1",
                        "content",
                        "uid.aboutColumn1Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0/content/0", "reason": "invalid_attr" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn2",
                        "content",
                        "uid.aboutColumn2Text",
                        "body",
                    ]),
                    "validation.controlCharacter",
                    "save",
                    json!({}),
                ),
            ],
        ),
        (
            "V39",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutText", "body"]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0", "reason": "invalid_attr" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn1",
                        "content",
                        "uid.aboutColumn1Text",
                        "body",
                    ]),
                    "validation.required",
                    "publish",
                    json!({}),
                ),
            ],
        ),
        (
            "V40",
            vec![
                problem(
                    &path_of(&["blocks", "uid.aboutText", "body"]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0/content/0/content/0", "reason": "invalid_content" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn1",
                        "content",
                        "uid.aboutColumn1Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0", "reason": "invalid_content" }),
                ),
                problem(
                    &path_of(&[
                        "blocks",
                        "uid.aboutColumns",
                        "columns",
                        "uid.aboutColumn2",
                        "content",
                        "uid.aboutColumn2Text",
                        "body",
                    ]),
                    "validation.richText",
                    "save",
                    json!({ "at": "/content/0/content/0", "reason": "invalid_attr" }),
                ),
            ],
        ),
        (
            "V41",
            vec![problem(
                &path_of(&["blocks", "uid.aboutText", "body"]),
                "validation.richText",
                "save",
                json!({ "at": "/content/0".repeat(33), "reason": "too_deep" }),
            )],
        ),
        (
            "V42",
            vec![
                problem("published_at", "validation.dateTime", "save", json!({})),
                problem(
                    "published_at",
                    "validation.controlCharacter",
                    "save",
                    json!({}),
                ),
                problem("format", "validation.option", "save", json!({})),
                problem("format", "validation.controlCharacter", "save", json!({})),
                problem("tags", "validation.option", "save", json!({})),
                problem("tags", "validation.controlCharacter", "save", json!({})),
                problem("author_email", "validation.email", "save", json!({})),
                problem(
                    "author_email",
                    "validation.controlCharacter",
                    "save",
                    json!({}),
                ),
                problem("related", "validation.type", "save", json!({})),
                problem("related", "validation.controlCharacter", "save", json!({})),
            ],
        ),
        (
            "V43",
            vec![
                problem("blocks", "validation.type", "save", json!({})),
                problem(
                    &path_of(&["blocks", "uid.aboutQuote"]),
                    "blocks.notAllowed",
                    "save",
                    json!({ "block": null }),
                ),
                problem("seo.no_index", "validation.type", "save", json!({})),
            ],
        ),
        (
            "V44",
            vec![problem("items", "validation.type", "save", json!({}))],
        ),
    ]);

    let vectors = file["validation"].as_array().expect("validation vectors");
    assert_eq!(vectors.len(), expected.len());
    for vector in vectors {
        let id = vector["id"].as_str().expect("an id");
        let mut got: Vec<Value> = vector["expected"]
            .as_array()
            .expect("expected problems")
            .iter()
            .map(|entry| {
                problem(
                    entry["path"].as_str().expect("a path"),
                    entry["key"].as_str().expect("a key"),
                    entry["tier"].as_str().expect("a tier"),
                    entry["args"].clone(),
                )
            })
            .collect();
        let mut want = expected.get(id).expect("a known vector").clone();
        let order = |value: &Value| value.to_string();
        got.sort_by_key(order);
        want.sort_by_key(order);
        assert_eq!(got, want, "{id}");
    }
}

#[test]
fn ac_aform_26_the_slug_vectors_normalize_as_the_server_does() {
    let expected = [
        ("Hello Oxleaf", "hello-oxleaf"),
        ("Categorieën", "categorieen"),
        ("Release notes 0.1", "release-notes-0-1"),
        ("  Spring -- campaign!  ", "spring-campaign"),
        ("Crème brûlée", "creme-brulee"),
        ("A & B", "a-b"),
    ];
    let inputs = inputs();
    let slugs: Vec<&str> = inputs["slugs"]
        .as_array()
        .expect("slug inputs")
        .iter()
        .map(|value| value.as_str().expect("a string"))
        .collect();
    assert_eq!(
        slugs,
        expected.iter().map(|(input, _)| *input).collect::<Vec<_>>()
    );
    for (input, slug) in expected {
        assert_eq!(oxleaf::site::tree::slugify(input), slug, "{input}");
    }
}

/// The working draft of `leaf.helloOxleaf` (`demo-en`) as `ada` reads it.
async fn hello(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": fixture_id("leaf.helloOxleaf").to_string(), "site": "demo-en" }),
        )
        .await
        .expect("ada reads Hello Oxleaf")
}

/// A paragraph of one text node, with `marks` when there are any.
fn paragraph(text: &str, marks: &[&str]) -> Value {
    let mut node = json!({ "type": "text", "text": text });
    if !marks.is_empty() {
        node["marks"] = marks
            .iter()
            .map(|mark| json!({ "type": mark }))
            .collect::<Vec<_>>()
            .into();
    }
    json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [node] }] })
}

#[laravel::test]
async fn ac_aform_39_the_rich_text_vectors_canonicalize_as_the_server_stores_them() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let inputs = inputs();
    let vectors = inputs["richtext"].as_array().expect("rich text inputs");
    let input = |id: &str| -> Value {
        vectors
            .iter()
            .find(|vector| vector["id"] == id)
            .unwrap_or_else(|| panic!("the vector {id}"))["input"]
            .clone()
    };
    for vector in vectors {
        assert_eq!(vector["profile"], "article.body", "{}", vector["id"]);
    }
    let expected: Vec<(&str, Value)> = vec![
        ("R01", paragraph("ab", &["bold"])),
        ("R02", paragraph("a", &["bold", "italic"])),
        ("R03", paragraph("a", &["bold", "italic"])),
        ("R04", paragraph("a", &[])),
        ("R05", input("R05")),
    ];
    assert_eq!(vectors.len(), expected.len());

    // The canonicalization of a write: `UpdateLeaf` stores the value of `article.body` in its
    // canonical form, which `leaf_get` returns.
    for (id, canonical) in expected {
        let detail = hello(&app).await;
        app.as_user("ada")
            .dispatch_json(
                "leaf_update",
                json!({
                    "leaf": fixture_id("leaf.helloOxleaf").to_string(),
                    "site": "demo-en",
                    "base_version": detail["version"],
                    "fields": { "body": input(id) },
                }),
            )
            .await
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(hello(&app).await["fields"]["body"], canonical, "{id}");
    }
}
