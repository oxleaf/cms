//! ADATA: the admin's data contract and its transport.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use image::{GenericImageView as _, ImageFormat};
use oxleaf::action::{ActionRegistry, Actor, ReadRegistry, Source};
use oxleaf::id::UserId;
use oxleaf::testing::faults::{Fault, FaultValidationError};
use oxleaf::testing::{Db, FIXTURE_PASSWORD, Fixture, TestApp, TestResponse};
use serde_json::{Value, json};

use crate::admin_support::{get, id, kind, leaf, page, post, signed_in_cookie};
use crate::assets_support::{adhoc_rows, bytes_of, decode, get_on, signed_path_matches};

fn user(app: &TestApp, name: &str) -> UserId {
    UserId::from_uuid(app.id(&format!("user.{name}"))).expect("never nil")
}

/// The input of a `leaf_update` that saves the document as it is, with `title` set.
async fn update_input(app: &TestApp, name: &str, site: &str, title: &str) -> Value {
    let doc = leaf(app, name, site).await;
    let mut fields = doc["fields"].clone();
    fields["title"] = json!(title);
    json!({ "leaf": id(app, name), "site": site, "base_version": doc["version"], "fields": fields })
}

fn fault(status: u16) -> Fault {
    Fault {
        status: Some(status),
        delay_ms: None,
        validation_error: None,
    }
}

fn items(value: &Value) -> Vec<Value> {
    value["items"].as_array().cloned().unwrap_or_default()
}

#[laravel::test]
async fn ac_adata_01_without_a_session_the_data_endpoints_answer_401() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    for path in [
        "/admin/api/actions/leaf_update",
        "/admin/api/reads/leaf_get",
    ] {
        let response = post(&app, None, path, json!({})).await;

        assert_eq!(response.status, 401, "{path}: {}", response.text());
        assert_eq!(response.header("content-type"), Some("application/json"));
        assert_eq!(kind(&response), "unauthenticated");
        assert_eq!(response.header("location"), None);
    }
}

#[laravel::test]
async fn ac_adata_02_a_cookie_request_needs_the_admin_origin() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = leaf(&app, "leaf.services", "demo-en").await["version"].clone();
    let input = update_input(&app, "leaf.services", "demo-en", "Services 2").await;

    let foreign = app
        .as_user("eddie")
        .request("POST", "/admin/api/actions/leaf_update")
        .header("origin", "http://evil.test")
        .json(input.clone())
        .send()
        .await;
    let cookie = signed_in_cookie(&app, "eddie@oxleaf.test").await;
    let without = app
        .request("POST", "/admin/api/actions/leaf_update")
        .header("cookie", &cookie)
        .json(input)
        .send()
        .await;

    for response in [&foreign, &without] {
        assert_eq!(response.status, 403, "{}", response.text());
        assert_eq!(kind(response), "permission_denied");
        assert_eq!(response.json()["error"]["reason"], "origin");
    }
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
    assert_eq!(
        leaf(&app, "leaf.services", "demo-en").await["version"],
        before
    );
}

#[laravel::test]
async fn ac_adata_03_unknown_names_answer_404_and_a_body_that_is_not_json_400() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    for path in [
        "/admin/api/actions/no_such_action",
        "/admin/api/reads/no_such_read",
        "/admin/api/session/no-such-op",
    ] {
        let response = post(&app, Some("ada"), path, json!({})).await;
        assert_eq!(response.status, 404, "{path}: {}", response.text());
        assert_eq!(kind(&response), "not_found", "{path}");
    }
    let read = app
        .as_user("ada")
        .request("GET", "/admin/api/reads/leaf_get")
        .send()
        .await;
    assert_eq!(read.status, 404, "{}", read.text());
    assert_eq!(kind(&read), "not_found");
    let text = app
        .as_user("ada")
        .request("POST", "/admin/api/reads/leaf_get")
        .body("text/plain", b"{}".to_vec())
        .send()
        .await;
    assert_eq!(text.status, 400, "{}", text.text());
    assert_eq!(kind(&text), "invalid_input");
}

#[laravel::test]
async fn ac_adata_04_an_input_that_does_not_decode_is_invalid_input() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    let typed = post(
        &app,
        Some("ada"),
        "/admin/api/reads/leaf_get",
        json!({ "leaf": 7 }),
    )
    .await;
    let broken = app
        .as_user("ada")
        .request("POST", "/admin/api/reads/leaf_get")
        .body("application/json", b"[".to_vec())
        .send()
        .await;

    for response in [&typed, &broken] {
        assert_eq!(response.status, 400, "{}", response.text());
        assert_eq!(kind(response), "invalid_input");
    }
}

#[laravel::test]
async fn ac_adata_05_every_action_and_read_is_reachable() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions: Vec<String> = app
        .resolve::<ActionRegistry>()
        .all()
        .iter()
        .map(|entry| entry.meta.wire_name.to_owned())
        .collect();
    let mut reads: Vec<String> = app
        .resolve::<ReadRegistry>()
        .all()
        .iter()
        .map(|entry| entry.meta.name.to_owned())
        .collect();
    reads.push("ref_summaries".to_owned());
    assert_eq!(actions.len(), 34, "{actions:?}");
    for read in [
        "move_preview",
        "leaf_delete_check",
        "session_get",
        "schema_describe",
    ] {
        assert!(reads.iter().any(|name| name == read), "{read}");
    }

    let mut answers = Vec::new();
    for wire in &actions {
        let response = post(
            &app,
            Some("ada"),
            &format!("/admin/api/actions/{wire}"),
            json!({}),
        )
        .await;
        answers.push((wire.clone(), response.status));
    }
    for name in &reads {
        let response = post(
            &app,
            Some("ada"),
            &format!("/admin/api/reads/{name}"),
            json!({}),
        )
        .await;
        answers.push((name.clone(), response.status));
    }

    for (name, status) in &answers {
        assert!(![404, 405, 500].contains(status), "{name}: {status}");
    }
    let log: Vec<&str> = app.write_log().iter().map(|entry| entry.action).collect();
    assert_eq!(log, ["EmptyTrash"]);
}

#[laravel::test]
async fn ac_adata_06_an_update_through_the_transport_is_one_write_by_the_user() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = update_input(&app, "leaf.services", "demo-en", "Services 2").await;
    let version = input["base_version"].as_u64().expect("a version");

    let response = post(&app, Some("eddie"), "/admin/api/actions/leaf_update", input).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["data"]["version"], version + 1);
    let log = app.write_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].action, "UpdateLeaf");
    assert_eq!(log[0].source, Source::Admin);
    assert_eq!(
        log[0].actor,
        Actor::User {
            user: user(&app, "eddie")
        }
    );
    assert_eq!(
        leaf(&app, "leaf.services", "demo-en").await["fields"]["title"],
        "Services 2"
    );
}

#[laravel::test]
async fn ac_adata_07_the_same_base_version_again_is_stale() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = update_input(&app, "leaf.services", "demo-en", "Services 2").await;
    let version = input["base_version"].as_u64().expect("a version");
    let first = post(
        &app,
        Some("eddie"),
        "/admin/api/actions/leaf_update",
        input.clone(),
    )
    .await;
    assert_eq!(first.status, 200, "{}", first.text());

    let again = post(&app, Some("eddie"), "/admin/api/actions/leaf_update", input).await;

    assert_eq!(again.status, 409, "{}", again.text());
    assert_eq!(kind(&again), "stale_version");
    assert_eq!(again.json()["error"]["current_version"], version + 1);
    assert_eq!(
        leaf(&app, "leaf.services", "demo-en").await["version"],
        version + 1
    );
}

