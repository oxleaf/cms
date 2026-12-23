//! Rich text resolution and HTML, and the URL check.

use oxleaf::delivery::richtext::{self, RenderOptions, RichText};
use oxleaf::delivery::{PropValue, PropsBuilder, ResolvedRefs, UrlPolicy, Variant, sanitize_url};
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::render::{assert_cases, asset_id, id, leaf_id, page, read_vectors, site};

fn resolve(stored: &Value) -> RichText {
    richtext::resolve(stored, &ResolvedRefs::default()).expect("a document")
}

fn json_of(doc: &RichText) -> Value {
    serde_json::to_value(doc).expect("serializes")
}

fn html(doc: &RichText) -> String {
    doc.to_html(&RenderOptions::default())
}

fn doc(content: Value) -> Value {
    json!({ "type": "doc", "content": content })
}

fn paragraph(content: Value) -> Value {
    json!({ "type": "paragraph", "content": content })
}

/// A `RichTextDoc`, made by resolving the stored form that gives exactly it.
fn given(stored: Value, resolved: Value) -> RichText {
    let doc = resolve(&stored);
    assert_eq!(json_of(&doc), resolved, "the given document");
    doc
}

/// The references `PropsBuilder` loads on a site for these leaves and assets.
async fn loaded_refs(
    app: &TestApp,
    site_handle: &str,
    leaves: &[&str],
    assets: &[&str],
) -> ResolvedRefs {
    let builder = app.resolve::<PropsBuilder>();
    let site = site(app, site_handle);
    let leaf_ids: Vec<_> = leaves.iter().map(|name| leaf_id(name)).collect();
    let asset_ids: Vec<_> = assets.iter().map(|name| asset_id(name)).collect();
    app.scope(async move || {
        let mut refs = ResolvedRefs::default();
        for leaf in builder
            .leaf_refs(&site, &leaf_ids)
            .await
            .expect("leaf refs")
        {
            refs.leaves.insert(leaf.id, leaf);
        }
        for asset in builder
            .asset_refs(&site, &asset_ids)
            .await
            .expect("asset refs")
        {
            refs.assets.insert(asset.id, asset);
        }
        refs
    })
    .await
}

#[laravel::test]
async fn ac_rtr_01_the_body_of_hello_oxleaf_as_html() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let props = page(&app, "leaf.helloOxleaf", "demo-en", Variant::Live)
        .await
        .expect("props");

    let Some(PropValue::RichText(Some(body))) = props.fields.get("body") else {
        panic!("body is rich text: {:?}", props.fields.get("body"));
    };

    assert_eq!(html(body), "<p>Welcome to Oxleaf.</p>");
}

#[test]
fn ac_rtr_02_one_link_spans_two_text_nodes() {
    let stored_link = json!({ "type": "link", "attrs": { "type": "url", "url": "/contact" } });
    let link =
        json!({ "type": "link", "attrs": { "href": "/contact", "leaf": null, "new_tab": false } });
    let doc = given(
        doc(json!([paragraph(json!([
            { "type": "text", "text": "plain ", "marks": [stored_link] },
            { "type": "text", "text": "bold", "marks": [stored_link, { "type": "bold" }] }
        ]))])),
        doc(json!([paragraph(json!([
            { "type": "text", "text": "plain ", "marks": [link] },
            { "type": "text", "text": "bold", "marks": [link, { "type": "bold" }] }
        ]))])),
    );

    assert_eq!(
        html(&doc),
        r#"<p><a href="/contact">plain <strong>bold</strong></a></p>"#
    );
}

#[test]
fn ac_rtr_03_marks_close_and_reopen_with_a_stack() {
    let content = doc(json!([paragraph(json!([
        { "type": "text", "text": "a", "marks": [{ "type": "bold" }] },
        { "type": "text", "text": "b", "marks": [{ "type": "bold" }, { "type": "italic" }] },
        { "type": "text", "text": "c", "marks": [{ "type": "italic" }] }
    ]))]));
    let doc = given(content.clone(), content);

    assert_eq!(html(&doc), "<p><strong>a<em>b</em></strong><em>c</em></p>");
}

