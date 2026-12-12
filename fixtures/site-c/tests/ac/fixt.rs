//! FIXT: site C's registration and its seed.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on; they carry no AC ID.

use std::collections::BTreeSet;

use oxleaf::schema::SchemaDescription;
use oxleaf::testing::{HtmlPage, TestApp};
use serde_json::{Value, json};

use crate::support::{FIELD_TYPES, casey, fields, leaf, seeded, site_c};

/// The handles of the items of a JSON array.
fn handles(items: &Value) -> Vec<&str> {
    items
        .as_array()
        .unwrap_or_else(|| panic!("not an array: {items}"))
        .iter()
        .map(|item| item["handle"].as_str().expect("a handle"))
        .collect()
}

#[laravel::test]
async fn ac_fixt_19_the_registration_has_the_shape_of_site_c() {
    let app = seeded().await;

    let description = app.resolve::<SchemaDescription>().to_value();
    let view = casey(&app)
        .read_json("schema_describe", json!({}))
        .await
        .expect("casey describes the schema");

    let content_types = description["content_types"].as_array().expect("an array");
    assert_eq!(
        content_types.len(),
        19,
        "{:?}",
        handles(&description["content_types"])
    );
    let routable = content_types
        .iter()
        .filter(|content_type| content_type["routable"] == true)
        .count();
    assert_eq!((routable, content_types.len() - routable), (13, 6));
    assert_eq!(
        description["blocks"].as_array().expect("an array").len(),
        20,
        "{:?}",
        handles(&description["blocks"])
    );

    let groups = view["site_groups"].as_array().expect("site groups");
    assert_eq!(handles(&view["site_groups"]), ["north", "south"]);
    for group in groups {
        let handle = group["handle"].as_str().expect("a handle");
        assert_eq!(
            group["sites"].as_array().expect("sites").len(),
            2,
            "{handle}"
        );
        assert_eq!(
            group["panels"].as_array().expect("panels").len(),
            13,
            "{handle}"
        );
        assert_eq!(
            app.resolve::<SchemaDescription>().panels(handle).len(),
            13,
            "{handle}"
        );
    }
    assert_eq!(handles(&groups[0]["sites"]), ["north-main", "north-pro"]);
    assert_eq!(handles(&groups[1]["sites"]), ["south-main", "south-pro"]);

    let all = fields(&description);
    let types: BTreeSet<&str> = all.iter().map(|(_, _, kind)| kind.as_str()).collect();
    assert_eq!(types, FIELD_TYPES.into_iter().collect::<BTreeSet<_>>());
    let distinct: BTreeSet<&str> = all.iter().map(|(_, field, _)| field.as_str()).collect();
    assert!(
        distinct.len() >= 33,
        "{} field handles: {distinct:?}",
        distinct.len()
    );
}

#[laravel::test]
async fn ac_fixt_20_the_binary_loads_the_seed_into_an_empty_database() {
    let app = site_c().await;

    let loaded = app
        .bin("site-c")
        .args(&["oxleaf:fixture:load", "site-c"])
        .run()
        .await;
    let stats = app
        .bin("site-c")
        .args(&["oxleaf:storage:stats"])
        .run()
        .await;

    assert_eq!(loaded.exit_code, 0, "{loaded:?}");
    assert!(
        loaded
            .stdout
            .lines()
            .any(|line| line == "loaded site-c: 76 leaves, 3 assets, 1 users"),
        "{loaded:?}"
    );
    assert_eq!(stats.exit_code, 0, "{stats:?}");
    let stats: Value = serde_json::from_str(stats.stdout.trim_end()).expect("one JSON object");
    assert_eq!(stats["leaves"], 76, "{stats}");
    assert_eq!(stats["leaves_in_trash"], 0, "{stats}");
    assert_eq!(stats["live"]["count"], 100, "{stats}");
}

#[laravel::test]
async fn ac_fixt_23_the_panels_list_the_seed_in_their_order() {
    let app = seeded().await;
    let casey = casey(&app);

    let news = casey
        .read_json(
            "leaf_list",
            json!({ "site": "north-main", "panel": "news" }),
        )
        .await
        .expect("casey lists the news");
    let products = casey
        .read_json(
            "tree_list",
            json!({ "site": "south-main", "panel": "products", "parent": leaf("south", "products") }),
        )
        .await
        .expect("casey lists the products' root");

    let ids = |page: &Value| -> Vec<Value> {
        page["items"]
            .as_array()
            .unwrap_or_else(|| panic!("no items: {page}"))
            .iter()
            .map(|item| item["leaf"].clone())
            .collect()
    };
    assert_eq!(
        ids(&news),
        [
            leaf("north", "news-3"),
            leaf("north", "news-2"),
            leaf("north", "news-1")
        ],
        "{news:#}"
    );
    assert_eq!(
        ids(&products),
        [leaf("south", "cat-a"), leaf("south", "cat-b")],
        "{products:#}"
    );
}

#[laravel::test]
async fn the_seed_leaves_every_index_current_and_ends_at_its_now() {
    let app = seeded().await;

    let check = app.command(&["oxleaf:index:rebuild", "--check"]).await;

    assert_eq!(check.exit_code, 0, "{check:?}");
    assert_eq!(
        app.clock().now(),
        oxleaf::testing::FIXTURE_NOW.parse().expect("a time")
    );
}

