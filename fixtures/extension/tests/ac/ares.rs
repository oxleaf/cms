//! The shop's resource description, its screens, their loader and the admin version.

use oxleaf::action::ReadRegistry;
use oxleaf::auth::CreateToken;
use oxleaf::testing::Db;
use oxleaf::testing::faults::Fault;
use serde_json::{Value, json};

use crate::support::shop_renamed::ShopRenamed;
use crate::support::{
    create_variant, describe, get, id, page, post, resource, shop, with_extension,
};

/// The members of the columns of a table description, in order.
fn column_members(table: &Value) -> Vec<String> {
    table["columns"]
        .as_array()
        .expect("columns")
        .iter()
        .map(|column| column["member"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[laravel::test]
async fn ac_ares_01_the_shop_resource_as_described() {
    let app = shop().await;

    let described = describe(&app, "ada").await;
    let variants = resource(&described, "shop.variants");

    assert_eq!(variants["namespace"], "shop");
    assert_eq!(variants["scope"], "install");
    assert_eq!(
        variants["paths"],
        json!({ "index": "/shop/variants", "create": null, "detail": "/shop/variants/{id}" })
    );
    assert_eq!(
        variants["screens"],
        json!({ "index": "resource.index", "create": null, "detail": "resource.detail" })
    );
    assert_eq!(variants["needs"], json!(["capability:shop.variants.view"]));
    assert_eq!(variants["fault"], "resource.load");
    assert_eq!(variants["index"]["read"], "shop_variant_list");
    assert_eq!(
        column_members(&variants["index"]),
        ["sku", "label", "price", "active", "updated_at"]
    );
    assert_eq!(variants["create"]["action"], "shop_variant_create");
    assert_eq!(variants["create"]["layout"], "dialog");
    assert_eq!(variants["detail"]["read"], "shop_variant_get");
}

#[laravel::test]
async fn ac_ares_02_row_controls_carry_the_needs_of_their_actions() {
    let app = shop().await;

    let described = describe(&app, "ada").await;
    let controls = resource(&described, "shop.variants")["index"]["row_controls"]
        .as_array()
        .expect("row controls")
        .clone();

    let control = |action: &str| {
        controls
            .iter()
            .find(|control| control["action"] == action)
            .unwrap_or_else(|| panic!("no row control {action}: {controls:#?}"))
            .clone()
    };
    let delete = control("shop_variant_delete");
    let update = control("shop_variant_update");
    assert_eq!(delete["needs"], json!(["capability:shop.variants.manage"]));
    assert_eq!(delete["user_only"], true);
    assert_eq!(update["needs"], json!(["capability:shop.variants.manage"]));
    assert_eq!(update["user_only"], false);
}

#[laravel::test]
async fn the_detail_delete_sends_the_record_and_the_row_delete_the_row() {
    let app = shop().await;

    let described = describe(&app, "ada").await;
    let variants = resource(&described, "shop.variants");
    let delete = |controls: &Value| {
        controls
            .as_array()
            .expect("controls")
            .iter()
            .find(|control| control["action"] == "shop_variant_delete")
            .expect("a delete control")["input"]
            .clone()
    };

    assert_eq!(
        delete(&variants["detail"]["header_controls"]),
        json!({ "variant": { "record": "id" } })
    );
    assert_eq!(
        delete(&variants["index"]["row_controls"]),
        json!({ "variant": { "row": "id" } })
    );
}

#[laravel::test]
async fn ac_ares_08_descriptions_are_no_read_no_command_and_no_tool() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = shop().await;
    let bot = app
        .as_user("ada")
        .dispatch(CreateToken {
            name: "Shop bot".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(json!({ "demo-en": ["view", "edit"] })).expect("scopes"),
        })
        .await
        .expect("ada creates a token")
        .secret;

    let reads: Vec<String> = app
        .resolve::<ReadRegistry>()
        .all()
        .iter()
        .map(|entry| entry.meta.name.to_owned())
        .collect();
    let commands = app.command_names();
    let tools = app.mcp().token(&bot).call("tools/list", json!({})).await;
    let tess = post(
        &app,
        "tess",
        "/admin/api/reads/resource_describe",
        json!({}),
    )
    .await;

    for name in ["resource_describe", "audit_actor_list"] {
        assert!(!reads.contains(&name.to_owned()), "{name}: {reads:?}");
    }
    assert!(reads.contains(&"shop_variant_list".to_owned()), "{reads:?}");
    assert!(
        commands
            .iter()
            .all(|command| !command.contains("resource") && !command.contains("audit-actor")),
        "{commands:?}"
    );
    assert!(
        commands.contains(&"oxleaf:shop-variant:list".to_owned()),
        "{commands:?}"
    );
    let names: Vec<&str> = tools.message["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("a tools list: {:#}", tools.message))
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(!names.contains(&"resource_describe"), "{names:?}");
    assert!(names.contains(&"shop_variant_list"), "{names:?}");
    assert_eq!(tess.status, 200, "{}", tess.text());
}

/// The admin version a session read answers with.
async fn admin_version(app: &oxleaf::testing::TestApp) -> String {
    let read = post(app, "ada", "/admin/api/reads/session_get", json!({})).await;
    assert_eq!(read.status, 200, "{}", read.text());
    read.header("x-oxleaf-admin-version")
        .expect("the admin version header")
        .to_owned()
}

#[laravel::test]
async fn ac_ares_09_a_changed_description_changes_the_schema_part_of_the_admin_version() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let first = with_extension::<fixture_extension::Shop>().build().await;
    let second = with_extension::<ShopRenamed>().build().await;

    let one = admin_version(&first).await;
    let two = admin_version(&second).await;

    let (bundle_one, schema_one) = one.split_once('.').expect("bundle.schema");
    let (bundle_two, schema_two) = two.split_once('.').expect("bundle.schema");
    assert_eq!(bundle_one.len(), 16, "{one}");
    assert_eq!(schema_one.len(), 16, "{one}");
    assert_eq!(bundle_one, bundle_two);
    assert_ne!(schema_one, schema_two);
    let renamed = describe(&second, "ada").await;
    assert_eq!(
        resource(&renamed, "shop.variants")["label"],
        json!({ "text": "Items" })
    );
}

#[laravel::test]
async fn ac_ares_10_the_index_document_of_an_extension_resource() {
    let app = shop().await;

    let document = get(&app, "ada", "/admin/shop/variants").await;

    assert_eq!(document.status, 200, "{}", document.text());
    let state = page(&document);
    assert_eq!(state["view"], "resource.index");
    assert_eq!(state["props"]["resource"], "shop.variants");
    let rows = &state["props"]["data"]["rows"];
    assert_eq!(rows["total"], 0);
    assert_eq!(rows["page"], 1);
    assert_eq!(rows["items"], json!([]));
    let html = document.text();
    let scripts: Vec<&str> = html
        .match_indices("<script")
        .map(|(start, _)| {
            &html[start
                ..html[start..]
                    .find('>')
                    .map_or(html.len(), |end| start + end)]
        })
        .collect();
    let with = |attribute: &str| scripts.iter().filter(|tag| tag.contains(attribute)).count();
    assert_eq!(with("type=\"module\""), 1, "{html}");
    assert_eq!(with("id=\"oxleaf-boot\""), 1, "{html}");
}

/// AC-ARES-11's three variants of `leaf.helloOxleaf`: their identifiers by SKU.
async fn three_variants(app: &oxleaf::testing::TestApp) -> Vec<(String, String)> {
    let mut made = Vec::new();
    for (sku, price, active) in [
        ("HO-RED", 1999, true),
        ("HO-BLUE", 2499, false),
        ("HO-REDX", 999, true),
    ] {
        let variant = create_variant(app, "leaf.helloOxleaf", sku, price, active).await;
        made.push((sku.to_owned(), variant.id));
    }
    made
}

#[laravel::test]
async fn ac_ares_11_the_screen_endpoint_searches_filters_and_sorts_by_the_query() {
    oxleaf::testing::skip_unless_outcome!("inertia-dual", "spa");
    let app = shop().await;
    three_variants(&app).await;

    let screen = post(
        &app,
        "ada",
        "/admin/api/screens/resource.index",
        json!({
            "params": { "namespace": "shop", "resource": "variants" },
            "query": { "q": "red", "sort": "-price", "page": "1", "active": "true", "colour": "x" }
        }),
    )
    .await;

    assert_eq!(screen.status, 200, "{}", screen.text());
    let data = &screen.json()["data"];
    assert_eq!(data["screen"], "resource.index");
    let skus: Vec<&str> = data["props"]["data"]["rows"]["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["sku"].as_str())
        .collect();
    assert_eq!(skus, ["HO-RED", "HO-REDX"]);
}

#[laravel::test]
async fn ac_ares_12_unknown_and_denied_resource_screens() {
    let app = shop().await;
    let zero = "00000000-0000-0000-0000-000000000000";

    let answers = [
        get(&app, "eddie", "/admin/shop/variants").await,
        get(&app, "eddie", &format!("/admin/shop/variants/{zero}")).await,
        get(&app, "ada", "/admin/shop/nope").await,
        get(&app, "ada", "/admin/nope/variants").await,
        get(&app, "ada", "/admin/shop/variants/new").await,
        get(&app, "ada", &format!("/admin/shop/variants/{zero}")).await,
    ];

    let statuses: Vec<u16> = answers.iter().map(|answer| answer.status).collect();
    assert_eq!(statuses, [403, 403, 404, 404, 404, 404]);
    let kinds: Vec<Value> = answers
        .iter()
        .map(|answer| page(answer)["error"]["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            "permission_denied",
            "permission_denied",
            "not_found",
            "not_found",
            "not_found",
            "not_found"
        ]
    );
}

#[laravel::test]
async fn ac_ares_13_the_detail_document_of_a_variant() {
    let app = shop().await;
    let made = three_variants(&app).await;
    let red = &made[0].1;

    let document = get(&app, "ada", &format!("/admin/shop/variants/{red}")).await;

    assert_eq!(document.status, 200, "{}", document.text());
    let state = page(&document);
    assert_eq!(state["view"], "resource.detail");
    let record = &state["props"]["data"]["record"];
    assert_eq!(record["sku"], "HO-RED");
    assert_eq!(record["price"], 1999);
    assert_eq!(record["version"], 1);
    assert_eq!(record["leaf_title"], "Hello Oxleaf");
    assert_eq!(record["leaf"], id(&app, "leaf.helloOxleaf"));
}

#[laravel::test]
async fn ac_ares_14_a_resource_load_fault_fails_one_load() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = shop().await;
    app.faults()
        .set(
            "resource.load",
            Fault {
                status: Some(500),
                delay_ms: None,
                validation_error: None,
            },
            1,
        )
        .expect("a fault on resource.load");

    let first = get(&app, "ada", "/admin/shop/variants").await;
    let second = get(&app, "ada", "/admin/shop/variants").await;

    assert_eq!(first.status, 500, "{}", first.text());
    assert_eq!(page(&first)["error"]["kind"], "internal");
    assert_eq!(second.status, 200, "{}", second.text());
}
