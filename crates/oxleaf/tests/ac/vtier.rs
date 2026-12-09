//! VTIER: validation in two tiers. A write with a save-tier problem stores nothing; a write whose
//! only problems are of the publish tier succeeds.
//!
//! Every test runs on both databases.

use oxleaf::action::Handle;
use oxleaf::editorial::{CreateLeaf, LeafSaved, Status, UpdateLeaf};
use oxleaf::id::LeafId;
use oxleaf::storage::Version;
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

fn leaf(name: &str) -> LeafId {
    fixture_id(name).to_string().parse().expect("a leaf id")
}

/// The working draft of a leaf of the UX fixture on a site, as `user` reads it.
async fn draft(app: &TestApp, user: &str, name: &str, site: &str) -> Value {
    app.as_user(user)
        .read_json(
            "leaf_get",
            json!({ "leaf": fixture_id(name).to_string(), "site": site }),
        )
        .await
        .unwrap_or_else(|error| panic!("{user} reads {name} on {site}: {error}"))
}

fn version_of(detail: &Value) -> Version {
    Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1")
}

/// `user` saves `fields` on a leaf of the UX fixture at the version `user` reads.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn save(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    fields: Value,
) -> Result<LeafSaved, Error> {
    let base = version_of(&draft(app, user, name, site).await);
    app.as_user(user)
        .dispatch(UpdateLeaf {
            leaf: leaf(name),
            site: Handle::new(site).expect("a handle"),
            base_version: base,
            fields: Some(fields.as_object().expect("an object").clone()),
            slug: None,
            autosave_run: None,
        })
        .await
}

/// The problems of a `ValidationFailed` error as JSON.
fn problems(error: &Error) -> Vec<Value> {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    error.to_json()["error"]["problems"]
        .as_array()
        .expect("problems")
        .clone()
}

/// The total of `audit_list` as `ada`: "the audit count".
async fn audit_count(app: &TestApp) -> u64 {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log")["total"]
        .as_u64()
        .expect("a total")
}

#[laravel::test]
async fn ac_vtier_04_a_new_leaf_with_empty_required_fields_is_saved_as_a_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let created = app
        .as_user("eddie")
        .dispatch(CreateLeaf {
            site: Handle::new("demo-en").expect("a handle"),
            content_type: Handle::new("article").expect("a handle"),
            parent: Some(
                fixture_id("leaf.news")
                    .to_string()
                    .parse()
                    .expect("a leaf id"),
            ),
            position: None,
            slug: None,
            fields: json!({ "title": "No category" })
                .as_object()
                .expect("an object")
                .clone(),
        })
        .await
        .expect("publish-tier problems do not block saving");

    assert_eq!(created.status, Status::Draft);
    let detail = app
        .as_user("eddie")
        .read_json(
            "leaf_get",
            json!({ "leaf": created.leaf, "site": "demo-en" }),
        )
        .await
        .expect("eddie reads the new leaf");
    let keys: Vec<&str> = detail["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .filter(|problem| problem["tier"] == "publish")
        .filter_map(|problem| problem["path"].as_str())
        .collect();
    assert!(
        keys.contains(&"category") && keys.contains(&"published_at"),
        "the required fields are still empty: {detail:#}"
    );
}

#[laravel::test]
async fn ac_vtier_01_a_save_with_an_empty_required_field_succeeds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    assert_eq!(
        draft(&app, "eddie", "leaf.releaseNotes", "demo-en").await["fields"]["category"],
        Value::Null,
        "the required category is empty"
    );

    save(
        &app,
        "eddie",
        "leaf.releaseNotes",
        "demo-en",
        json!({ "title": "Release notes 0.2" }),
    )
    .await
    .expect("a publish-tier problem does not block saving");

    assert_eq!(
        draft(&app, "eddie", "leaf.releaseNotes", "demo-en").await["fields"]["title"],
        "Release notes 0.2"
    );
}

