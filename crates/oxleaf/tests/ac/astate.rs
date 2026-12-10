//! ASTATE: signing in again after the session expired.

use oxleaf::testing::{FIXTURE_PASSWORD, Fixture, TestApp};
use serde_json::{Value, json};

use crate::admin_support::{id, kind, leaf, post};

#[laravel::test]
async fn ac_astate_06_reauth_without_a_session_cookie_signs_in_again() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let doc = leaf(&app, "leaf.helloOxleaf", "demo-en").await;
    let mut fields = doc["fields"].clone();
    fields["title"] = json!("Hello Oxleaf, edited");
    let update = json!({
        "leaf": id(&app, "leaf.helloOxleaf"),
        "site": "demo-en",
        "base_version": doc["version"],
        "fields": fields,
    });

    let reauth = post(
        &app,
        None,
        "/admin/api/session/reauth",
        json!({ "email": "ada@oxleaf.test", "password": FIXTURE_PASSWORD }),
    )
    .await;
    assert_eq!(reauth.status, 200, "{}", reauth.text());
    assert_eq!(
        reauth.json()["data"]["ctx"]["user"]["email"],
        "ada@oxleaf.test"
    );
    let cookie = reauth
        .header("set-cookie")
        .and_then(|value| value.split(';').next())
        .expect("a session cookie")
        .to_owned();
    let updated = app
        .request("POST", "/admin/api/actions/leaf_update")
        .header("cookie", &cookie)
        .header("origin", "http://localhost:8000")
        .json(update)
        .send()
        .await;
    let dirk = post(
        &app,
        None,
        "/admin/api/session/reauth",
        json!({ "email": "dirk@oxleaf.test", "password": FIXTURE_PASSWORD }),
    )
    .await;

    assert_eq!(updated.status, 200, "{}", updated.text());
    assert_eq!(dirk.status, 401, "{}", dirk.text());
    assert_eq!(kind(&dirk), "unauthenticated");
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "UpdateLeaf");
    assert_eq!(
        leaf(&app, "leaf.helloOxleaf", "demo-en").await["fields"]["title"],
        Value::from("Hello Oxleaf, edited")
    );
}