#[laravel::test]
async fn every_document_of_the_seed_reads_without_a_problem() {
    let app = seeded().await;
    let casey = casey(&app);

    for group in ["north", "south"] {
        for site in ["main", "pro"] {
            let site = format!("{group}-{site}");
            let mut parents = vec![Value::Null];
            let mut seen = 0;
            while let Some(parent) = parents.pop() {
                for root in ["routable", "data"] {
                    if !parent.is_null() && root == "data" {
                        continue;
                    }
                    let input = if parent.is_null() {
                        json!({ "site": site, "root": root })
                    } else {
                        json!({ "site": site, "parent": parent })
                    };
                    let page = casey
                        .read_json("tree_list", input)
                        .await
                        .expect("tree_list");
                    for item in page["items"].as_array().expect("items") {
                        parents.push(item["leaf"].clone());
                        if item["status"] == "disabled" {
                            continue;
                        }
                        seen += 1;
                        let detail = casey
                            .read_json("leaf_get", json!({ "leaf": item["leaf"], "site": site }))
                            .await
                            .expect("leaf_get");
                        assert_eq!(detail["problems"], json!([]), "{site}: {detail:#}");
                    }
                }
            }
            let expected = if site.ends_with("-main") { 38 } else { 13 };
            assert_eq!(seen, expected, "{site}");
        }
    }
}

/// The four sites of the seed.
const SITES: [&str; 4] = ["north-main", "north-pro", "south-main", "south-pro"];

/// The 20 block handles of the registration.
const BLOCKS: [&str; 20] = [
    "hero",
    "text",
    "image",
    "gallery",
    "video-embed",
    "quote",
    "call-to-action",
    "button-row",
    "button",
    "columns",
    "column",
    "accordion",
    "accordion-item",
    "card-grid",
    "product-highlight",
    "location-map",
    "faq-list",
    "table",
    "downloads",
    "usp-bar",
];

/// Every routable leaf that is published on `site`, as `tree_list` gives it to `casey`: its path
/// within the site and its title.
async fn published_pages(app: &TestApp, site: &str) -> Vec<(String, String)> {
    let casey = casey(app);
    let mut pages = Vec::new();
    let mut parents = vec![Value::Null];
    while let Some(parent) = parents.pop() {
        let input = if parent.is_null() {
            json!({ "site": site, "root": "routable" })
        } else {
            json!({ "site": site, "parent": parent })
        };
        let page = casey
            .read_json("tree_list", input)
            .await
            .expect("tree_list");
        for item in page["items"].as_array().expect("items") {
            parents.push(item["leaf"].clone());
            let published = matches!(item["status"].as_str(), Some("published" | "changed"));
            if published && !item["url"].is_null() {
                pages.push((
                    item["path"].as_str().expect("a path").to_owned(),
                    item["title"].as_str().expect("a title").to_owned(),
                ));
            }
        }
    }
    pages.sort();
    pages
}

/// The text of the only `h1` of a page; fails when there is not exactly one.
fn only_heading(html: &str, what: &str) -> String {
    let page = HtmlPage::parse(html);
    let headings = page.all("h1");
    assert_eq!(headings.len(), 1, "{what}: one h1 in {html}");
    page.text(headings[0])
}

#[laravel::test]
async fn ac_fixt_21_every_published_leaf_renders_with_its_title() {
    let app = seeded().await;
    let mut answered = 0;

    for site in SITES {
        let pages = published_pages(&app, site).await;
        let expected = if site.ends_with("-main") { 25 } else { 10 };
        assert_eq!(pages.len(), expected, "{site}: {pages:?}");
        for (path, title) in pages {
            let response = app.request("GET", &path).site(site).send().await;
            assert_eq!(response.status, 200, "{site} {path}: {}", response.text());
            assert_eq!(
                only_heading(&response.text(), &format!("{site} {path}")),
                title,
                "{site} {path}"
            );
            answered += 1;
        }
    }
    assert_eq!(answered, 70);

    let home = app.request("GET", "/").site("north-main").send().await;
    assert_eq!(home.status, 200, "{}", home.text());
    let html = home.text();
    let page = HtmlPage::parse(&html);
    let handles: BTreeSet<&str> = page
        .with_attr("data-oxleaf-block")
        .into_iter()
        .filter_map(|element| element.attr("data-oxleaf-block"))
        .collect();
    assert_eq!(
        handles,
        BLOCKS.into_iter().collect::<BTreeSet<_>>(),
        "{html}"
    );
    assert!(!page.all("table").is_empty(), "{html}");
    let title = casey(&app)
        .read_json(
            "leaf_get",
            json!({ "leaf": leaf("north", "home"), "site": "north-main" }),
        )
        .await
        .expect("casey reads the home page");
    assert_eq!(
        only_heading(&html, "the home of north-main"),
        title["title"].as_str().expect("a title"),
        "{title:#}"
    );
}

#[laravel::test]
async fn ac_fixt_22_disabled_and_unpublished_paths_are_not_found_per_site() {
    let app = seeded().await;
    let south_pro = published_pages(&app, "south-pro").await;
    let p1 = south_pro
        .iter()
        .find(|(path, _)| path == "/products/category-a/product-1")
        .map(|(_, title)| title.clone())
        .unwrap_or_else(|| panic!("product 1 is published on south-pro: {south_pro:?}"));

    let news = app.request("GET", "/news").site("north-pro").send().await;
    let campaign = app
        .request("GET", "/campaign")
        .site("north-main")
        .send()
        .await;
    let product = app
        .request("GET", "/products/category-a/product-1")
        .host("pro.south.localhost:8000")
        .send()
        .await;

    assert_eq!(news.status, 404, "{}", news.text());
    assert_eq!(campaign.status, 404, "{}", campaign.text());
    assert_eq!(product.status, 200, "{}", product.text());
    assert_eq!(only_heading(&product.text(), "product 1 on south-pro"), p1);
    let detail = casey(&app)
        .read_json(
            "leaf_get",
            json!({ "leaf": leaf("south", "p1"), "site": "south-pro" }),
        )
        .await
        .expect("casey reads product 1");
    assert_eq!(detail["title"], p1.as_str(), "{detail:#}");
}