#[laravel::test]
async fn ac_adata_08_an_action_the_user_may_not_run_is_denied() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let about = leaf(&app, "leaf.about", "demo-nl").await;
    let publish = json!({ "leaf": id(&app, "leaf.about"), "site": "demo-nl", "base_version": about["version"] });
    let update = update_input(&app, "leaf.helloOxleaf", "demo-en", "Hello").await;

    let published = post(
        &app,
        Some("tess"),
        "/admin/api/actions/leaf_publish",
        publish,
    )
    .await;
    let updated = post(&app, Some("tess"), "/admin/api/actions/leaf_update", update).await;

    for response in [&published, &updated] {
        assert_eq!(response.status, 403, "{}", response.text());
        assert_eq!(kind(response), "permission_denied");
    }
    assert_eq!(
        leaf(&app, "leaf.about", "demo-nl").await["status"],
        "changed"
    );
}

#[laravel::test]
async fn ac_adata_09_a_leaf_in_the_trash_is_not_found_and_cannot_be_published() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let input = json!({ "leaf": id(&app, "leaf.oldPromo"), "site": "demo-en" });
    let mut publish_input = input.clone();
    publish_input["base_version"] = json!(1);

    let read = post(&app, Some("ada"), "/admin/api/reads/leaf_get", input).await;
    let publish = post(
        &app,
        Some("ada"),
        "/admin/api/actions/leaf_publish",
        publish_input,
    )
    .await;

    assert_eq!(read.status, 404, "{}", read.text());
    assert_eq!(kind(&read), "not_found");
    assert_eq!(publish.status, 410, "{}", publish.text());
    assert_eq!(kind(&publish), "trashed");
}

#[laravel::test]
async fn ac_adata_10_every_answer_is_uncached_json_with_the_admin_version() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;

    let session = post(&app, Some("ada"), "/admin/api/reads/session_get", json!({})).await;
    let wrong = post(
        &app,
        None,
        "/admin/api/session/sign-in",
        json!({ "email": "ada@oxleaf.test", "password": "wrong-password" }),
    )
    .await;

    for response in [&session, &wrong] {
        assert_eq!(response.header("cache-control"), Some("no-store"));
        assert_eq!(response.header("content-type"), Some("application/json"));
        assert!(response.header("x-oxleaf-admin-version").is_some());
    }
    let body = session.json();
    assert!(
        body.get("data").is_some() && body.get("error").is_none(),
        "{body}"
    );
    assert_eq!(wrong.status, 401, "{}", wrong.text());
    let body = wrong.json();
    assert!(
        body.get("error").is_some() && body.get("data").is_none(),
        "{body}"
    );
}

#[laravel::test]
async fn ac_adata_11_a_save_fault_fails_once_without_a_write() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults()
        .set("leaf.save", fault(500), 1)
        .expect("a fault");
    let input = update_input(&app, "leaf.helloOxleaf", "demo-en", "Hello again").await;
    let version = input["base_version"].clone();

    let first = post(
        &app,
        Some("ada"),
        "/admin/api/actions/leaf_update",
        input.clone(),
    )
    .await;
    assert_eq!(first.status, 500, "{}", first.text());
    assert_eq!(kind(&first), "internal");
    assert_eq!(
        leaf(&app, "leaf.helloOxleaf", "demo-en").await["version"],
        version
    );

    let second = post(&app, Some("ada"), "/admin/api/actions/leaf_update", input).await;
    assert_eq!(second.status, 200, "{}", second.text());
}

/// The validation fault of AC-ADATA-12 and AC-TMODE-22.
pub(crate) fn max_length_fault() -> Fault {
    let mut args = serde_json::Map::new();
    args.insert("max".to_owned(), json!(120));
    Fault {
        status: None,
        delay_ms: None,
        validation_error: Some(FaultValidationError {
            field: "title".to_owned(),
            key: "validation.maxLength".to_owned(),
            args,
        }),
    }
}

/// Asserts the one save-tier problem of the validation fault.
pub(crate) fn assert_max_length_problem(response: &TestResponse) {
    assert_eq!(response.status, 422, "{}", response.text());
    assert_eq!(kind(response), "validation_failed");
    let problems = response.json()["error"]["problems"].clone();
    assert_eq!(
        problems,
        json!([{ "path": "title", "key": "validation.maxLength", "args": { "max": 120 }, "tier": "save" }]),
        "{problems}"
    );
}

#[laravel::test]
async fn ac_adata_12_a_validation_fault_rejects_the_save_with_one_problem() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults()
        .set("leaf.save", max_length_fault(), 1)
        .expect("a fault");
    let input = update_input(&app, "leaf.helloOxleaf", "demo-en", "Hello again").await;
    let version = input["base_version"].clone();

    let response = post(&app, Some("ada"), "/admin/api/actions/leaf_update", input).await;

    assert_max_length_problem(&response);
    assert_eq!(
        leaf(&app, "leaf.helloOxleaf", "demo-en").await["version"],
        version
    );
}

#[laravel::test]
async fn ac_adata_13_a_delay_fault_slows_one_screen_load() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults()
        .set(
            "panel.load",
            Fault {
                status: None,
                delay_ms: Some(300),
                validation_error: None,
            },
            1,
        )
        .expect("a fault");

    let started = Instant::now();
    let slow = get(&app, Some("ada"), "/admin/sites/demo-en/panels/news").await;
    let slow_ms = started.elapsed().as_millis();
    let started = Instant::now();
    let fast = get(&app, Some("ada"), "/admin/sites/demo-en/panels/news").await;
    let fast_ms = started.elapsed().as_millis();

    assert_eq!(slow.status, 200, "{}", slow.text());
    assert!(slow_ms >= 300, "{slow_ms} ms");
    assert_eq!(items(&page(&slow)["props"]["rows"]).len(), 20);
    assert_eq!(fast.status, 200);
    assert!(fast_ms < 300, "{fast_ms} ms");
}

#[laravel::test]
async fn ac_adata_14_a_load_fault_fails_the_screen_once() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let pairs = [
        ("panel.load", "/admin/sites/demo-en/panels/pages".to_owned()),
        (
            "leaf.load",
            format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.about")),
        ),
        (
            "revisions.load",
            format!(
                "/admin/sites/demo-en/leaves/{}/revisions",
                id(&app, "leaf.services")
            ),
        ),
        ("assets.load", "/admin/assets".to_owned()),
        (
            "asset.load",
            format!("/admin/assets/{}", id(&app, "asset.heroMountains")),
        ),
        ("users.load", "/admin/users".to_owned()),
        ("audit.load", "/admin/audit".to_owned()),
        (
            "redirects.load",
            "/admin/sites/demo-en/redirects".to_owned(),
        ),
        ("tokens.load", "/admin/account/tokens".to_owned()),
        ("trash.load", "/admin/trash".to_owned()),
    ];

    for (target, path) in pairs {
        app.faults().set(target, fault(500), 1).expect("a fault");

        let failed = get(&app, Some("ada"), &path).await;
        let loaded = get(&app, Some("ada"), &path).await;

        assert_eq!(failed.status, 500, "{target}: {}", failed.text());
        assert_eq!(page(&failed)["error"]["kind"], "internal", "{target}");
        assert_eq!(loaded.status, 200, "{target}: {}", loaded.text());
    }
}

