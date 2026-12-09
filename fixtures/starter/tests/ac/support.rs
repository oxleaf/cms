use std::path::{Path, PathBuf};

use oxleaf::schema::SchemaDescription;
use oxleaf::testing::{Fixture, SeedUser, TestApp};
use serde_json::{Value, json};

/// The administrator of the site group `main` the checks act as: `app.as_user("ada")`.
pub(crate) fn ada() -> SeedUser {
    SeedUser {
        name: "Ada Admin",
        email: "ada@oxleaf.test",
        admin_language: "en",
        assignments: vec![("administrator", "main", None)],
    }
}

/// The starter kit with its own registration, an empty migrated database and `ada`.
pub(crate) async fn starter() -> TestApp {
    TestApp::builder()
        .configure(app::oxleaf::configure)
        .user(ada())
        .build()
        .await
}

/// The starter kit with its own registration and an empty database without users.
pub(crate) async fn starter_without_users() -> TestApp {
    TestApp::builder()
        .configure(app::oxleaf::configure)
        .build()
        .await
}

/// The UX fixture served by the starter kit: the kit's own registration and delivery, with
/// `OXLEAF_FIXTURE=ux` putting the UX fixture's registration in place of its content model, as
/// the `inertia-vue` project serves it.
pub(crate) async fn ux() -> TestApp {
    TestApp::builder()
        .configure(app::oxleaf::configure)
        .env("OXLEAF_FIXTURE", "ux")
        .seed(Fixture::Ux)
        .build()
        .await
}

/// The UX fixture's own app, for its schema description.
pub(crate) async fn ux_fixture() -> TestApp {
    TestApp::fixture(Fixture::Ux).await
}

/// The JSON form of the app's schema description.
pub(crate) fn description(app: &TestApp) -> Value {
    app.resolve::<SchemaDescription>().to_value()
}

/// The directory of the starter kit.
pub(crate) fn starter_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// A file of the starter kit.
pub(crate) fn starter_file(path: &str) -> PathBuf {
    starter_dir().join(path)
}

/// The handles of the items of a JSON array.
pub(crate) fn handles(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap_or_else(|| panic!("not an array: {items}"))
        .iter()
        .map(|item| item["handle"].as_str().expect("a handle").to_owned())
        .collect()
}

/// The item of a JSON array with this handle.
pub(crate) fn by_handle<'a>(items: &'a Value, handle: &str) -> &'a Value {
    items
        .as_array()
        .and_then(|items| items.iter().find(|item| item["handle"] == handle))
        .unwrap_or_else(|| panic!("no item {handle} in {items}"))
}

/// A leaf action through the dispatcher as `ada`: its JSON result.
pub(crate) async fn act(app: &TestApp, action: &str, input: Value) -> Value {
    app.as_user("ada")
        .dispatch_json(action, input)
        .await
        .unwrap_or_else(|error| panic!("{action}: {error}"))
}

/// Creates a leaf on `en` and publishes it: its id.
pub(crate) async fn publish_new(
    app: &TestApp,
    parent: Option<&str>,
    content_type: &str,
    slug: Option<&str>,
    fields: Value,
) -> String {
    let mut input =
        json!({ "site": "en", "content_type": content_type, "parent": parent, "fields": fields });
    if let Some(slug) = slug {
        input["slug"] = json!(slug);
    }
    let created = act(app, "leaf_create", input).await;
    let leaf = created["leaf"].as_str().expect("a leaf id").to_owned();
    act(
        app,
        "leaf_publish",
        json!({ "leaf": leaf, "site": "en", "base_version": created["version"] }),
    )
    .await;
    leaf
}

/// An Inertia visit of a path on a site: the status and the page object.
pub(crate) async fn visit(app: &TestApp, site: &str, path: &str) -> (u16, Value) {
    let response = app.request("GET", path).site(site).inertia().send().await;
    let status = response.status;
    let page = serde_json::from_slice(&response.body).unwrap_or_else(|_| {
        panic!(
            "{path} answered {status} without a page object: {}",
            response.text()
        )
    });
    (status, page)
}
