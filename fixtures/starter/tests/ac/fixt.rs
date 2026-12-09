//! FIXT: the starter kit's registration within the UX fixture's, and its production shape.

use serde_json::Value;

use crate::support::{description, starter, ux_fixture};

/// Every field of a list of content types, blocks or groups: (owner, field, type).
fn fields(items: &Value) -> Vec<(String, String, String)> {
    items
        .as_array()
        .expect("an array")
        .iter()
        .flat_map(|item| {
            let owner = item["handle"].as_str().expect("a handle").to_owned();
            item["fields"]
                .as_array()
                .expect("fields")
                .iter()
                .map(move |field| {
                    (
                        owner.clone(),
                        field["handle"].as_str().expect("a field handle").to_owned(),
                        field["type"].as_str().expect("a field type").to_owned(),
                    )
                })
        })
        .collect()
}

#[laravel::test]
async fn ac_fixt_17_the_ux_registration_holds_everything_the_starter_declares() {
    let starter = description(&starter().await);
    let ux = description(&ux_fixture().await);

    let mut missing = Vec::new();
    for list in ["content_types", "blocks", "groups"] {
        let theirs = fields(&ux[list]);
        let owners: Vec<&str> = ux[list]
            .as_array()
            .expect("an array")
            .iter()
            .map(|item| item["handle"].as_str().expect("a handle"))
            .collect();
        for item in starter[list].as_array().expect("an array") {
            let handle = item["handle"].as_str().expect("a handle");
            if !owners.contains(&handle) {
                missing.push(format!("{list} {handle}"));
            }
        }
        for field in fields(&starter[list]) {
            if !theirs.contains(&field) {
                missing.push(format!("{list} {}.{} ({})", field.0, field.1, field.2));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "not in the UX registration: {missing:?}"
    );
}

#[laravel::test]
async fn ac_fixt_18_the_production_shape_has_no_fixture_commands() {
    let app = starter().await;

    let output = app
        .bin("starter")
        .production()
        .args(&["oxleaf:fixture:load", "ux"])
        .env("OXLEAF_TEST_MODE", "1")
        .run()
        .await;

    assert_ne!(output.exit_code, 0, "{output:?}");
    assert!(
        output
            .stderr
            .contains("unknown command `oxleaf:fixture:load`"),
        "{output:?}"
    );
}