#[laravel::test]
async fn the_asset_detail_shows_an_image_fitted_in_1600_by_800_and_never_the_original() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = id(&app, "asset.heroMountains");

    let detail = get(&app, Some("ada"), &format!("/admin/assets/{hero}")).await;
    let price_list = get(
        &app,
        Some("ada"),
        &format!("/admin/assets/{}", id(&app, "asset.priceList")),
    )
    .await;

    assert_eq!(detail.status, 200, "{}", detail.text());
    let props = &page(&detail)["props"];
    let preview = props["preview"].as_str().expect("a preview URL").to_owned();
    assert!(
        signed_path_matches(&preview, &hero, "w1600-h800-contain.jpg"),
        "{preview}"
    );
    assert_ne!(props["asset"]["url"].as_str(), Some(preview.as_str()));
    // The first request generates it: the 2400 x 1600 original fitted inside 1600 x 800.
    let redirect = get_on(&app, "demo-en", &preview).await;
    assert_eq!(redirect.status, 302, "{}", redirect.text());
    let rows = adhoc_rows(&app, &hero).await;
    assert_eq!(rows.len(), 1, "{rows:#?}");
    let key = format!("assets/{hero}/{}", rows[0]["storage_key"].as_str().unwrap());
    let image = decode(
        &bytes_of(&app, &key).await.expect("the object"),
        ImageFormat::Jpeg,
    );
    assert_eq!(image.dimensions(), (1200, 800));
    // A document has no image to show.
    assert_eq!(price_list.status, 200, "{}", price_list.text());
    assert_eq!(page(&price_list)["props"]["preview"], Value::Null);
}

#[laravel::test]
async fn ac_adata_15_a_children_fault_fails_one_expansion_not_the_screen() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults()
        .set("tree.children", fault(500), 1)
        .expect("a fault");
    let body = json!({ "site": "demo-en", "panel": "pages", "parent": id(&app, "leaf.about") });

    let document = get(&app, Some("ada"), "/admin/sites/demo-en/panels/pages").await;
    let failed = post(
        &app,
        Some("ada"),
        "/admin/api/reads/tree_list",
        body.clone(),
    )
    .await;
    let children = post(&app, Some("ada"), "/admin/api/reads/tree_list", body).await;

    assert_eq!(document.status, 200, "{}", document.text());
    assert_eq!(failed.status, 500, "{}", failed.text());
    assert_eq!(children.status, 200, "{}", children.text());
    let found = items(&children.json()["data"]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["leaf"], id(&app, "leaf.team"));
}

#[laravel::test]
async fn ac_adata_16_a_search_fault_fails_searches_only() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults().set("search", fault(500), 2).expect("a fault");

    let leaves = post(
        &app,
        Some("ada"),
        "/admin/api/reads/leaf_search",
        json!({ "site": "demo-en", "q": "hello" }),
    )
    .await;
    let assets = post(
        &app,
        Some("ada"),
        "/admin/api/reads/asset_list",
        json!({ "q": "mountains" }),
    )
    .await;
    let folder = post(
        &app,
        Some("ada"),
        "/admin/api/reads/asset_list",
        json!({ "folder": "images" }),
    )
    .await;

    assert_eq!(leaves.status, 500, "{}", leaves.text());
    assert_eq!(assets.status, 500, "{}", assets.text());
    assert_eq!(folder.status, 200, "{}", folder.text());
}

#[laravel::test]
async fn ac_adata_17_a_translate_fault_copies_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.faults()
        .set("translate", fault(500), 1)
        .expect("a fault");
    let before = leaf(&app, "leaf.about", "demo-nl").await["version"].clone();

    let response = post(
        &app,
        Some("ada"),
        "/admin/api/actions/leaf_translate",
        json!({ "leaf": id(&app, "leaf.about"), "site": "demo-nl", "source": "demo-en", "mode": "replace", "base_version": before }),
    )
    .await;

    assert_eq!(response.status, 500, "{}", response.text());
    assert_eq!(leaf(&app, "leaf.about", "demo-nl").await["version"], before);
    let revisions = app
        .as_user("ada")
        .read_json(
            "revision_list",
            json!({ "leaf": id(&app, "leaf.about"), "site": "demo-nl" }),
        )
        .await
        .expect("revision_list");
    assert_eq!(items(&revisions).len(), 3, "{revisions}");
}

#[laravel::test]
async fn ac_adata_18_the_edit_screen_loads_everything_the_form_needs() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let path = format!(
        "/admin/sites/demo-en/leaves/{}",
        id(&app, "leaf.helloOxleaf")
    );

    let response = get(&app, Some("ada"), &path).await;

    assert_eq!(response.status, 200, "{}", response.text());
    let page = page(&response);
    assert_eq!(page["view"], "leaf.edit");
    let props = &page["props"];
    assert_eq!(props["leaf"]["status"], "changed");
    assert_eq!(props["revision_count"], 3);
    let recent: Vec<&Value> = props["recent_revisions"]
        .as_array()
        .map(|rows| rows.iter().map(|row| &row["number"]).collect())
        .unwrap_or_default();
    assert_eq!(recent, [&json!(3), &json!(2), &json!(1)], "{props:#}");
    assert_eq!(props["recent_revisions"][2]["event"], "created");
    assert_eq!(props["breadcrumb"]["panel"], "news");
    assert_eq!(props["breadcrumb"]["ancestors"], json!([]));
    for site in ["demo-en", "demo-nl"] {
        let actions = props["access"][site]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(actions.contains(&json!("edit")), "{site}: {actions:?}");
        assert!(actions.contains(&json!("publish")), "{site}: {actions:?}");
    }
    for name in ["leaf.catProduct", "leaf.winterSale"] {
        assert!(
            !props["refs"]["leaves"][id(&app, name)].is_null(),
            "{name}: {props:#}"
        );
    }
    assert!(!props["refs"]["assets"][id(&app, "asset.heroMountains")].is_null());
}

/// A document with more references than the read `ref_summaries` takes at once still opens: the
/// screen loaders summarize every reference (review finding RV-019). It carries no AC ID.
#[laravel::test]
async fn the_edit_screen_opens_a_document_with_more_than_200_references() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut input = update_input(&app, "leaf.helloOxleaf", "demo-en", "Hello Oxleaf").await;
    // 201 page links to leaves that do not exist: a draft may hold them (content-model.md), and
    // each counts as a reference to summarize.
    let paragraphs: Vec<Value> = (0..201u32)
        .map(|n| {
            json!({
                "type": "paragraph",
                "content": [{
                    "type": "text",
                    "text": "a",
                    "marks": [{
                        "type": "link",
                        "attrs": { "type": "page", "leaf": format!("00000000-0000-4000-8000-{n:012}") }
                    }]
                }]
            })
        })
        .collect();
    input["fields"]["body"] = json!({ "type": "doc", "content": paragraphs });
    let saved = post(&app, Some("ada"), "/admin/api/actions/leaf_update", input).await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let path = format!(
        "/admin/sites/demo-en/leaves/{}",
        id(&app, "leaf.helloOxleaf")
    );

    let response = get(&app, Some("ada"), &path).await;

    assert_eq!(response.status, 200, "{}", response.text());
    let refs = page(&response)["props"]["refs"]["leaves"].clone();
    let count = refs.as_object().map_or(0, serde_json::Map::len);
    assert!(count > 200, "{count} leaf summaries");
}

#[laravel::test]
async fn ac_adata_19_a_screen_error_has_the_status_of_its_kind() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let cases = [
        (
            "nora",
            format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.about")),
            403,
            "permission_denied",
        ),
        (
            "ada",
            "/admin/sites/demo-en/leaves/00000000-0000-0000-0000-000000000000".to_owned(),
            404,
            "not_found",
        ),
        (
            "ada",
            format!(
                "/admin/sites/demo-en/leaves/new?type=menu&parent={}",
                id(&app, "leaf.news")
            ),
            422,
            "not_allowed_here",
        ),
        (
            "tess",
            format!(
                "/admin/sites/demo-nl/leaves/new?type=article&parent={}",
                id(&app, "leaf.news")
            ),
            403,
            "permission_denied",
        ),
    ];

    for (user, path, status, error) in cases {
        let response = get(&app, Some(user), &path).await;

        assert_eq!(
            response.status,
            status,
            "{user} {path}: {}",
            response.text()
        );
        assert_eq!(page(&response)["error"]["kind"], error, "{user} {path}");
    }
}