#[test]
fn ac_rtr_04_text_and_attributes_are_escaped() {
    let text = r#"<script>alert("x")</script> & co"#;
    let doc = given(
        doc(json!([paragraph(json!([{ "type": "text", "text": text,
            "marks": [{ "type": "link", "attrs": { "type": "url", "url": "/a?b=\"c\"&d" } }] }]))])),
        doc(json!([paragraph(json!([{ "type": "text", "text": text,
            "marks": [{ "type": "link", "attrs": { "href": "/a?b=\"c\"&d", "leaf": null, "new_tab": false } }] }]))])),
    );

    assert_eq!(
        html(&doc),
        r#"<p><a href="/a?b=&quot;c&quot;&amp;d">&lt;script&gt;alert("x")&lt;/script&gt; &amp; co</a></p>"#
    );
}

#[test]
fn ac_rtr_05_block_nodes_render_with_their_attributes() {
    let text = |text: &str| json!({ "type": "text", "text": text });
    let item = |text_value: &str| json!({ "type": "listItem", "content": [paragraph(json!([text(text_value)]))] });
    let content = doc(json!([
        { "type": "heading", "attrs": { "level": 2 }, "content": [text("T")] },
        { "type": "blockquote", "content": [paragraph(json!([text("q")]))] },
        { "type": "bulletList", "content": [item("a")] },
        { "type": "orderedList", "attrs": { "start": 3 }, "content": [item("b")] },
        { "type": "codeBlock", "attrs": { "language": "rust" }, "content": [text("a < b")] },
        { "type": "horizontalRule" },
        paragraph(json!([text("x"), { "type": "hardBreak" }, text("y")]))
    ]));
    let doc = given(content.clone(), content);

    assert_eq!(
        html(&doc),
        r#"<h2>T</h2><blockquote><p>q</p></blockquote><ul><li><p>a</p></li></ul><ol start="3"><li><p>b</p></li></ol><pre><code class="language-rust">a &lt; b</code></pre><hr><p>x<br>y</p>"#
    );
}

#[test]
fn ac_rtr_06_a_table_renders_spans_above_one_only() {
    let cell = |kind: &str, colspan: u32, text: &str| {
        json!({ "type": kind, "attrs": { "colspan": colspan, "rowspan": 1 },
                "content": [paragraph(json!([{ "type": "text", "text": text }]))] })
    };
    let content = doc(json!([{ "type": "table", "content": [
        { "type": "tableRow", "content": [cell("tableHeader", 2, "H")] },
        { "type": "tableRow", "content": [cell("tableCell", 1, "a"), cell("tableCell", 1, "b")] }
    ] }]));
    let doc = given(content.clone(), content);

    assert_eq!(
        html(&doc),
        r#"<table><tbody><tr><th colspan="2"><p>H</p></th></tr><tr><td><p>a</p></td><td><p>b</p></td></tr></tbody></table>"#
    );
}

#[laravel::test]
async fn ac_rtr_07_an_image_renders_with_a_transform_or_its_original() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let refs = loaded_refs(&app, "demo-en", &[], &["asset.heroMountains"]).await;
    let stored = doc(json!([{ "type": "image", "attrs": { "asset": id("asset.heroMountains") } }]));

    let doc = richtext::resolve(&stored, &refs).expect("a document");
    let with_card = doc.to_html(&RenderOptions {
        image_transform: Some("card".to_owned()),
    });
    let original = html(&doc);

    let asset =
        serde_json::to_value(&refs.assets[&asset_id("asset.heroMountains")]).expect("asset");
    let card = &asset["transforms"]["card"];
    let sources = card["sources"].as_array().expect("sources");
    let srcset = sources.last().expect("a fallback")["srcset"]
        .as_str()
        .expect("srcset");
    assert_eq!(card["width"], 600);
    assert_eq!(card["height"], 400);
    assert_eq!(
        with_card,
        format!(
            r#"<img src="{}" srcset="{}" width="600" height="400" alt="Snowy mountains at sunrise" loading="lazy">"#,
            card["src"].as_str().expect("src"),
            srcset
        )
    );
    assert_eq!(
        original,
        format!(
            r#"<img src="{}" width="2400" height="1600" alt="Snowy mountains at sunrise" loading="lazy">"#,
            asset["url"].as_str().expect("url")
        )
    );
}

#[test]
fn ac_rtr_08_a_new_tab_link_gets_target_and_rel() {
    let doc = given(
        doc(json!([paragraph(
            json!([{ "type": "text", "text": "x", "marks": [
            { "type": "link", "attrs": { "type": "url", "url": "https://example.com", "new_tab": true } }
        ] }])
        )])),
        doc(json!([paragraph(
            json!([{ "type": "text", "text": "x", "marks": [
            { "type": "link", "attrs": { "href": "https://example.com", "leaf": null, "new_tab": true } }
        ] }])
        )])),
    );

    assert_eq!(
        html(&doc),
        r#"<p><a href="https://example.com" target="_blank" rel="noopener noreferrer">x</a></p>"#
    );
}

