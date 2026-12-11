//! The extension in the admin's data: its sidebar group, the site's override, its labels and its
//! MCP tools.

use oxleaf::auth::CreateToken;
use serde_json::{Value, json};

use crate::support::zeta::Zeta;
use crate::support::{ada_in_dutch, describe, get, resource, shop, shop_with};

/// The namespaces of `data.nav`, in order.
fn nav_namespaces(described: &Value) -> Vec<String> {
    described["nav"]
        .as_array()
        .expect("nav")
        .iter()
        .map(|group| group["namespace"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[laravel::test]
async fn ac_aext_01_the_shop_has_one_sidebar_group_with_its_resource() {
    let app = shop().await;

    let described = describe(&app, "ada").await;

    assert_eq!(
        described["extensions"],
        json!([{ "namespace": "shop", "label": { "text": "Shop" } }])
    );
    assert_eq!(
        described["nav"],
        json!([{
            "namespace": "shop",
            "heading": { "text": "Shop" },
            "items": [{ "resource": "shop.variants", "label": { "text": "Variants" }, "path": "/shop/variants" }]
        }])
    );
}

#[laravel::test]
async fn ac_aext_02_the_group_follows_the_admin_language() {
    let app = shop().await;
    ada_in_dutch(&app).await;

    let described = describe(&app, "ada").await;

    assert_eq!(described["nav"][0]["heading"], json!({ "text": "Winkel" }));
    assert_eq!(
        described["nav"][0]["items"][0]["label"],
        json!({ "text": "Varianten" })
    );
}

#[laravel::test]
async fn ac_aext_03_a_user_without_the_capability_sees_no_group() {
    let app = shop().await;

    let described = describe(&app, "eddie").await;

    assert_eq!(described["nav"], json!([]));
    assert!(
        described["resources"]
            .as_array()
            .expect("resources")
            .iter()
            .all(|entry| entry["handle"] != "shop.variants"),
        "{described:#}"
    );
    assert_eq!(
        described["extensions"],
        json!([{ "namespace": "shop", "label": { "text": "Shop" } }])
    );
}

#[laravel::test]
async fn ac_aext_04_a_hidden_group_leaves_the_sidebar_only() {
    let app = shop_with(|ox| {
        ox.navigation(|nav| {
            nav.hide("shop");
        });
    })
    .build()
    .await;

    let described = describe(&app, "ada").await;
    let document = get(&app, "ada", "/admin/shop/variants").await;

    assert_eq!(described["nav"], json!([]));
    assert_eq!(
        resource(&described, "shop.variants")["handle"],
        "shop.variants"
    );
    assert_eq!(document.status, 200, "{}", document.text());
}

#[laravel::test]
async fn ac_aext_05_groups_follow_registration_unless_the_site_orders_them() {
    let registered = shop_with(|ox| {
        ox.extension::<Zeta>();
    })
    .build()
    .await;
    let ordered = shop_with(|ox| {
        ox.extension::<Zeta>();
        ox.navigation(|nav| {
            nav.order(["zeta"]);
        });
    })
    .build()
    .await;

    let first = describe(&registered, "ada").await;
    let second = describe(&ordered, "ada").await;

    assert_eq!(nav_namespaces(&first), ["shop", "zeta"]);
    assert_eq!(nav_namespaces(&second), ["zeta", "shop"]);
}

#[laravel::test]
async fn ac_aext_06_an_unknown_namespace_in_the_navigation_stops_the_boot() {
    let hidden = shop_with(|ox| {
        ox.navigation(|nav| {
            nav.hide("forms");
        });
    })
    .try_build()
    .await;
    let ordered = shop_with(|ox| {
        ox.navigation(|nav| {
            nav.order(["shop", "nope"]);
        });
    })
    .try_build()
    .await;

    let hidden = hidden.err().expect("the first boot fails").message;
    let ordered = ordered.err().expect("the second boot fails").message;
    assert!(
        hidden.contains("unknown namespace in navigation: forms"),
        "{hidden}"
    );
    assert!(
        ordered.contains("unknown namespace in navigation: nope"),
        "{ordered}"
    );
}

#[laravel::test]
async fn ac_aext_09_the_labels_of_every_extension_key_resolve_on_the_server() {
    let app = shop().await;

    let english = describe(&app, "ada").await;
    let eddie = describe(&app, "eddie").await;
    ada_in_dutch(&app).await;
    let dutch = describe(&app, "ada").await;

    let labels = &english["labels"];
    assert_eq!(
        labels["capabilities"]["shop.variants.manage"],
        json!({ "text": "Manage variants" })
    );
    assert_eq!(
        labels["audit_codes"]["shop.variant_created"],
        json!({ "text": "Created variant" })
    );
    assert_eq!(
        labels["target_kinds"]["shop.variant"],
        json!({ "text": "Variant" })
    );
    assert_eq!(
        labels["messages"]["shop.sku.taken"],
        json!({ "text": "This SKU is already used." })
    );
    let labels = &dutch["labels"];
    assert_eq!(
        labels["capabilities"]["shop.variants.manage"],
        json!({ "text": "Varianten beheren" })
    );
    assert_eq!(
        labels["audit_codes"]["shop.variant_created"],
        json!({ "text": "Variant toegevoegd" })
    );
    assert_eq!(
        labels["target_kinds"]["shop.variant"],
        json!({ "text": "Variant" })
    );
    assert_eq!(
        labels["messages"]["shop.sku.taken"],
        json!({ "text": "Deze SKU is al in gebruik." })
    );
    assert_eq!(eddie["labels"], english["labels"]);
}

/// The tools of a `tools/list` answer.
fn tools(message: &Value) -> Vec<Value> {
    message["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("a tools list: {message:#}"))
        .clone()
}

fn tool_names(tools: &[Value]) -> Vec<String> {
    tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[laravel::test]
async fn ac_aext_15_tokens_list_the_shop_tools_their_scopes_carry() {
    let app = shop().await;
    let token = async |name: &str, scopes: Value| {
        app.as_user("ada")
            .dispatch(CreateToken {
                name: name.to_owned(),
                expires_in_days: None,
                scopes: serde_json::from_value(scopes).expect("scopes"),
            })
            .await
            .expect("ada creates a token")
            .secret
    };
    let bot = token("Shop bot", json!({ "demo-en": ["view", "edit"] })).await;
    let reader = token("Shop reader", json!({ "demo-en": ["view"] })).await;

    let bot_tools = tools(
        &app.mcp()
            .token(&bot)
            .call("tools/list", json!({}))
            .await
            .message,
    );
    let reader_tools = tools(
        &app.mcp()
            .token(&reader)
            .call("tools/list", json!({}))
            .await
            .message,
    );

    let bot_names = tool_names(&bot_tools);
    for name in [
        "shop_variant_create",
        "shop_variant_update",
        "shop_variant_list",
        "shop_variant_get",
    ] {
        assert!(
            bot_names.contains(&name.to_owned()),
            "{name}: {bot_names:?}"
        );
    }
    let reader_names = tool_names(&reader_tools);
    for name in ["shop_variant_list", "shop_variant_get"] {
        assert!(
            reader_names.contains(&name.to_owned()),
            "{name}: {reader_names:?}"
        );
    }
    assert!(!reader_names.contains(&"shop_variant_create".to_owned()));
    assert!(!bot_names.contains(&"shop_variant_delete".to_owned()));
    assert!(!reader_names.contains(&"shop_variant_delete".to_owned()));
    let structs = [
        ("shop_variant_create", "CreateVariant"),
        ("shop_variant_update", "UpdateVariant"),
        ("shop_variant_delete", "DeleteVariant"),
    ];
    for tool in bot_tools.iter().chain(&reader_tools) {
        let name = tool["name"].as_str().unwrap_or_default();
        if let Some((_, expected)) = structs.iter().find(|(wire, _)| *wire == name) {
            assert_eq!(tool["_meta"]["oxleaf/action"], *expected, "{tool:#}");
        }
    }
    let listed_actions = bot_tools
        .iter()
        .filter(|tool| tool["_meta"]["oxleaf/action"].is_string())
        .filter(|tool| {
            tool["name"]
                .as_str()
                .unwrap_or_default()
                .starts_with("shop_")
        })
        .count();
    assert_eq!(listed_actions, 2, "create and update: {bot_names:?}");
}