#[laravel::test]
async fn ac_adata_20_redirect_screens_answer_the_final_url() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let settings = format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.settings"));
    let cases = [
        ("ada", "/admin", "/admin/sites/demo-en/panels/pages"),
        (
            "ada",
            "/admin/sites/demo-nl",
            "/admin/sites/demo-nl/panels/pages",
        ),
        (
            "ada",
            "/admin/sites/demo-en/panels/settings",
            settings.as_str(),
        ),
        ("tess", "/admin", "/admin/sites/demo-nl/panels/pages"),
        ("nora", "/admin", "/admin/sites/demo-en/panels/news"),
    ];

    for (user, path, location) in cases {
        let response = get(&app, Some(user), path).await;

        assert_eq!(response.status, 302, "{user} {path}: {}", response.text());
        assert_eq!(response.header("location"), Some(location), "{user} {path}");
    }
}

#[laravel::test]
async fn ac_adata_21_opening_a_leaf_records_it_and_its_site_without_a_write() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let team = format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.team"));

    assert_eq!(get(&app, Some("ada"), &team).await.status, 200);
    assert_eq!(
        get(&app, Some("ada"), "/admin/sites/demo-en/panels/pages")
            .await
            .status,
        200
    );
    let session = post(&app, Some("ada"), "/admin/api/reads/session_get", json!({})).await;

    let state = &session.json()["data"]["ui_state"];
    assert_eq!(state["last_site"], "demo-en");
    assert_eq!(
        state["recent_leaves"][0]["leaf"],
        id(&app, "leaf.team"),
        "{state}"
    );
    assert_eq!(state["recent_leaves"][0]["site"], "demo-en");
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn ac_adata_22_the_screens_endpoint_answers_the_props_of_the_document() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let screen = post(
        &app,
        Some("ada"),
        "/admin/api/screens/panel",
        json!({ "params": { "site": "demo-en", "panel": "news" }, "query": { "page": "2" } }),
    )
    .await;
    let document = get(&app, Some("ada"), "/admin/sites/demo-en/panels/news?page=2").await;

    assert_eq!(screen.status, 200, "{}", screen.text());
    let data = screen.json()["data"].clone();
    assert_eq!(data["screen"], "panel.list");
    assert_eq!(items(&data["props"]["rows"]).len(), 5);
    assert_eq!(data["props"], page(&document)["props"]);
}

#[laravel::test]
async fn ac_adata_23_only_and_redirects_of_the_screens_endpoint() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let only = post(
        &app,
        Some("ada"),
        "/admin/api/screens/leaf.edit",
        json!({ "params": { "site": "demo-en", "leafId": id(&app, "leaf.helloOxleaf") }, "query": {}, "only": ["revision_count", "nope"] }),
    )
    .await;
    let home = post(
        &app,
        Some("ada"),
        "/admin/api/screens/home",
        json!({ "params": {}, "query": {} }),
    )
    .await;
    let single = post(
        &app,
        Some("ada"),
        "/admin/api/screens/panel",
        json!({ "params": { "site": "demo-en", "panel": "settings" }, "query": {} }),
    )
    .await;

    let props = only.json()["data"]["props"].clone();
    assert_eq!(
        props
            .as_object()
            .map(|props| props.keys().cloned().collect::<Vec<_>>()),
        Some(vec!["revision_count".to_owned()]),
        "{props}"
    );
    assert_eq!(
        home.json()["data"],
        json!({ "redirect": "/admin/sites/demo-en/panels/pages", "replace": false })
    );
    assert_eq!(
        single.json()["data"],
        json!({ "redirect": format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.settings")), "replace": true })
    );
}

#[laravel::test]
async fn ac_adata_24_screens_need_a_session_unless_public() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let pages = json!({ "params": { "site": "demo-en", "panel": "pages" }, "query": {} });

    let denied = post(&app, Some("bob"), "/admin/api/screens/panel", pages.clone()).await;
    let guest = post(&app, None, "/admin/api/screens/panel", pages).await;
    let public = post(
        &app,
        None,
        "/admin/api/screens/auth.invitation",
        json!({ "params": {}, "query": {} }),
    )
    .await;
    let check = post(
        &app,
        None,
        "/admin/api/session/invitation-check",
        json!({ "token": oxleaf::testing::ux::FIXTURE_IVY_INVITATION_TOKEN }),
    )
    .await;

    assert_eq!(denied.status, 403, "{}", denied.text());
    assert_eq!(kind(&denied), "permission_denied");
    assert_eq!(guest.status, 401, "{}", guest.text());
    assert_eq!(kind(&guest), "unauthenticated");
    assert_eq!(public.status, 200, "{}", public.text());
    assert_eq!(public.json()["data"]["screen"], "auth.invitation");
    assert_eq!(check.status, 200, "{}", check.text());
    assert_eq!(check.json()["data"]["token_state"], "pending");
    assert_eq!(check.json()["data"]["email"], "ivy@oxleaf.test");
}

#[laravel::test]
async fn ac_adata_28_reference_summaries_ignore_panels_and_hide_what_is_gone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let body = |site: &str| {
        json!({
            "site": site,
            "leaves": [id(&app, "leaf.contact"), id(&app, "leaf.oldPromo"), "00000000-0000-0000-0000-000000000000", id(&app, "leaf.bHome")],
            "assets": [id(&app, "asset.heroMountains"), id(&app, "asset.oldBanner")],
        })
    };

    let ada = post(
        &app,
        Some("ada"),
        "/admin/api/reads/ref_summaries",
        body("demo-en"),
    )
    .await;
    let nora = post(
        &app,
        Some("nora"),
        "/admin/api/reads/ref_summaries",
        body("demo-en"),
    )
    .await;
    let tess = post(
        &app,
        Some("tess"),
        "/admin/api/reads/ref_summaries",
        body("brand-b-en"),
    )
    .await;
    let many: Vec<String> = (0..201)
        .map(|n| format!("00000000-0000-0000-0000-{n:012}"))
        .collect();
    let too_many = post(
        &app,
        Some("ada"),
        "/admin/api/reads/ref_summaries",
        json!({ "site": "demo-en", "leaves": many, "assets": [] }),
    )
    .await;

    assert_eq!(ada.status, 200, "{}", ada.text());
    let data = ada.json()["data"].clone();
    let contact = &data["leaves"][id(&app, "leaf.contact")];
    assert_eq!(contact["title"], "Contact");
    assert_eq!(contact["path"], "/contact");
    assert_eq!(contact["status"], "draft");
    for gone in [
        id(&app, "leaf.oldPromo"),
        "00000000-0000-0000-0000-000000000000".to_owned(),
        id(&app, "leaf.bHome"),
    ] {
        assert!(data["leaves"][&gone].is_null(), "{gone}: {data:#}");
    }
    assert_eq!(
        data["assets"][id(&app, "asset.heroMountains")]["filename"],
        "hero-mountains.jpg"
    );
    assert!(data["assets"][id(&app, "asset.oldBanner")].is_null());
    assert_eq!(nora.status, 200, "{}", nora.text());
    assert_eq!(nora.json()["data"], data);
    assert_eq!(tess.status, 403, "{}", tess.text());
    assert_eq!(too_many.status, 400, "{}", too_many.text());
    assert_eq!(kind(&too_many), "invalid_input");
}

