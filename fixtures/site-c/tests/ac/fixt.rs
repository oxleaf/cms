//! FIXT: site C's registration and its seed.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on; they carry no AC ID.

use std::collections::BTreeSet;

use oxleaf::schema::SchemaDescription;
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