#[test]
fn ac_rtr_09_empty_documents_and_paragraphs() {
    let empty = given(json!({ "type": "doc" }), json!({ "type": "doc" }));
    let empty_paragraph = given(
        doc(json!([{ "type": "paragraph" }])),
        doc(json!([{ "type": "paragraph" }])),
    );

    assert_eq!(html(&empty), "");
    assert_eq!(html(&empty_paragraph), "<p></p>");
    assert!(empty.is_empty());
    assert!(!empty_paragraph.is_empty());
}

#[laravel::test]
async fn ac_rtr_10_a_link_to_a_draft_loses_its_mark() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let refs = loaded_refs(&app, "demo-en", &["leaf.contact"], &[]).await;
    let stored = doc(json!([paragraph(json!([
        { "type": "text", "text": "See " },
        { "type": "text", "text": "Contact", "marks": [
            { "type": "link", "attrs": { "type": "page", "leaf": id("leaf.contact") } }
        ] },
        { "type": "text", "text": " now" }
    ]))]));

    let doc = richtext::resolve(&stored, &refs).expect("a document");

    assert_eq!(
        json_of(&doc)["content"][0]["content"],
        json!([{ "type": "text", "text": "See Contact now" }])
    );
}

#[laravel::test]
async fn ac_rtr_11_an_internal_link_resolves_per_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let stored = doc(json!([paragraph(
        json!([{ "type": "text", "text": "About", "marks": [
        { "type": "link", "attrs": { "type": "page", "leaf": id("leaf.about") } }
    ] }])
    )]));

    for (site, href) in [("demo-en", "/about"), ("demo-nl", "/nl/over-ons")] {
        let refs = loaded_refs(&app, site, &["leaf.about"], &[]).await;
        let doc = richtext::resolve(&stored, &refs).expect("a document");

        assert_eq!(
            json_of(&doc)["content"][0]["content"][0]["marks"],
            json!([{ "type": "link", "attrs": { "href": href, "leaf": id("leaf.about"), "new_tab": false } }]),
            "{site}"
        );
    }
}

#[test]
fn ac_rtr_12_unsafe_link_urls_lose_their_marks() {
    let url_link = |url: &str| json!({ "type": "link", "attrs": { "type": "url", "url": url } });
    let texts = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let marks = [
        url_link("javascript:alert(1)"),
        url_link(" JaVa\tScRiPt:alert(1)"),
        url_link("data:text/html,x"),
        url_link("//evil.example"),
        url_link("https://example.com/a"),
        url_link("mailto:a@example.com"),
        json!({ "type": "link", "attrs": { "type": "email", "email": "b@example.com" } }),
        json!({ "type": "link", "attrs": { "type": "phone", "phone": "+31 20 123 4567" } }),
    ];
    let nodes: Vec<Value> = texts
        .iter()
        .zip(marks)
        .map(|(text, mark)| json!({ "type": "text", "text": text, "marks": [mark] }))
        .collect();

    let resolved = json_of(&resolve(&doc(json!([paragraph(Value::Array(nodes))]))));

    let link = |href: &str| json!([{ "type": "link", "attrs": { "href": href, "leaf": null, "new_tab": false } }]);
    assert_eq!(
        resolved["content"][0]["content"],
        json!([
            { "type": "text", "text": "abcd" },
            { "type": "text", "text": "e", "marks": link("https://example.com/a") },
            { "type": "text", "text": "f", "marks": link("mailto:a@example.com") },
            { "type": "text", "text": "g", "marks": link("mailto:b@example.com") },
            { "type": "text", "text": "h", "marks": link("tel:+31201234567") }
        ])
    );
}

