//! "The UX fixture with `Shop`", the requests the tests make, and the test extensions `Zeta` and
//! `ShopRenamed`.

use fixture_extension::{CreateVariant, Shop, ShopServiceProvider};
use oxleaf::Extension;
use oxleaf::id::LeafId;
use oxleaf::testing::{Fixture, TestApp, TestAppBuilder, TestResponse};
use serde_json::{Value, json};

pub(crate) mod shop_renamed;
pub(crate) mod zeta;

/// "The UX fixture with `Shop`", and the further registration `more` after it.
pub(crate) fn shop_with(
    more: impl Fn(&mut oxleaf::Oxleaf) + Send + Sync + 'static,
) -> TestAppBuilder {
    TestApp::builder()
        .configure(move |ox| {
            oxleaf::testing::ux::configure(ox);
            ox.extension::<Shop>();
            more(ox);
        })
        .seed(Fixture::Ux)
        .provider(ShopServiceProvider)
}

/// The UX fixture with the extension `E` in place of `Shop`.
pub(crate) fn with_extension<E: Extension>() -> TestAppBuilder {
    TestApp::builder()
        .configure(|ox| {
            oxleaf::testing::ux::configure(ox);
            ox.extension::<E>();
        })
        .seed(Fixture::Ux)
        .provider(ShopServiceProvider)
}

/// The UX fixture with `Shop`.
pub(crate) async fn shop() -> TestApp {
    shop_with(|_| {}).build().await
}

/// The identifier of a symbolic name of the seed, as text.
pub(crate) fn id(app: &TestApp, name: &str) -> String {
    app.id(name).to_string()
}

/// A JSON POST to the admin as a fixture user.
pub(crate) async fn post(app: &TestApp, user: &str, path: &str, body: Value) -> TestResponse {
    app.as_user(user)
        .request("POST", path)
        .json(body)
        .send()
        .await
}

/// A document request as a fixture user.
pub(crate) async fn get(app: &TestApp, user: &str, path: &str) -> TestResponse {
    app.as_user(user).request("GET", path).send().await
}

/// `resource_describe` as a fixture user.
pub(crate) async fn describe(app: &TestApp, user: &str) -> Value {
    let response = post(app, user, "/admin/api/reads/resource_describe", json!({})).await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()["data"].clone()
}

/// The description with this handle in a `resource_describe` output.
pub(crate) fn resource<'a>(described: &'a Value, handle: &str) -> &'a Value {
    described["resources"]
        .as_array()
        .expect("resources")
        .iter()
        .find(|resource| resource["handle"] == handle)
        .unwrap_or_else(|| panic!("no resource {handle}: {described:#}"))
}

/// The page state of a shell document.
pub(crate) fn page(response: &TestResponse) -> Value {
    let html = response.text();
    let marker = "<script type=\"application/json\" id=\"oxleaf-boot\">";
    let start = html
        .find(marker)
        .unwrap_or_else(|| panic!("no boot payload in: {html}"))
        + marker.len();
    let end = html[start..]
        .find("</script>")
        .expect("the end of the boot payload")
        + start;
    let boot: Value = serde_json::from_str(&html[start..end]).expect("the boot payload is JSON");
    boot["page"].clone()
}

/// `ada` creates a variant of a leaf of the seed.
pub(crate) async fn create_variant(
    app: &TestApp,
    leaf: &str,
    sku: &str,
    price: i64,
    active: bool,
) -> fixture_extension::Variant {
    app.as_user("ada")
        .dispatch(CreateVariant {
            leaf: LeafId::from_uuid(app.id(leaf)).expect("never nil"),
            sku: sku.to_owned(),
            label: String::new(),
            price,
            active,
        })
        .await
        .expect("ada creates a variant")
}

/// `ada`'s admin language becomes Dutch.
pub(crate) async fn ada_in_dutch(app: &TestApp) {
    app.as_user("ada")
        .dispatch(oxleaf::auth::UpdateAccount {
            admin_language: Some(oxleaf::auth::AdminLanguage::Nl),
            ..oxleaf::auth::UpdateAccount::default()
        })
        .await
        .expect("ada switches to Dutch");
}
