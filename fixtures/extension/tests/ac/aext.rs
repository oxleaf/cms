//! The extension in the admin's data: its sidebar group, the site's override, its labels and its
//! MCP tools.

use fixture_extension::{CreateVariant, UpdateVariant};
use oxleaf::action::{ErrorData, Principal};
use oxleaf::auth::CreateToken;
use oxleaf::id::{LeafId, UserId};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::support::zeta::Zeta;
use crate::support::{ada_in_dutch, create_variant, describe, get, resource, shop, shop_with};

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

/// `UpdateVariant` of a variant on `base_version` with a new label.
fn relabel(variant: &str, base_version: u64, label: &str) -> UpdateVariant {
    UpdateVariant {
        variant: variant.to_owned(),
        base_version,
        label: Some(label.to_owned()),
        price: None,
        active: None,
    }
}

/// `CreateVariant` of a SKU on a leaf of the seed.
fn new_variant(app: &oxleaf::testing::TestApp, leaf: &str, sku: &str) -> CreateVariant {
    CreateVariant {
        leaf: LeafId::from_uuid(app.id(leaf)).expect("never nil"),
        sku: sku.to_owned(),
        label: String::new(),
        price: 100,
        active: true,
    }
}

/// The keys of the problems of a `validation_failed` error.
fn problem_keys(error: &Error) -> Vec<String> {
    match &error.data {
        ErrorData::ValidationFailed { problems } => {
            problems.iter().map(|problem| problem.key.clone()).collect()
        }
        other => panic!("not validation_failed: {error:?} {other:?}"),
    }
}

#[laravel::test]
async fn ac_aext_21_of_two_saves_on_one_version_one_is_stale() {
    let app = shop().await;
    let variant = create_variant(&app, "leaf.helloOxleaf", "HO-RED", 1999, true).await;
    // Two requests of one user: only an administrator holds the shop's capabilities here.
    let ada = app.as_user("ada");
    let again = app.as_user("ada");

    let (first, second) = laravel::task::join!(
        ada.dispatch(relabel(&variant.id, 1, "By Ada")),
        again.dispatch(relabel(&variant.id, 1, "Again"))
    );

    let (saved, refused): (Vec<_>, Vec<_>) = [first, second].into_iter().partition(Result::is_ok);
    assert_eq!(saved.len(), 1, "{saved:?} {refused:?}");
    let error = refused
        .into_iter()
        .next()
        .and_then(Result::err)
        .expect("one save is refused");
    assert_eq!(error.kind, ErrorKind::StaleVersion, "{error:?}");
    let saved = saved
        .into_iter()
        .next()
        .and_then(Result::ok)
        .expect("one save");
    assert_eq!(saved.version, 2);
}

#[laravel::test]
async fn ac_aext_22_of_two_creates_with_one_sku_one_is_refused_as_taken() {
    let app = shop().await;
    // Two requests of one user: only an administrator holds the shop's capabilities here.
    let ada = app.as_user("ada");
    let again = app.as_user("ada");

    let (first, second) = laravel::task::join!(
        ada.dispatch(new_variant(&app, "leaf.helloOxleaf", "HO-TWIN")),
        again.dispatch(new_variant(&app, "leaf.helloOxleaf", "HO-TWIN"))
    );

    let (made, refused): (Vec<_>, Vec<_>) = [first, second].into_iter().partition(Result::is_ok);
    assert_eq!(made.len(), 1, "{made:?} {refused:?}");
    let error = refused
        .into_iter()
        .next()
        .and_then(Result::err)
        .expect("one create is refused");
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error:?}");
    assert_eq!(problem_keys(&error), ["shop.sku.taken"]);
}

#[laravel::test]
async fn ac_aext_23_a_scoped_token_reads_and_writes_only_leaves_of_its_sites() {
    let app = shop().await;
    let variant = create_variant(&app, "leaf.helloOxleaf", "HO-RED", 1999, true).await;
    let created = app
        .as_user("ada")
        .dispatch(CreateToken {
            name: "Brand B bot".to_owned(),
            expires_in_days: None,
            scopes: serde_json::from_value(json!({ "brand-b-en": ["view", "edit"] }))
                .expect("scopes"),
        })
        .await
        .expect("ada creates a token");
    let ada = UserId::from_uuid(app.id("user.ada")).expect("never nil");
    let bot = app.as_principal(Principal::mcp(created.token, ada));

    let as_bot = bot
        .read_json("shop_variant_get", json!({ "variant": variant.id }))
        .await
        .expect("the bot reads the variant");
    let as_ada = app
        .as_user("ada")
        .read_json("shop_variant_get", json!({ "variant": variant.id }))
        .await
        .expect("ada reads the variant");
    let elsewhere = bot
        .dispatch(new_variant(&app, "leaf.helloOxleaf", "HO-BOT"))
        .await;
    let own = bot
        .dispatch(new_variant(&app, "leaf.bAbout", "BB-BOT"))
        .await;

    assert_eq!(as_bot["leaf_title"], "");
    assert_eq!(as_ada["leaf_title"], "Hello Oxleaf");
    let error = elsewhere.expect_err("a leaf of another site group");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
    assert!(own.is_ok(), "{own:?}");
}

#[laravel::test]
async fn ac_aext_24_a_variant_is_never_added_to_a_leaf_in_the_trash() {
    let app = shop().await;
    let news = app.id("leaf.bNews").to_string();
    app.as_user("ada")
        .dispatch_json("leaf_delete", json!({ "leaf": news }))
        .await
        .expect("ada moves the leaf to the trash");

    let trashed = app
        .as_user("ada")
        .dispatch(new_variant(&app, "leaf.bNews", "BB-NEWS"))
        .await;

    let error = trashed.expect_err("a leaf in the trash");
    assert_eq!(error.kind, ErrorKind::NotFound, "{error:?}");
}
