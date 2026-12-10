//! The admin on site C, for what the UX fixture has no example of. These tests carry no AC ID.

use laravel::hash::Password;
use oxleaf::testing::{FIXTURE_PASSWORD, TestApp};
use serde_json::{Value, json};

use crate::support::seeded;

/// The `Cookie` value of an admin session of the seed's administrator, `casey`.
async fn casey_cookie(app: &TestApp) -> String {
    let started = app
        .scope(async move || {
            oxleaf::auth::sign_in(oxleaf::auth::SignIn {
                email: "casey@site-c.test".to_owned(),
                password: Password::from(FIXTURE_PASSWORD),
            })
            .await
        })
        .await
        .expect("casey signs in");
    started
        .cookie
        .split(';')
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The props of the screen `panel` for a panel of `north-main`, from the boot payload of its
/// shell document.
async fn panel_props(app: &TestApp, cookie: &str, panel: &str) -> Value {
    let response = app
        .request("GET", &format!("/admin/sites/north-main/panels/{panel}"))
        .header("cookie", cookie)
        .send()
        .await;
    assert_eq!(response.status, 200, "{panel}: {}", response.text());
    let html = response.text();
    let marker = "<script type=\"application/json\" id=\"oxleaf-boot\">";
    let start = html
        .find(marker)
        .unwrap_or_else(|| panic!("{panel}: no boot payload in {html}"))
        + marker.len();
    let end = html[start..]
        .find("</script>")
        .expect("the end of the boot payload")
        + start;
    let boot: Value = serde_json::from_str(&html[start..end]).expect("the boot payload is JSON");
    assert_eq!(
        boot["page"]["view"], "panel.list",
        "{panel}: {}",
        boot["page"]
    );
    boot["page"]["props"].clone()
}

/// A list panel on `/_data` adds its items at the data root, and one on a routable path under
/// the leaf at that path (admin-architecture.md 4.3; review finding RV-049).
#[laravel::test]
async fn a_list_panel_on_the_data_root_adds_its_items_there() {
    let app = seeded().await;
    let cookie = casey_cookie(&app).await;

    let authors = panel_props(&app, &cookie, "authors").await;
    let events = panel_props(&app, &cookie, "events").await;

    assert_eq!(authors["parent"], json!({ "root": "data" }));
    assert!(
        events["parent"]["leaf"].is_string(),
        "events: {}",
        events["parent"]
    );
}