#[laravel::test]
async fn ac_vtier_02_a_save_with_a_save_tier_problem_stores_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await);
    let revisions = app
        .storage()
        .revisions(leaf("leaf.helloOxleaf"), "demo-en")
        .await
        .expect("revisions")
        .len();
    let audit = audit_count(&app).await;

    let error = save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "summary": "a".repeat(301) }),
    )
    .await
    .expect_err("the summary is too long");

    assert_eq!(
        problems(&error),
        [
            json!({ "path": "summary", "key": "validation.maxLength", "args": { "max": 300 }, "tier": "save" })
        ]
    );
    assert_eq!(
        version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await),
        before
    );
    assert_eq!(
        app.storage()
            .revisions(leaf("leaf.helloOxleaf"), "demo-en")
            .await
            .expect("revisions")
            .len(),
        revisions
    );
    assert_eq!(audit_count(&app).await, audit);
}

#[laravel::test]
async fn ac_vtier_03_a_problem_inside_an_embedded_struct_has_its_path() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut seo = draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await["fields"]["seo"].clone();
    seo["meta_title"] = Value::from("m".repeat(61));

    let error = save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "seo": seo }),
    )
    .await
    .expect_err("the meta title is too long");

    assert_eq!(
        problems(&error),
        [
            json!({ "path": "seo.meta_title", "key": "validation.maxLength", "args": { "max": 60 }, "tier": "save" })
        ]
    );
}

#[laravel::test]
async fn ac_vtier_09_more_relations_than_the_maximum_block_saving() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await);
    let related: Vec<String> = [
        "leaf.winterSale",
        "leaf.generated01",
        "leaf.generated02",
        "leaf.generated03",
    ]
    .iter()
    .map(|name| fixture_id(name).to_string())
    .collect();

    let error = save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "related": related }),
    )
    .await
    .expect_err("four related articles, three at most");

    assert_eq!(
        problems(&error),
        [
            json!({ "path": "related", "key": "validation.maxChoices", "args": { "max": 3 }, "tier": "save" })
        ]
    );
    assert_eq!(
        version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await),
        before
    );
}

#[laravel::test]
async fn ac_vtier_06_a_save_tier_problem_over_mcp_stores_nothing() {
    use oxleaf::testing::ux::FIXTURE_AGENT_TOKEN;

    let app = TestApp::fixture(Fixture::Ux).await;
    let before = version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await);
    let v =
        crate::mcp::agent_version(&app, FIXTURE_AGENT_TOKEN, "leaf.helloOxleaf", "demo-en").await;

    let response = crate::mcp::call_tool(
        &app,
        FIXTURE_AGENT_TOKEN,
        "leaf_update",
        crate::mcp::update_arguments(
            &app,
            "leaf.helloOxleaf",
            "demo-en",
            v,
            json!({ "summary": "a".repeat(301) }),
        ),
    )
    .await;

    let error = crate::mcp::tool_error(&response);
    assert_eq!(error["kind"], "validation_failed", "{error:#}");
    let problems = error["problems"].as_array().expect("problems");
    assert_eq!(problems.len(), 1, "{error:#}");
    assert_eq!(problems[0]["key"], "validation.maxLength");
    assert_eq!(
        version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await),
        before
    );
}

#[laravel::test]
async fn ac_vtier_07_a_save_tier_problem_through_the_cli_exits_7_and_stores_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let v = version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await);
    let args = crate::cli::leaf_update_args(
        &app,
        Some("ada@oxleaf.test"),
        "leaf.helloOxleaf",
        "demo-en",
        v.get(),
        r#"{"author_email":"not-an-email"}"#,
    );

    let output = crate::cli::starter(&app, &args, &[]).await;

    assert_eq!(output.exit_code, 7, "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = crate::cli::one_json_line(&output.stderr);
    assert_eq!(error["error"]["kind"], "validation_failed", "{error}");
    let keys: Vec<&Value> = error["error"]["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|problem| &problem["key"])
        .collect();
    assert!(keys.contains(&&json!("validation.email")), "{error}");
    assert_eq!(
        version_of(&draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await),
        v
    );
}

#[laravel::test]
async fn ac_vtier_05_an_empty_required_field_blocks_publishing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let revisions = crate::revision::revision_count(&app, "leaf.releaseNotes", "demo-en").await;

    let error = crate::publish::publish_now(&app, "paula", "leaf.releaseNotes", "demo-en")
        .await
        .expect_err("category is empty");

    assert_eq!(
        problems(&error),
        [
            json!({ "path": "category", "key": "validation.required", "args": {}, "tier": "publish" })
        ]
    );
    let release = draft(&app, "ada", "leaf.releaseNotes", "demo-en").await;
    assert_eq!(release["status"], "draft", "{release:#}");
    assert_eq!(release["live"], Value::Null);
    assert_eq!(
        crate::revision::revision_count(&app, "leaf.releaseNotes", "demo-en").await,
        revisions
    );
}