#[laravel::test]
async fn ac_adata_29_move_preview_answers_the_url_changes_and_writes_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let body = json!({ "leaf": id(&app, "leaf.team"), "parent": id(&app, "leaf.services") });

    let ada = post(
        &app,
        Some("ada"),
        "/admin/api/reads/move_preview",
        body.clone(),
    )
    .await;
    let eddie = post(&app, Some("eddie"), "/admin/api/reads/move_preview", body).await;

    assert_eq!(ada.status, 200, "{}", ada.text());
    assert_eq!(
        ada.json()["data"]["changes"],
        json!([{ "site": "demo-en", "leaf": id(&app, "leaf.team"), "from": "/about/team", "to": "/services/team" }])
    );
    assert_eq!(ada.json()["data"]["redirects"], 1);
    assert_eq!(eddie.status, 403, "{}", eddie.text());
    assert!(app.write_log().is_empty());
    let children = app
        .as_user("ada")
        .read_json(
            "tree_list",
            json!({ "site": "demo-en", "parent": id(&app, "leaf.about") }),
        )
        .await
        .expect("tree_list");
    assert!(
        items(&children)
            .iter()
            .any(|child| child["leaf"] == id(&app, "leaf.team")),
        "{children}"
    );
}

#[laravel::test]
async fn ac_adata_30_the_session_operations_sign_in_store_ui_state_and_sign_out() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let signed_in = post(
        &app,
        None,
        "/admin/api/session/sign-in",
        json!({ "email": "ada@oxleaf.test", "password": FIXTURE_PASSWORD }),
    )
    .await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.text());
    assert_eq!(
        signed_in.json()["data"]["ctx"]["user"]["email"],
        "ada@oxleaf.test"
    );
    let cookie = signed_in
        .header("set-cookie")
        .and_then(|value| value.split(';').next())
        .expect("a session cookie")
        .to_owned();
    let with_cookie = |path: &'static str, body: Value| {
        app.request("POST", path)
            .header("cookie", &cookie)
            .header("origin", "http://localhost:8000")
            .json(body)
            .send()
    };

    let stored = with_cookie(
        "/admin/api/session/ui-state",
        json!({ "sidebar_collapsed": true }),
    )
    .await;
    assert_eq!(stored.status, 200, "{}", stored.text());
    let session = with_cookie("/admin/api/reads/session_get", json!({})).await;
    assert_eq!(
        session.json()["data"]["ui_state"]["sidebar_collapsed"],
        true
    );
    let out = with_cookie("/admin/api/session/sign-out", json!({})).await;
    assert_eq!(out.status, 200, "{}", out.text());
    let after = with_cookie("/admin/api/reads/session_get", json!({})).await;
    assert_eq!(after.status, 401, "{}", after.text());

    let dirk = post(
        &app,
        None,
        "/admin/api/session/sign-in",
        json!({ "email": "dirk@oxleaf.test", "password": FIXTURE_PASSWORD }),
    )
    .await;
    assert_eq!(dirk.status, 401, "{}", dirk.text());
    assert_eq!(kind(&dirk), "unauthenticated");
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn ac_adata_31_the_contract_command_writes_the_committed_files() {
    oxleaf::testing::skip_unless_db!(Db::Sqlite);
    let app = TestApp::fixture(Fixture::Ux).await;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let inputs = root.join("admin/tests/vectors/inputs.json");
    let base = std::env::temp_dir().join(format!("oxleaf-contract-{}", std::process::id()));
    let (one, two) = (base.join("one"), base.join("two"));
    std::fs::create_dir_all(&one).expect("a directory");
    std::fs::create_dir_all(&two).expect("a directory");

    for dir in [&one, &two] {
        let output = app
            .bin("starter")
            .args(&[
                "oxleaf:admin:contract",
                "--out",
                dir.to_str().expect("a path"),
                "--snapshots",
                "--vectors",
                inputs.to_str().expect("a path"),
            ])
            .run()
            .await;
        assert_eq!(output.exit_code, 0, "{}\n{}", output.stdout, output.stderr);
    }

    let names = [
        "contract.gen.json",
        "ux-schema.gen.json",
        "ux-documents.gen.json",
        "vectors.gen.json",
    ];
    for name in names {
        let first = std::fs::read(one.join(name)).expect("written");
        assert_eq!(
            first,
            std::fs::read(two.join(name)).expect("written"),
            "{name}"
        );
        let committed =
            std::fs::read(root.join("admin/tests/fixtures").join(name)).expect("committed");
        assert!(first == committed, "{name} differs from the committed file");
    }
    let types = std::process::Command::new("node")
        .arg(root.join("admin/scripts/gen-contract-types.mjs"))
        .arg(one.join("contract.gen.json"))
        .arg(one.join("contract.gen.ts"))
        .current_dir(root.join("admin"))
        .output()
        .expect("node runs");
    assert!(
        types.status.success(),
        "{}",
        String::from_utf8_lossy(&types.stderr)
    );
    assert!(
        std::fs::read(one.join("contract.gen.ts")).expect("written")
            == std::fs::read(root.join("admin/src/data/contract.gen.ts")).expect("committed"),
        "contract.gen.ts differs from the committed file"
    );

    let contract: Value =
        serde_json::from_slice(&std::fs::read(one.join("contract.gen.json")).expect("written"))
            .expect("JSON");
    for entry in app.resolve::<ActionRegistry>().all() {
        assert!(
            contract["actions"].get(entry.meta.wire_name).is_some(),
            "{}",
            entry.meta.wire_name
        );
    }
    for entry in app.resolve::<ReadRegistry>().all() {
        assert!(
            contract["reads"].get(entry.meta.name).is_some(),
            "{}",
            entry.meta.name
        );
    }
    assert!(contract["reads"].get("ref_summaries").is_some());
    assert_eq!(
        contract["screens"].as_object().map(serde_json::Map::len),
        Some(26)
    );
    std::fs::remove_dir_all(&base).expect("removed");
}

#[laravel::test]
async fn ac_adata_45_sign_in_and_reauth_share_one_limit_per_address() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let attempt = |ip: &'static str, path: &'static str, email: String| {
        app.request("POST", path)
            .client_ip(ip)
            .json(json!({ "email": email, "password": "wrong-password" }))
            .send()
    };

    for (ip, letter, first, last) in [
        (
            "203.0.113.1",
            "n",
            "/admin/api/session/sign-in",
            "/admin/api/session/reauth",
        ),
        (
            "203.0.113.2",
            "m",
            "/admin/api/session/reauth",
            "/admin/api/session/sign-in",
        ),
    ] {
        for n in 1..=30 {
            let response = attempt(ip, first, format!("{letter}{n}@example.test")).await;
            assert_eq!(response.status, 401, "{ip} #{n}: {}", response.text());
            assert_eq!(kind(&response), "unauthenticated");
        }
        let over = attempt(ip, last, format!("{letter}31@example.test")).await;
        assert_eq!(over.status, 429, "{ip}: {}", over.text());
        assert_eq!(kind(&over), "rate_limited");
        assert!(
            over.json()["error"]["retry_after_seconds"]
                .as_u64()
                .is_some_and(|s| s > 0)
        );
    }
    let other = attempt(
        "203.0.113.3",
        "/admin/api/session/sign-in",
        "c1@example.test".to_owned(),
    )
    .await;
    assert_eq!(other.status, 401, "{}", other.text());
    for email in ["n31@example.test", "m31@example.test"] {
        let rows = app
            .database()
            .query(
                "SELECT key FROM oxleaf_throttles WHERE key LIKE $1",
                &[json!(format!("%{email}%"))],
            )
            .await;
        assert!(rows.is_empty(), "{email}: {rows:?}");
    }
}

