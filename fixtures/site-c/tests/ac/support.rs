use std::path::Path;

use oxleaf::action::Principal;
use oxleaf::id::UserId;
use oxleaf::testing::{Acting, TestApp, TestAppBuilder, fixture_id};
use serde_json::Value;

/// The origins of the four sites in tests: the main and pro site of North share a host, the pro
/// site of South has its own.
pub(crate) const SITE_ORIGINS: [(&str, &str); 4] = [
    ("OXLEAF_SITE_NORTH_MAIN_URL", "http://north.localhost:8000"),
    ("OXLEAF_SITE_NORTH_PRO_URL", "http://north.localhost:8000"),
    ("OXLEAF_SITE_SOUTH_MAIN_URL", "http://south.localhost:8000"),
    (
        "OXLEAF_SITE_SOUTH_PRO_URL",
        "http://pro.south.localhost:8000",
    ),
];

/// An app with this site's registration, its views and the site origins of the tests.
pub(crate) fn builder() -> TestAppBuilder {
    SITE_ORIGINS.iter().fold(
        TestApp::builder()
            .configure(fixture_site_c::oxleaf::configure)
            .views_from(Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/views")),
        |builder, (variable, origin)| builder.env(variable, origin),
    )
}

/// The app with an empty, migrated database.
pub(crate) async fn site_c() -> TestApp {
    builder().build().await
}

/// The app with its seed, loaded as `oxleaf:fixture:load site-c` loads it.
pub(crate) async fn seeded() -> TestApp {
    let app = site_c().await;
    let output = app.command(&["oxleaf:fixture:load", "site-c"]).await;
    assert_eq!(output.exit_code, 0, "{output:?}");
    app
}

/// The seed's administrator, `user.casey`, signed in to the admin.
pub(crate) fn casey(app: &TestApp) -> Acting<'_> {
    app.as_principal(Principal::admin(
        UserId::from_uuid(fixture_id("user.casey")).expect("a fixture id is never nil"),
    ))
}

/// The UUID of a leaf of the seed, as the reads return it: `leaf("north", "news-1")`.
pub(crate) fn leaf(group: &str, name: &str) -> Value {
    Value::String(fixture_id(&format!("leaf.{group}.{name}")).to_string())
}

/// Every field of the description's content types, blocks and field groups: (owner, field
/// handle, field type).
pub(crate) fn fields(description: &Value) -> Vec<(String, String, String)> {
    let mut all = Vec::new();
    for list in ["content_types", "blocks", "groups"] {
        for item in description[list].as_array().expect("an array") {
            let owner = format!("{list}.{}", item["handle"].as_str().expect("a handle"));
            for field in item["fields"].as_array().expect("fields") {
                all.push((
                    owner.clone(),
                    field["handle"].as_str().expect("a field handle").to_owned(),
                    field["type"].as_str().expect("a field type").to_owned(),
                ));
            }
        }
    }
    all
}

/// The fourteen field types.
pub(crate) const FIELD_TYPES: [&str; 14] = [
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
    "blocks",
    "struct",
    "list",
];