#[laravel::test]
async fn ac_vtier_08_fewer_columns_than_the_minimum_save_but_do_not_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let about = draft(&app, "paula", "leaf.about", "demo-en").await;
    let mut blocks = about["fields"]["blocks"].clone();
    let columns = fixture_id("uid.aboutColumns").to_string();
    let block = blocks
        .as_array_mut()
        .expect("blocks")
        .iter_mut()
        .find(|block| block["_uid"] == columns)
        .expect("the Columns block");
    let kept = block["columns"][0].clone();
    block["columns"] = json!([kept]);

    let saved = save(
        &app,
        "paula",
        "leaf.about",
        "demo-en",
        json!({ "blocks": blocks }),
    )
    .await
    .expect("a save with one column succeeds");
    let error = app
        .as_user("paula")
        .dispatch(crate::publish::publish(
            "leaf.about",
            "demo-en",
            saved.version,
        ))
        .await
        .expect_err("the Columns block needs two columns to publish");

    let found = problems(&error);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["path"], format!("blocks.{columns}.columns"));
    assert_eq!(found[0]["key"], "blocks.min");
    assert_eq!(found[0]["tier"], "publish");
}

#[laravel::test]
async fn ac_vtier_13_an_empty_required_field_blocks_a_scheduled_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = crate::publish::schedule_now(
        &app,
        "paula",
        "leaf.releaseNotes",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        None,
    )
    .await
    .expect_err("category is empty");

    let found = problems(&error);
    assert!(
        found.iter().any(|problem| problem["path"] == "category"
            && problem["key"] == "validation.required"
            && problem["tier"] == "publish"),
        "{found:#?}"
    );
    assert_eq!(
        draft(&app, "ada", "leaf.releaseNotes", "demo-en").await["schedule"],
        Value::Null
    );
}

/// `ada` publishes a leaf of the UX fixture on `demo-en` at its current version.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn publish_now_as_ada(app: &TestApp, name: &str) -> Result<Value, Error> {
    let version = crate::publish::version(app, name, "demo-en").await;
    app.as_user("ada")
        .dispatch_json(
            "leaf_publish",
            json!({
                "leaf": fixture_id(name).to_string(),
                "site": "demo-en",
                "base_version": version.get(),
            }),
        )
        .await
}

#[laravel::test]
async fn ac_vtier_10_a_trashed_asset_is_a_missing_item_that_blocks_publishing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::restore_as(&app, "ada", "leaf.oldPromo")
        .await
        .expect("restored");

    let error = publish_now_as_ada(&app, "leaf.oldPromo")
        .await
        .expect_err("the banner is in the trash");

    let problems = crate::publish::problems(&error);
    assert_eq!(
        problems,
        [
            json!({ "path": "hero_image", "key": "validation.missingItem", "args": {}, "tier": "publish" })
        ]
    );
}

#[laravel::test]
async fn ac_vtier_11_a_missing_item_does_not_block_saving() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::restore_as(&app, "ada", "leaf.oldPromo")
        .await
        .expect("restored");

    crate::publish::save_now(
        &app,
        "ada",
        "leaf.oldPromo",
        "demo-en",
        json!({ "summary": "Back again." }),
    )
    .await;

    assert_eq!(
        crate::publish::get(&app, "leaf.oldPromo", "demo-en").await["fields"]["summary"],
        "Back again."
    );
}

#[laravel::test]
async fn ac_vtier_12_missing_items_come_in_the_order_of_the_references() {
    let app = TestApp::fixture(Fixture::Ux).await;
    crate::bin::delete_as(&app, "paula", "leaf.catCommunity")
        .await
        .expect("community is only referenced from the trash");
    crate::bin::restore_as(&app, "ada", "leaf.oldPromo")
        .await
        .expect("restored");

    let error = publish_now_as_ada(&app, "leaf.oldPromo")
        .await
        .expect_err("two references are missing");

    let missing: Vec<Value> = crate::publish::problems(&error)
        .into_iter()
        .filter(|problem| problem["key"] == "validation.missingItem")
        .map(|problem| problem["path"].clone())
        .collect();
    assert_eq!(missing, [json!("category"), json!("hero_image")]);
}