#[laravel::test]
async fn ac_adata_60_the_sign_in_limit_counts_an_ipv6_network_as_one_address() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let attempt = |ip: String, email: String| {
        app.request("POST", "/admin/api/session/sign-in")
            .client_ip(&ip)
            .json(json!({ "email": email, "password": "wrong-password" }))
            .send()
    };

    for n in 1..=30 {
        let response = attempt(format!("2001:db8:0:1::{n:x}"), format!("v{n}@example.test")).await;
        assert_eq!(response.status, 401, "#{n}: {}", response.text());
    }
    let same = attempt(
        "2001:db8:0:1:ffff::1".to_owned(),
        "v31@example.test".to_owned(),
    )
    .await;
    assert_eq!(same.status, 429, "{}", same.text());
    assert_eq!(kind(&same), "rate_limited");
    let other = attempt("2001:db8:0:2::1".to_owned(), "v32@example.test".to_owned()).await;
    assert_eq!(other.status, 401, "{}", other.text());
}

#[laravel::test]
async fn ac_adata_46_no_framework_session_and_no_csrf_token() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let login = get(&app, None, "/admin/login").await;
    let wrong = post(
        &app,
        None,
        "/admin/api/session/sign-in",
        json!({ "email": "ada@oxleaf.test", "password": "wrong-password" }),
    )
    .await;
    let session = post(&app, Some("ada"), "/admin/api/reads/session_get", json!({})).await;

    for response in [&login, &wrong, &session] {
        for (name, value) in &response.headers {
            if name == "set-cookie" {
                assert!(value.starts_with("oxleaf_session="), "{value}");
            }
        }
    }
    assert_eq!(login.status, 200, "{}", login.text());
    assert!(
        crate::admin_support::boot(&login)
            .get("csrf_token")
            .is_none()
    );
    assert_eq!(session.status, 200, "{}", session.text());
}

/// The SQL of every query the app runs from now on (a listener cannot be removed).
async fn query_log(app: &TestApp) -> Arc<Mutex<Vec<String>>> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let writing = Arc::clone(&log);
    app.scope(async move || {
        laravel::db::listen(move |query| {
            writing
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(query.sql.clone());
        });
    })
    .await;
    log
}

/// The queries of `log` from `from` on whose SQL contains `text`.
fn queries_since(log: &Mutex<Vec<String>>, from: usize, text: &str) -> usize {
    log.lock().unwrap_or_else(PoisonError::into_inner)[from..]
        .iter()
        .filter(|sql| sql.contains(text))
        .count()
}

fn log_len(log: &Mutex<Vec<String>>) -> usize {
    log.lock().unwrap_or_else(PoisonError::into_inner).len()
}

#[laravel::test]
async fn ac_adata_55_the_create_screen_decides_by_placement_and_names_only_a_viewable_panel() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let news = id(&app, "leaf.news");
    let home = id(&app, "leaf.home");
    let long_page = id(&app, "leaf.longPage");
    let brand_b_news = id(&app, "leaf.bNews");
    let team = id(&app, "leaf.team");
    app.as_user("ada")
        .dispatch_json("leaf_delete", json!({ "leaf": long_page }))
        .await
        .expect("leaf.longPage moves to the trash");
    let create = |user: &'static str, site: &'static str, query: String| {
        let app = &app;
        async move {
            get(
                app,
                Some(user),
                &format!("/admin/sites/{site}/leaves/new?{query}"),
            )
            .await
        }
    };

    let article = create("nora", "demo-en", format!("type=article&parent={news}")).await;
    let settings = create("nora", "demo-en", format!("type=settings&parent={news}")).await;
    let page_under_home = create("nora", "demo-en", format!("type=page&parent={home}")).await;
    let ada_article = create("ada", "demo-en", format!("type=article&parent={news}")).await;
    let trashed = create("ada", "demo-en", format!("type=page&parent={long_page}")).await;
    let other_group = create(
        "ada",
        "demo-en",
        format!("type=article&parent={brand_b_news}"),
    )
    .await;
    let no_document = create("ada", "demo-nl", format!("type=page&parent={team}")).await;

    assert_eq!(article.status, 200, "{}", article.text());
    let state = page(&article);
    assert_eq!(state["view"], "leaf.create");
    assert_eq!(state["props"]["content_type"], "article");
    assert_eq!(state["props"]["parent"]["leaf"], news);
    assert_eq!(state["props"]["parent"]["title"], "News");
    assert_eq!(
        state["props"]["breadcrumb"],
        json!({ "panel": null, "ancestors": [] })
    );
    assert_eq!(settings.status, 422, "{}", settings.text());
    assert_eq!(page(&settings)["error"]["kind"], "not_allowed_here");
    assert_eq!(page_under_home.status, 403, "{}", page_under_home.text());
    assert_eq!(page(&page_under_home)["error"]["kind"], "permission_denied");
    assert_eq!(ada_article.status, 200, "{}", ada_article.text());
    assert_eq!(
        page(&ada_article)["props"]["breadcrumb"],
        json!({ "panel": "pages", "ancestors": [{ "leaf": home, "title": "Home" }] })
    );
    for (name, answer) in [
        ("in the trash", &trashed),
        ("of another group", &other_group),
        ("without a document on the site", &no_document),
    ] {
        assert_eq!(answer.status, 422, "{name}: {}", answer.text());
        assert_eq!(page(answer)["error"]["kind"], "not_allowed_here", "{name}");
    }
}

#[laravel::test]
async fn ac_adata_47_a_list_panel_names_where_it_adds_and_its_filter_options() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let ada = get(&app, Some("ada"), "/admin/sites/demo-en/panels/news").await;
    let nora = get(&app, Some("nora"), "/admin/sites/demo-en/panels/news").await;
    let brand_b = get(&app, Some("ada"), "/admin/sites/brand-b-en/panels/news").await;
    let nora_brand_b = get(&app, Some("nora"), "/admin/sites/brand-b-en/panels/news").await;

    for (user, response) in [("ada", &ada), ("nora", &nora)] {
        assert_eq!(response.status, 200, "{user}: {}", response.text());
        let state = page(response);
        assert_eq!(state["view"], "panel.list", "{user}");
        let props = &state["props"];
        assert_eq!(
            props["parent"],
            json!({ "leaf": id(&app, "leaf.news") }),
            "{user}"
        );
        let filters: Vec<&String> = props["filter_options"]
            .as_object()
            .map(|options| options.keys().collect())
            .unwrap_or_default();
        assert_eq!(filters, ["category"], "{user}: {props:#}");
        let titles: Vec<&str> = props["filter_options"]["category"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["title"].as_str())
            .collect();
        assert_eq!(titles, ["Community", "Engineering", "Product"], "{user}");
    }
    assert_eq!(brand_b.status, 200, "{}", brand_b.text());
    let props = page(&brand_b)["props"].clone();
    assert_eq!(props["parent"], json!({ "leaf": id(&app, "leaf.bNews") }));
    assert_eq!(items(&props["rows"]), Vec::<Value>::new(), "{props:#}");
    assert_eq!(props["rows"]["total"], 0);
    assert_eq!(nora_brand_b.status, 403, "{}", nora_brand_b.text());
    assert_eq!(page(&nora_brand_b)["error"]["kind"], "permission_denied");
}