#[test]
fn ac_rtr_13_unknown_nodes_marks_and_attributes_are_dropped() {
    let stored = doc(json!([
        { "type": "iframe", "attrs": { "src": "https://evil.example" }, "content": [
            paragraph(json!([{ "type": "text", "text": "in" }]))
        ] },
        { "type": "widget" },
        { "type": "paragraph", "attrs": { "onclick": "x()", "style": "color:red", "class": "c" }, "content": [
            { "type": "text", "text": "t", "marks": [{ "type": "sparkle" }, { "type": "bold" }] }
        ] }
    ]));

    let resolved = json_of(&resolve(&stored));

    assert_eq!(
        resolved,
        doc(json!([
            paragraph(json!([{ "type": "text", "text": "in" }])),
            paragraph(json!([{ "type": "text", "text": "t", "marks": [{ "type": "bold" }] }]))
        ]))
    );
    let text = resolved.to_string();
    for word in ["iframe", "widget", "sparkle", "onclick", "style", "class"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
}

#[test]
fn ac_rtr_14_attributes_are_coerced() {
    let text = |text: &str| json!([{ "type": "text", "text": text }]);
    let stored = doc(json!([
        { "type": "heading", "attrs": { "level": 9 }, "content": text("a") },
        { "type": "heading", "attrs": { "level": 0 }, "content": text("b") },
        { "type": "heading", "attrs": { "level": "x" }, "content": text("c") },
        { "type": "orderedList", "attrs": { "start": 0 }, "content": [
            { "type": "listItem", "content": [paragraph(text("d"))] }
        ] },
        { "type": "table", "content": [{ "type": "tableRow", "content": [
            { "type": "tableCell", "attrs": { "colspan": -1, "rowspan": 5000 }, "content": [paragraph(text("e"))] }
        ] }] },
        { "type": "codeBlock", "attrs": { "language": "\"><script>" }, "content": text("f") }
    ]));

    let resolved = json_of(&resolve(&stored));

    let content = &resolved["content"];
    assert_eq!(content[0]["attrs"]["level"], 6);
    assert_eq!(content[1]["attrs"]["level"], 1);
    assert_eq!(content[2]["attrs"]["level"], 2);
    assert_eq!(content[3]["attrs"]["start"], 1);
    let cell = &content[4]["content"][0]["content"][0];
    assert_eq!(cell["attrs"], json!({ "colspan": 1, "rowspan": 1 }));
    assert_eq!(content[5]["attrs"], json!({ "language": null }));
}

#[test]
fn ac_rtr_16_nesting_deeper_than_32_levels_is_dropped() {
    let mut node = paragraph(json!([{ "type": "text", "text": "deep" }]));
    for _ in 0..40 {
        node = json!({ "type": "blockquote", "content": [node] });
    }

    let resolved = json_of(&resolve(&doc(json!([node]))));

    let mut depth = 0;
    let mut current = &resolved;
    while let Some(child) = current.get("content").and_then(|content| content.get(0)) {
        depth += 1;
        current = child;
    }
    assert_eq!(depth, 32);
    assert!(!resolved.to_string().contains("deep"));
}

#[test]
fn ac_rtr_17_only_a_doc_resolves() {
    let refs = ResolvedRefs::default();

    assert!(richtext::resolve(&Value::Null, &refs).is_none());
    assert!(richtext::resolve(&json!("text"), &refs).is_none());
    assert!(richtext::resolve(&json!({ "type": "paragraph" }), &refs).is_none());
    let empty = richtext::resolve(&json!({ "type": "doc" }), &refs).expect("a document");
    assert!(empty.is_empty());
}

#[test]
fn ac_rtr_18_misplaced_nodes_are_unwrapped_or_dropped() {
    let stored = doc(json!([
        { "type": "text", "text": "loose" },
        paragraph(json!([paragraph(json!([{ "type": "text", "text": "inner" }]))])),
        { "type": "bulletList", "content": [paragraph(json!([{ "type": "text", "text": "p" }]))] }
    ]));

    let resolved = json_of(&resolve(&stored));

    assert_eq!(
        resolved,
        doc(json!([
            paragraph(json!([{ "type": "text", "text": "inner" }])),
            { "type": "bulletList" }
        ]))
    );
}

#[test]
fn ac_rtr_19_duplicate_marks_and_empty_text_go_and_texts_merge() {
    let stored = doc(json!([paragraph(json!([
        { "type": "text", "text": "a", "marks": [{ "type": "bold" }, { "type": "bold" }] },
        { "type": "text", "text": "" },
        { "type": "text", "text": "b", "marks": [{ "type": "bold" }] }
    ]))]));

    let resolved = json_of(&resolve(&stored));

    assert_eq!(
        resolved["content"][0]["content"],
        json!([{ "type": "text", "text": "ab", "marks": [{ "type": "bold" }] }])
    );
}

#[test]
fn ac_rtr_20_resolve_and_to_html_give_the_shared_vectors() {
    let cases = read_vectors("rich-text.json");
    assert_cases(
        &cases,
        &[
            "paragraph",
            "all-marks",
            "link-spanning-text-nodes",
            "mark-reopened",
            "headings",
            "lists",
            "blockquote",
            "code-block",
            "hard-break-and-rule",
            "table",
            "image-original",
            "image-transform",
            "image-inline-with-link",
            "internal-link-resolved",
            "internal-link-missing",
            "external-link-new-tab",
            "asset-page-anchor-marks",
            "bad-scheme-link",
            "unknown-node-unwrapped",
            "unknown-mark-dropped",
            "misplaced-nodes",
            "attribute-coercion",
            "escaping",
            "empty-doc",
            "embed",
        ],
    );
    for case in &cases {
        let refs: ResolvedRefs = serde_json::from_value(case["refs"].clone()).expect("refs");
        let doc = richtext::resolve(&case["stored"], &refs)
            .unwrap_or_else(|| panic!("case {} resolves", case["name"]));
        let options = RenderOptions {
            image_transform: case["image_transform"].as_str().map(str::to_owned),
        };

        assert_eq!(json_of(&doc), case["resolved"], "case {}", case["name"]);
        // A video: each renderer has its own player.
        if case["html"].is_null() {
            continue;
        }
        assert_eq!(
            doc.to_html(&options),
            case["html"].as_str().unwrap_or_default(),
            "case {}",
            case["name"]
        );
    }
}

#[test]
fn ac_rtr_21_sanitize_url_gives_the_shared_vectors() {
    let cases = read_vectors("urls.json");
    let policies: Vec<&str> = cases
        .iter()
        .filter_map(|case| case["policy"].as_str())
        .collect();
    assert!(policies.contains(&"link") && policies.contains(&"web"));
    assert!(cases.len() >= 18, "{} cases", cases.len());

    for case in &cases {
        let url = case["url"].as_str().expect("a url");
        let policy = match case["policy"].as_str() {
            Some("link") => UrlPolicy::Link,
            Some("web") => UrlPolicy::Web,
            other => panic!("unknown policy {other:?}"),
        };

        let sanitized = sanitize_url(url, policy);

        assert_eq!(
            sanitized.map_or(Value::Null, Value::from),
            case["expected"],
            "{url:?} with {policy:?}"
        );
    }
}

#[laravel::test]
async fn ac_rtr_15_an_image_of_a_trashed_asset_or_a_document_is_dropped() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let refs = loaded_refs(
        &app,
        "demo-en",
        &[],
        &["asset.teamAda", "asset.oldBanner", "asset.priceList"],
    )
    .await;
    let stored = doc(json!([
        { "type": "image", "attrs": { "asset": id("asset.teamAda") } },
        { "type": "image", "attrs": { "asset": id("asset.oldBanner") } },
        { "type": "image", "attrs": { "asset": id("asset.priceList") } },
    ]));

    let resolved = json_of(&richtext::resolve(&stored, &refs).expect("a document"));

    let images: Vec<&Value> = resolved["content"]
        .as_array()
        .expect("content")
        .iter()
        .filter(|node| node["type"] == "image")
        .collect();
    assert_eq!(images.len(), 1, "{resolved:#}");
    assert_eq!(images[0]["attrs"]["asset"]["id"], id("asset.teamAda"));
}

#[test]
fn ac_rtr_22_a_video_without_a_player_is_a_link_to_its_page() {
    let embed = |members: Value| {
        let mut embed = json!({
            "provider": "vimeo", "id": "76979871", "url": "https://vimeo.com/76979871", "title": ""
        });
        for (name, value) in members.as_object().expect("members") {
            embed[name] = value.clone();
        }
        json!({ "type": "embed", "attrs": embed })
    };
    let stored = doc(json!([
        embed(json!({ "title": "A <b>", "caption": "C & D" })),
        embed(json!({})),
        embed(json!({ "url": "javascript:alert(1)" }))
    ]));

    let html = resolve(&stored).to_html(&RenderOptions::default());

    assert_eq!(
        html,
        "<figure><p><a href=\"https://vimeo.com/76979871\">A &lt;b&gt;</a></p>\
         <figcaption>C &amp; D</figcaption></figure>\
         <p><a href=\"https://vimeo.com/76979871\">https://vimeo.com/76979871</a></p>"
    );
}
