//! APREV: the admin side of the live preview: the reads it makes through the admin's transport.

use oxleaf::site::SiteRegistry;
use oxleaf::testing::{Fixture, PropsJsonRenderer, TestApp};
use serde_json::{Value, json};

use crate::admin_support::{id, post};

/// A read through `/admin/api/reads/{name}` as `ada`; its `data`.
async fn read(app: &TestApp, name: &str, input: Value) -> Value {
    let response = post(app, Some("ada"), &format!("/admin/api/reads/{name}"), input).await;
    assert_eq!(response.status, 200, "{name}: {}", response.text());
    response.json()["data"].clone()
}

/// The origin, path and `token` query parameter of a preview URL.
fn parts(url: &str) -> (String, String, String) {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let after_scheme = base.find("://").map_or(0, |at| at + 3);
    let path_at = base[after_scheme..]
        .find('/')
        .map_or(base.len(), |at| at + after_scheme);
    let token = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .unwrap_or_default();
    (
        base[..path_at].to_owned(),
        base[path_at..].to_owned(),
        token.to_owned(),
    )
}

#[laravel::test]
async fn ac_aprev_23_the_admin_reads_preview_urls_and_resolves_references() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let origin = app
        .resolve::<SiteRegistry>()
        .site("demo-en")
        .expect("the site demo-en")
        .origin()
        .to_owned();

    let about = read(
        &app,
        "preview_url",
        json!({ "leaf": id(&app, "leaf.about"), "site": "demo-en" }),
    )
    .await;
    let menu = read(
        &app,
        "preview_url",
        json!({ "leaf": id(&app, "leaf.mainMenu"), "site": "demo-en" }),
    )
    .await;
    let refs = read(
        &app,
        "refs_resolve",
        json!({
            "site": "demo-en",
            "leaves": [id(&app, "leaf.catEngineering")],
            "assets": [id(&app, "asset.heroMountains")],
        }),
    )
    .await;

    let (about_origin, about_path, about_token) = parts(about["url"].as_str().expect("a url"));
    assert_eq!(about_origin, origin);
    assert_eq!(about_path, "/about");
    assert!(!about_token.is_empty(), "{about}");
    let (menu_origin, menu_path, menu_token) = parts(menu["url"].as_str().expect("a url"));
    assert_eq!(menu_origin, origin);
    assert_eq!(menu_path, "/");
    assert!(!menu_token.is_empty(), "{menu}");
    // The kit's renderer of the UX fixture previews by client merge.
    assert_eq!(about["mode"], "client-merge");
    assert_eq!(menu["mode"], "client-merge");
    assert!(
        refs["leaves"][id(&app, "leaf.catEngineering")].is_object(),
        "{refs}"
    );
    assert!(
        refs["assets"][id(&app, "asset.heroMountains")].is_object(),
        "{refs}"
    );
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

#[laravel::test]
async fn ac_aprev_23_the_preview_mode_is_the_renderers() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .renderer(PropsJsonRenderer::new().autosave_reload())
        .build()
        .await;

    let about = read(
        &app,
        "preview_url",
        json!({ "leaf": id(&app, "leaf.about"), "site": "demo-en" }),
    )
    .await;
    let menu = read(
        &app,
        "preview_url",
        json!({ "leaf": id(&app, "leaf.mainMenu"), "site": "demo-en" }),
    )
    .await;

    assert_eq!(about["mode"], "autosave-reload");
    assert_eq!(menu["mode"], "autosave-reload");
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}