#[laravel::test]
async fn ac_adata_48_a_tree_panel_loads_its_root_with_its_children_or_matches() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let plain = get(&app, Some("ada"), "/admin/sites/demo-en/panels/pages").await;
    let searched = get(
        &app,
        Some("ada"),
        "/admin/sites/demo-en/panels/pages?q=team",
    )
    .await;
    let nora = get(&app, Some("nora"), "/admin/sites/demo-en/panels/pages").await;

    assert_eq!(plain.status, 200, "{}", plain.text());
    let state = page(&plain);
    assert_eq!(state["view"], "panel.tree");
    let root = &state["props"]["root"];
    assert_eq!(root["item"]["leaf"], id(&app, "leaf.home"), "{root:#}");
    let children: Vec<String> = items(&root["children"])
        .iter()
        .filter_map(|item| item["leaf"].as_str().map(str::to_owned))
        .collect();
    for name in [
        "leaf.about",
        "leaf.services",
        "leaf.contact",
        "leaf.spring",
        "leaf.longPage",
    ] {
        assert!(children.contains(&id(&app, name)), "{name}: {root:#}");
    }
    assert!(!children.contains(&id(&app, "leaf.team")), "{root:#}");
    for (name, panel) in [("leaf.news", "news"), ("leaf.categories", "categories")] {
        let row = items(&root["children"])
            .into_iter()
            .find(|item| item["leaf"] == id(&app, name));
        assert_eq!(
            row.map(|row| row["children_panel"].clone()),
            Some(json!(panel)),
            "{name}: {root:#}"
        );
    }
    assert!(
        items(&root["children"])
            .iter()
            .all(|item| item.get("matched").is_none()),
        "{root:#}"
    );
    assert_eq!(searched.status, 200, "{}", searched.text());
    let root = page(&searched)["props"]["root"].clone();
    assert_eq!(root["item"]["leaf"], id(&app, "leaf.home"), "{root:#}");
    let matches = items(&root["children"]);
    let matched = |name: &str| {
        matches
            .iter()
            .find(|item| item["leaf"] == id(&app, name))
            .map(|item| item["matched"].clone())
    };
    assert_eq!(matched("leaf.team"), Some(json!(true)), "{root:#}");
    assert_eq!(matched("leaf.about"), Some(json!(false)), "{root:#}");
    assert!(
        matches
            .iter()
            .filter(|item| item["matched"] == json!(true))
            .all(|item| item["leaf"] == id(&app, "leaf.team")),
        "{root:#}"
    );
    assert_eq!(nora.status, 403, "{}", nora.text());
    assert_eq!(page(&nora)["error"]["kind"], "permission_denied");
}

/// A partial reload of a screen (`only`) records neither the leaf nor the site again: the full
/// load did (review finding RV-026). It carries no AC ID.
#[laravel::test]
async fn a_partial_reload_records_no_recent_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let team = format!("/admin/sites/demo-en/leaves/{}", id(&app, "leaf.team"));
    assert_eq!(get(&app, Some("ada"), &team).await.status, 200);

    let reload = post(
        &app,
        Some("ada"),
        "/admin/api/screens/leaf.edit",
        json!({ "params": { "site": "demo-nl", "leafId": id(&app, "leaf.about") }, "query": {}, "only": ["leaf"] }),
    )
    .await;
    let session = post(&app, Some("ada"), "/admin/api/reads/session_get", json!({})).await;

    assert_eq!(reload.status, 200, "{}", reload.text());
    let state = &session.json()["data"]["ui_state"];
    assert_eq!(state["last_site"], "demo-en", "{state}");
    assert_eq!(
        state["recent_leaves"][0]["leaf"],
        id(&app, "leaf.team"),
        "{state}"
    );
}

/// The `access` prop of the edit screen reads the principal's assignments twice (the access
/// summary and the actions on the leaf), not once per site and action (review finding RV-026).
/// It carries no AC ID.
#[laravel::test]
async fn the_edit_screen_reads_the_assignments_once_for_every_site_and_action() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let log = query_log(&app).await;
    let body = |only: Value| json!({ "params": { "site": "demo-en", "leafId": id(&app, "leaf.helloOxleaf") }, "query": {}, "only": only });

    // The app's first request reads what later requests find cached; it is not measured.
    let first = post(
        &app,
        Some("nora"),
        "/admin/api/screens/leaf.edit",
        body(json!(["leaf"])),
    )
    .await;
    assert_eq!(first.status, 200, "{}", first.text());
    let start = log_len(&log);
    let without = post(
        &app,
        Some("nora"),
        "/admin/api/screens/leaf.edit",
        body(json!(["leaf"])),
    )
    .await;
    let baseline = queries_since(&log, start, "oxleaf_role_assignments");
    let start = log_len(&log);
    let with = post(
        &app,
        Some("nora"),
        "/admin/api/screens/leaf.edit",
        body(json!(["leaf", "access"])),
    )
    .await;
    let reads = queries_since(&log, start, "oxleaf_role_assignments");

    assert_eq!(without.status, 200, "{}", without.text());
    assert_eq!(with.status, 200, "{}", with.text());
    let access = &with.json()["data"]["props"]["access"];
    for site in ["demo-en", "demo-nl"] {
        let actions = access[site].as_array().cloned().unwrap_or_default();
        assert!(actions.contains(&json!("edit")), "{site}: {access}");
    }
    assert!(
        reads <= baseline + 2,
        "{reads} assignment reads with access, {baseline} without"
    );
}

/// `ref_summaries` reads the leaves and the assets in a fixed number of queries, however many it
/// summarizes (review finding RV-026). It carries no AC ID.
#[laravel::test]
async fn reference_summaries_cost_the_same_queries_for_one_or_many() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let log = query_log(&app).await;
    let summarize = |leaves: &[&str], assets: &[&str]| {
        json!({
            "site": "demo-en",
            "leaves": leaves.iter().map(|name| id(&app, name)).collect::<Vec<_>>(),
            "assets": assets.iter().map(|name| id(&app, name)).collect::<Vec<_>>(),
        })
    };

    // The app's first request reads what later requests find cached; it is not measured.
    let first = post(
        &app,
        Some("ada"),
        "/admin/api/reads/ref_summaries",
        summarize(&["leaf.contact"], &["asset.heroMountains"]),
    )
    .await;
    assert_eq!(first.status, 200, "{}", first.text());
    let start = log_len(&log);
    let one = post(
        &app,
        Some("ada"),
        "/admin/api/reads/ref_summaries",
        summarize(&["leaf.contact"], &["asset.heroMountains"]),
    )
    .await;
    let one_count = log_len(&log) - start;
    let start = log_len(&log);
    let many = post(
        &app,
        Some("ada"),
        "/admin/api/reads/ref_summaries",
        summarize(
            &[
                "leaf.contact",
                "leaf.about",
                "leaf.services",
                "leaf.team",
                "leaf.home",
            ],
            &["asset.heroMountains", "asset.teamAda"],
        ),
    )
    .await;
    let many_count = log_len(&log) - start;

    assert_eq!(one.status, 200, "{}", one.text());
    assert_eq!(many.status, 200, "{}", many.text());
    let data = many.json()["data"].clone();
    assert_eq!(data["leaves"][id(&app, "leaf.team")]["title"], "Team");
    assert_eq!(
        data["assets"][id(&app, "asset.teamAda")]["filename"],
        "ada.jpg"
    );
    assert_eq!(
        many_count, one_count,
        "{many_count} queries for five leaves and two assets, {one_count} for one of each"
    );
}

/// The JSON Schema an entry of a `ref_summaries` output member declares: the definition its
/// `additionalProperties` refers to, beside `null`.
fn summary_schema<'a>(contract: &'a Value, member: &str) -> &'a Value {
    let output = &contract["reads"]["ref_summaries"]["output"];
    let entry = &output["properties"][member]["additionalProperties"];
    let reference = entry["anyOf"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(std::iter::once(entry))
        .find_map(|schema| schema["$ref"].as_str())
        .unwrap_or_else(|| panic!("{member}: no definition in {entry}"));
    let name = reference.rsplit('/').next().unwrap_or_default();
    &output["$defs"][name]
}

/// The members of an object, sorted.
fn member_names(value: &Value) -> Vec<String> {
    let mut names: Vec<String> = value
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    names
}

/// The entries of `ref_summaries` have exactly the members its generated schema declares, all of
/// them required, so the admin's types describe what the read answers (review finding RV-027).
/// It carries no AC ID.
#[laravel::test]
async fn reference_summaries_have_the_shape_their_schema_declares() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(root.join("admin/tests/fixtures/contract.gen.json"))
        .expect("the generated contract");
    let contract: Value = serde_json::from_str(&text).expect("JSON");

    let answer = post(
        &app,
        Some("ada"),
        "/admin/api/reads/ref_summaries",
        json!({
            "site": "demo-en",
            "leaves": [id(&app, "leaf.contact")],
            "assets": [id(&app, "asset.heroMountains")],
        }),
    )
    .await;

    assert_eq!(answer.status, 200, "{}", answer.text());
    let data = answer.json()["data"].clone();
    for (member, entry) in [
        ("leaves", &data["leaves"][id(&app, "leaf.contact")]),
        ("assets", &data["assets"][id(&app, "asset.heroMountains")]),
    ] {
        let schema = summary_schema(&contract, member);
        let declared = member_names(&schema["properties"]);
        assert!(!declared.is_empty(), "{member}: {schema}");
        assert_eq!(member_names(entry), declared, "{member}: {entry}");
        let mut required: Vec<String> = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        required.sort();
        assert_eq!(required, declared, "{member}: {schema}");
    }
}

/// `ref_summaries` answers an identifier that its input names twice, or in another letter case,
/// the same as one it names once (review finding RV-134). It carries no AC ID.
#[laravel::test]
async fn reference_summaries_answer_a_repeated_identifier_every_time() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hero = id(&app, "asset.heroMountains");
    let contact = id(&app, "leaf.contact");

    let answer = post(
        &app,
        Some("ada"),
        "/admin/api/reads/ref_summaries",
        json!({
            "site": "demo-en",
            "leaves": [contact, contact, contact.to_uppercase()],
            "assets": [hero, hero, hero.to_uppercase()],
        }),
    )
    .await;

    assert_eq!(answer.status, 200, "{}", answer.text());
    let data = answer.json()["data"].clone();
    for spelling in [hero.clone(), hero.to_uppercase()] {
        assert_eq!(
            data["assets"][&spelling]["filename"], "hero-mountains.jpg",
            "{spelling}: {data:#}"
        );
    }
    for spelling in [contact.clone(), contact.to_uppercase()] {
        assert_eq!(
            data["leaves"][&spelling]["title"], "Contact",
            "{spelling}: {data:#}"
        );
    }
}

/// Products in the full tree and a panel limited to the product itself.
async fn owned_editor() -> TestApp {
    use crate::schemas::owned::{Page, Product, Swatch, Variant};
    use oxleaf::prelude::{Panel, Role};
    use oxleaf::testing::{SeedUser, seed::By};

    let app = TestApp::builder()
        .configure(|ox| {
            ox.content_type::<Page>();
            ox.content_type::<Product>();
            ox.content_type::<Variant>();
            ox.content_type::<Swatch>();
            ox.site_group("shop", |group| {
                group.site("shop-en", |site| site.locale("en"));
                group.site("shop-nl", |site| site.locale("nl").prefix("/nl"));
                group.panels(
                    "Shop",
                    [
                        Panel::tree("Pages").from("/"),
                        Panel::single("Chair").leaf("/chair"),
                    ],
                );
            });
            for role in Role::defaults() {
                ox.role(role);
            }
        })
        .user(SeedUser {
            name: "Local Manager",
            email: "local@shop.test",
            admin_language: "en",
            assignments: vec![("publisher", "shop-en", Some(vec!["pages"]))],
        })
        .user(SeedUser {
            name: "Limited Editor",
            email: "limited@shop.test",
            admin_language: "en",
            assignments: vec![("editor", "shop", Some(vec!["chair"]))],
        })
        .build()
        .await;
    let mut seed = app.seed();
    for (name, kind, parent, slug) in [
        ("home", "page", None, ""),
        ("chair", "product", Some("home"), "chair"),
        ("red", "variant", Some("chair"), "red"),
    ] {
        seed.leaf(
            name,
            kind,
            parent,
            "shop-en",
            slug,
            json!({"title":name}),
            By::System,
        )
        .await;
        seed.localize(name, "shop-nl", slug, json!({"title":name}), By::System)
            .await;
    }
    seed.leaf(
        "sample",
        "swatch",
        Some("red"),
        "shop-en",
        "sample",
        json!({"title":"Sample"}),
        By::System,
    )
    .await;
    seed.leaf(
        "blue",
        "variant",
        Some("chair"),
        "shop-en",
        "blue",
        json!({"title":"Blue"}),
        By::System,
    )
    .await;
    app
}

async fn owned_section(app: &TestApp, user: &str) -> Value {
    let response = post(
        app,
        Some(user),
        "/admin/api/screens/leaf.edit",
        json!({
            "params": {"site": "shop-en", "leafId":id(app,"chair")},
            "query": {}, "only": ["owned_children"]
        }),
    )
    .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let mut props = response.json()["data"]["props"].clone();
    assert_eq!(props.as_object().unwrap().len(), 1, "{props}");
    props["owned_children"].take()
}

#[laravel::test]
async fn ac_adata_57_owned_children_use_their_own_panel_and_subtree_permissions() {
    let app = owned_editor().await;
    let limited = owned_section(&app, "limited").await;
    assert_eq!(limited, json!({"add":[], "items":[]}));
    let local = owned_section(&app, "local").await;
    assert_eq!(local["add"], json!(["variant"]));
    let items = local["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    // Red also exists on shop-nl, where this publisher cannot move it.
    assert_eq!(items[0]["leaf"], id(&app, "red"));
    assert_eq!(items[0]["can_reorder"], false);
    assert_eq!(items[1]["leaf"], id(&app, "blue"));
    assert_eq!(items[1]["can_reorder"], true);
    let refused = app
        .as_user("local")
        .dispatch_json(
            "leaf_reorder",
            json!({
                "leaf":id(&app,"red"),"position":{"after":id(&app,"blue")}
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.kind, oxleaf::ErrorKind::PermissionDenied);
}

#[laravel::test]
async fn ac_adata_58_scoped_reorder_checks_are_batched_across_children() {
    use oxleaf::testing::seed::By;
    let app = owned_editor().await;
    owned_section(&app, "local").await;
    let (few, small) = app.count_statements(owned_section(&app, "local")).await;
    let mut seed = app.seed();
    for n in 0..20 {
        let name = format!("variant-{n}");
        seed.leaf(
            &name,
            "variant",
            Some("chair"),
            "shop-en",
            &name,
            json!({"title":name}),
            By::System,
        )
        .await;
    }
    let (many, large) = app.count_statements(owned_section(&app, "local")).await;
    assert_eq!(few["items"].as_array().unwrap().len(), 2);
    assert_eq!(many["items"].as_array().unwrap().len(), 22);
    assert_eq!(small, large);
}
