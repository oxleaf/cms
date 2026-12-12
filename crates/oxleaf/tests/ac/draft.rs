//! DRAFT: the working draft of a leaf on a site: creating a leaf and writing its document.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others check what the
//! ACs stand on: the revision, audit entry, event and write log of a `CreateLeaf` and of an
//! `UpdateLeaf`, the save tier of their `fields`, the version check and the order of the checks.
//! Every test runs on both databases.

use oxleaf::action::{ContentEvent, ErrorData, Handle};
use oxleaf::editorial::{CreateLeaf, LeafSaved, Status, UpdateLeaf};
use oxleaf::id::LeafId;
use oxleaf::storage::{StampActor, StampSource, Version};
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Map, Value, json};

/// The UUID string of a symbolic name of the UX fixture.
fn id(name: &str) -> String {
    fixture_id(name).to_string()
}

/// The leaf id of a symbolic name of the UX fixture.
fn leaf(name: &str) -> LeafId {
    id(name).parse().expect("a leaf id")
}

fn handle(text: &str) -> Handle {
    Handle::new(text).expect("a handle")
}

fn fields(value: Value) -> Map<String, Value> {
    value.as_object().expect("an object").clone()
}

/// `CreateLeaf` of an article under `leaf.news` on a site with the given fields.
fn article(site: &str, value: Value) -> CreateLeaf {
    CreateLeaf {
        site: handle(site),
        content_type: handle("article"),
        parent: Some(leaf("leaf.news")),
        position: None,
        slug: None,
        fields: fields(value),
    }
}

/// The children of `leaf.news` on a site as `ada` sees them.
async fn news_children(app: &TestApp, site: &str) -> Value {
    app.as_user("ada")
        .read_json(
            "tree_list",
            json!({ "site": site, "parent": id("leaf.news"), "per_page": 200 }),
        )
        .await
        .expect("ada lists the children of news")
}

/// The newest entry of `audit_list` as `ada`, and the total.
async fn newest_audit_entry(app: &TestApp) -> (Value, u64) {
    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    (
        page["items"][0].clone(),
        page["total"].as_u64().expect("a total"),
    )
}

/// The problems of a `ValidationFailed` error as JSON.
fn problems(error: &Error) -> Vec<Value> {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    match &error.data {
        ErrorData::ValidationFailed { problems } => problems
            .iter()
            .map(|problem| serde_json::to_value(problem).expect("serializes"))
            .collect(),
        other => panic!("no problems: {other:?}"),
    }
}

#[laravel::test]
async fn ac_draft_06_a_new_leaf_is_a_draft_with_one_revision_on_its_site_only() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let created = app
        .as_user("eddie")
        .dispatch(article("demo-en", json!({ "title": "Draft idea" })))
        .await
        .expect("eddie creates the article");

    assert_eq!(created.version, Version::FIRST);
    assert_eq!(created.revision, 1);
    assert_eq!(created.status, Status::Draft);
    assert_eq!(created.slug, "draft-idea");
    assert_eq!(created.path, "/news/draft-idea");
    let new = created.leaf.to_string();
    let revisions = app
        .as_user("eddie")
        .read_json("revision_list", json!({ "leaf": new, "site": "demo-en" }))
        .await
        .expect("eddie lists the revisions");
    let items = revisions["items"].as_array().expect("an items array");
    assert_eq!(items.len(), 1, "{revisions:#}");
    assert_eq!(items[0]["event"], "created");
    let dutch = app
        .as_user("ada")
        .read_json("leaf_get", json!({ "leaf": new, "site": "demo-nl" }))
        .await
        .expect("ada reads the new leaf on demo-nl");
    assert_eq!(dutch["status"], "disabled", "{dutch:#}");
}

#[laravel::test]
async fn ac_draft_07_a_translator_may_not_create_a_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = news_children(&app, "demo-nl").await;

    let error = app
        .as_user("tess")
        .dispatch(article("demo-nl", json!({ "title": "Nieuw" })))
        .await
        .expect_err("translate is not enough to create");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(news_children(&app, "demo-nl").await, before);
}

#[laravel::test]
async fn ac_draft_08_creating_a_leaf_is_audited_and_emits_leaf_created() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let created = app
        .as_user("eddie")
        .dispatch(article("demo-en", json!({ "title": "Draft idea" })))
        .await
        .expect("eddie creates the article");

    let (entry, _) = newest_audit_entry(&app).await;

    assert_eq!(entry["code"], "created", "{entry:#}");
    assert_eq!(entry["action"], "CreateLeaf");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], id("user.eddie"));
    assert_eq!(entry["source"], "admin");
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(entry["target"]["label"], "Draft idea");
    assert_eq!(entry["target"]["id"], created.leaf.to_string());
    let events = app.events();
    let event = events
        .iter()
        .find(|event| event.name() == "LeafCreated")
        .expect("LeafCreated was emitted");
    let json = event.to_json();
    assert_eq!(json["leaf"], created.leaf.to_string(), "{json:#}");
    assert_eq!(json["site"], "demo-en");
}

#[laravel::test]
async fn a_new_leaf_has_version_1_revision_1_one_audit_entry_one_event_and_one_write() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let (_, audit_before) = newest_audit_entry(&app).await;

    let created = app
        .as_user("eddie")
        .dispatch(article("demo-en", json!({ "title": "Draft idea" })))
        .await
        .expect("eddie creates the article");

    assert_eq!(
        created,
        LeafSaved {
            leaf: created.leaf,
            site: "demo-en".to_owned(),
            version: Version::FIRST,
            revision: 1,
            status: Status::Draft,
            slug: "draft-idea".to_owned(),
            path: "/news/draft-idea".to_owned(),
            synced_sites: Vec::new(),
            sync_skipped: Vec::new(),
        }
    );
    let revisions = app
        .storage()
        .revisions(created.leaf, "demo-en")
        .await
        .expect("revisions");
    assert_eq!(revisions.len(), 1, "{revisions:#?}");
    let revision = &revisions[0];
    assert_eq!((revision.number, revision.event.as_str()), (1, "created"));
    assert_eq!(revision.details, Some(json!({})));
    assert_eq!(revision.autosave_run, None);
    assert!(
        matches!(revision.actor, StampActor::User(user) if user.to_string() == id("user.eddie")),
        "{:?}",
        revision.actor
    );
    assert_eq!(revision.source, StampSource::Admin);
    assert_eq!(revision.actor_names.name.as_deref(), Some("Eddie Editor"));
    let draft = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": created.leaf, "site": "demo-en" }),
        )
        .await
        .expect("ada reads the new leaf");
    assert_eq!(draft["fields"]["title"], "Draft idea");
    assert_eq!(draft["fields"]["format"], "standard", "the default");
    assert_eq!(draft["draft"]["revision"], 1);
    assert_eq!(draft["live"], Value::Null);
    let nl = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": created.leaf, "site": "demo-nl" }),
        )
        .await
        .expect("ada reads the new leaf on demo-nl");
    assert_eq!(nl["status"], "disabled", "{nl:#}");
    assert_eq!(nl["version"], Value::Null);

    let (entry, audit_after) = newest_audit_entry(&app).await;
    assert_eq!(audit_after, audit_before + 1);
    assert_eq!(entry["site_group"], "demo");
    assert_eq!(entry["target"]["kind"], "leaf");
    assert_eq!(
        entry["details"],
        json!({ "content_type": "article", "parent": id("leaf.news"), "revision": 1 })
    );
    let events = app.events();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].to_json(),
        json!({
            "event": "LeafCreated",
            "action": "CreateLeaf",
            "actor": { "kind": "user", "user": id("user.eddie") },
            "source": "admin",
            "at": "2026-12-01T12:00:00Z",
            "leaf": created.leaf.to_string(),
            "site": "demo-en",
            "content_type": "article",
            "parent": id("leaf.news"),
        })
    );
    let writes = app.write_log();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].action, "CreateLeaf");
}

#[laravel::test]
async fn a_home_leaf_or_a_data_leaf_has_no_parent_in_the_audit_details_and_the_event() {
    let app = crate::schemas::tree::build().await;

    let created = app
        .as_user("root")
        .dispatch_json(
            "leaf_create",
            json!({ "site": "main-en", "content_type": "folder", "fields": { "title": "Lists" } }),
        )
        .await
        .expect("root creates a folder under /_data");

    let page = app
        .as_system()
        .read_json("audit_list", json!({}))
        .await
        .expect("the system actor reads the audit log");
    let entry = &page["items"][0];
    assert_eq!(
        entry["details"],
        json!({ "content_type": "folder", "parent": null, "revision": 1 })
    );
    assert_eq!(app.events()[0].to_json()["parent"], Value::Null);
    assert_eq!(created["path"], "/_data/lists");
}

#[laravel::test]
async fn content_problems_come_first_and_the_slug_problem_after_them() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut input = article(
        "demo-en",
        json!({ "title": "Too long", "summary": "a".repeat(301), "titel": "Hallo" }),
    );
    input.slug = Some("!!!".to_owned());

    let error = app
        .as_user("ada")
        .dispatch(input)
        .await
        .expect_err("the input is invalid");

    let found: Vec<(Value, Value)> = problems(&error)
        .into_iter()
        .map(|problem| (problem["path"].clone(), problem["key"].clone()))
        .collect();
    assert_eq!(
        found,
        [
            (json!("titel"), json!("validation.unknownField")),
            (json!("summary"), json!("validation.maxLength")),
            (json!("@slug"), json!("validation.slug.invalid")),
        ]
    );
    assert_eq!(error.message, "3 problems block saving.");
}

#[laravel::test]
async fn a_reference_into_another_site_group_blocks_saving() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let (_, audit) = newest_audit_entry(&app).await;

    let error = app
        .as_user("ada")
        .dispatch(article(
            "demo-en",
            json!({ "title": "Links", "related": [id("leaf.bHome")] }),
        ))
        .await
        .expect_err("leaf.bHome is in the group brand-b");
    let same_group = app
        .as_user("ada")
        .dispatch(article(
            "demo-en",
            json!({
                "title": "Links",
                "related": [id("leaf.helloOxleaf"), "00000000-0000-4000-8000-00000000abcd"],
            }),
        ))
        .await;

    let found = problems(&error);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["key"], "validation.reference.otherGroup");
    assert_eq!(found[0]["tier"], "save");
    assert!(
        found[0]["path"]
            .as_str()
            .is_some_and(|path| path.starts_with("related")),
        "{found:#?}"
    );
    let saved = same_group.expect("a leaf of the group and an unknown leaf may be referenced");
    assert_eq!(saved.status, Status::Draft);
    let (_, audit_after) = newest_audit_entry(&app).await;
    assert_eq!(
        audit_after,
        audit + 1,
        "only the second create changed something"
    );
}

#[laravel::test]
async fn an_unknown_site_or_content_type_is_refused_before_anything_is_written() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut unknown_site = article("demo-en", json!({}));
    unknown_site.site = handle("no-such-site");
    let mut unknown_type = article("demo-en", json!({}));
    unknown_type.content_type = handle("newsletter");

    let site = app
        .as_user("ada")
        .dispatch(unknown_site)
        .await
        .expect_err("no such site");
    let content_type = app
        .as_user("ada")
        .dispatch(unknown_type)
        .await
        .expect_err("no such content type");

    assert_eq!(site.to_json()["error"]["resource"], "site", "{site}");
    assert_eq!(content_type.kind, ErrorKind::InvalidInput, "{content_type}");
    assert!(app.events().is_empty());
    assert!(app.write_log().is_empty());
}

/// The working draft of a leaf of the UX fixture on a site, as `user` reads it with `leaf_get`.
async fn draft(app: &TestApp, user: &str, name: &str, site: &str) -> Value {
    app.as_user(user)
        .read_json("leaf_get", json!({ "leaf": id(name), "site": site }))
        .await
        .unwrap_or_else(|error| panic!("{user} reads {name} on {site}: {error}"))
}

/// The live version of a leaf of the UX fixture on a site, as `ada` reads it.
async fn live(app: &TestApp, name: &str, site: &str) -> Value {
    app.as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id(name), "site": site, "variant": "live" }),
        )
        .await
        .unwrap_or_else(|error| panic!("ada reads the live {name} on {site}: {error}"))
}

/// The version of a `leaf_get` result.
fn version_of(detail: &Value) -> Version {
    let number = detail["version"].as_u64().expect("a version");
    Version::new(number).expect("at least 1")
}

/// The working draft's version of a leaf on a site, as `user` reads it: "the current version".
async fn current(app: &TestApp, user: &str, name: &str, site: &str) -> Version {
    version_of(&draft(app, user, name, site).await)
}

/// `UpdateLeaf` of a leaf of the UX fixture on a site with `fields`, based on `base`.
fn update(name: &str, site: &str, base: Version, value: Value) -> UpdateLeaf {
    UpdateLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
        fields: Some(fields(value)),
        slug: None,
        autosave_run: None,
    }
}

/// `UpdateLeaf` of the slug of a leaf of the UX fixture on a site, based on `base`.
fn update_slug(name: &str, site: &str, base: Version, slug: &str) -> UpdateLeaf {
    UpdateLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
        fields: None,
        slug: Some(slug.to_owned()),
        autosave_run: None,
    }
}

/// `user` saves `fields` on a leaf at the version `user` reads: "at the current version".
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
async fn save(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    value: Value,
) -> Result<LeafSaved, Error> {
    let base = current(app, user, name, site).await;
    app.as_user(user)
        .dispatch(update(name, site, base, value))
        .await
}

fn plus(version: Version, n: u64) -> Version {
    Version::new(version.get() + n).expect("at least 1")
}

#[laravel::test]
async fn ac_draft_01_a_save_changes_the_working_draft_and_not_the_live_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = current(&app, "eddie", "leaf.home", "demo-en").await;

    let saved = save(
        &app,
        "eddie",
        "leaf.home",
        "demo-en",
        json!({ "title": "Home 2" }),
    )
    .await
    .expect("eddie saves the home leaf");

    assert_eq!(saved.version, plus(before, 1));
    assert_eq!(saved.status, Status::Changed);
    let working = draft(&app, "ada", "leaf.home", "demo-en").await;
    assert_eq!(working["fields"]["title"], "Home 2");
    assert_eq!(
        live(&app, "leaf.home", "demo-en").await["fields"]["title"],
        "Home"
    );
}

#[laravel::test]
async fn ac_draft_02_a_save_that_equals_the_live_version_is_published_again() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save(
        &app,
        "eddie",
        "leaf.home",
        "demo-en",
        json!({ "title": "Home 2" }),
    )
    .await
    .expect("eddie saves the home leaf");

    let saved = save(
        &app,
        "eddie",
        "leaf.home",
        "demo-en",
        json!({ "title": "Home" }),
    )
    .await
    .expect("eddie saves the live title again");

    assert_eq!(saved.status, Status::Published);
}

#[laravel::test]
async fn ac_draft_03_a_save_without_a_live_version_stays_a_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let saved = save(
        &app,
        "eddie",
        "leaf.contact",
        "demo-en",
        json!({ "title": "Contact us" }),
    )
    .await
    .expect("eddie saves contact");

    assert_eq!(saved.status, Status::Draft);
    assert_eq!(
        draft(&app, "ada", "leaf.contact", "demo-en").await["live"],
        Value::Null
    );
}

#[laravel::test]
async fn ac_draft_04_a_save_replaces_only_the_fields_it_names() {
    let app = TestApp::fixture(Fixture::Ux).await;

    save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "summary": "Shorter." }),
    )
    .await
    .expect("ada saves the summary");

    let fields = &draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await["fields"];
    assert_eq!(fields["summary"], "Shorter.");
    assert_eq!(fields["title"], "Hello Oxleaf");
    assert_eq!(fields["reading_time"], 3);
    assert_eq!(fields["author_email"], "ada@oxleaf.test");
}

#[laravel::test]
async fn ac_draft_05_a_user_and_a_token_save_the_one_working_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = current(&app, "eddie", "leaf.contact", "demo-en").await;
    save(
        &app,
        "eddie",
        "leaf.contact",
        "demo-en",
        json!({ "title": "By Eddie" }),
    )
    .await
    .expect("eddie saves contact");

    let agent = app.as_token("token.contentAgent");
    let read = agent
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.contact"), "site": "demo-en" }),
        )
        .await
        .expect("the token reads contact");
    let written = agent
        .dispatch(update(
            "leaf.contact",
            "demo-en",
            version_of(&read),
            json!({ "title": "By agent" }),
        ))
        .await;

    assert_eq!(read["fields"]["title"], "By Eddie");
    written.expect("the token saves at the version it read");
    let seen = draft(&app, "paula", "leaf.contact", "demo-en").await;
    assert_eq!(seen["fields"]["title"], "By agent");
    assert_eq!(version_of(&seen), plus(before, 2));
}

#[laravel::test]
async fn ac_draft_09_a_translator_may_not_save_where_it_only_views() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = current(&app, "ada", "leaf.helloOxleaf", "demo-en").await;

    let error = save(
        &app,
        "tess",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "title": "X" }),
    )
    .await
    .expect_err("tess only views demo-en");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    assert_eq!(
        current(&app, "ada", "leaf.helloOxleaf", "demo-en").await,
        before
    );
}

#[laravel::test]
async fn ac_draft_10_a_translator_saves_a_field_that_is_not_shared() {
    let app = TestApp::fixture(Fixture::Ux).await;

    save(
        &app,
        "tess",
        "leaf.helloOxleaf",
        "demo-nl",
        json!({ "title": "Hallo allemaal" }),
    )
    .await
    .expect("tess translates the title");

    assert_eq!(
        draft(&app, "tess", "leaf.helloOxleaf", "demo-nl").await["fields"]["title"],
        "Hallo allemaal"
    );
}

#[laravel::test]
async fn ac_draft_11_a_translator_may_not_change_a_shared_field() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = save(
        &app,
        "tess",
        "leaf.helloOxleaf",
        "demo-nl",
        json!({ "featured": false }),
    )
    .await
    .expect_err("featured is shared");

    assert_eq!(error.kind, ErrorKind::PermissionDenied, "{error}");
    for site in ["demo-nl", "demo-en"] {
        assert_eq!(
            draft(&app, "ada", "leaf.helloOxleaf", site).await["fields"]["featured"],
            true,
            "{site}"
        );
    }
}

#[laravel::test]
async fn ac_draft_12_a_translator_may_send_a_shared_field_with_its_stored_value() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let saved = save(
        &app,
        "tess",
        "leaf.helloOxleaf",
        "demo-nl",
        json!({ "title": "Hallo", "featured": true }),
    )
    .await
    .expect("the shared value equals the stored one");

    assert!(saved.synced_sites.is_empty(), "{saved:?}");
}

#[laravel::test]
async fn ac_draft_13_a_changed_shared_field_reaches_the_other_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let nl_before = current(&app, "ada", "leaf.helloOxleaf", "demo-nl").await;

    let saved = save(
        &app,
        "eddie",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "featured": false }),
    )
    .await
    .expect("eddie changes featured");

    assert_eq!(saved.synced_sites, ["demo-nl"]);
    let nl = draft(&app, "ada", "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(nl["fields"]["featured"], false, "{nl:#}");
    assert_eq!(nl["status"], "changed");
    assert_eq!(version_of(&nl), plus(nl_before, 1));
}

#[laravel::test]
async fn ac_draft_14_a_slug_saved_with_a_live_version_waits_in_the_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "paula", "leaf.services", "demo-en").await;

    let saved = app
        .as_user("paula")
        .dispatch(update_slug("leaf.services", "demo-en", base, "what-we-do"))
        .await
        .expect("paula saves the slug");

    assert_eq!(saved.slug, "what-we-do");
    assert_eq!(saved.path, "/services");
    assert_eq!(saved.status, Status::Changed);
}

#[laravel::test]
async fn ac_draft_15_a_slug_saved_without_a_live_version_takes_effect_at_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "eddie", "leaf.contact", "demo-en").await;

    let saved = app
        .as_user("eddie")
        .dispatch(update_slug("leaf.contact", "demo-en", base, "contact-us"))
        .await
        .expect("eddie saves the slug");

    assert_eq!(saved.path, "/contact-us");
}

#[laravel::test]
async fn ac_draft_18_an_unknown_leaf_or_a_site_of_another_group_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut unknown = update(
        "leaf.about",
        "demo-en",
        Version::FIRST,
        json!({ "title": "X" }),
    );
    unknown.leaf = "00000000-0000-4000-8000-00000000abcd"
        .parse()
        .expect("a leaf id");
    let other_group = update(
        "leaf.about",
        "brand-b-en",
        Version::FIRST,
        json!({ "title": "X" }),
    );

    for input in [unknown, other_group] {
        let error = app
            .as_user("ada")
            .dispatch(input)
            .await
            .expect_err("no such leaf on the site");
        assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
        assert_eq!(error.to_json()["error"]["resource"], "leaf", "{error}");
    }
}

#[laravel::test]
async fn ac_draft_19_a_save_without_fields_and_slug_is_invalid_input() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "ada", "leaf.about", "demo-en").await;
    let mut input = update("leaf.about", "demo-en", base, json!({}));
    input.fields = None;

    let error = app
        .as_user("ada")
        .dispatch(input)
        .await
        .expect_err("nothing to save");

    assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
    assert_eq!(current(&app, "ada", "leaf.about", "demo-en").await, base);
}

#[laravel::test]
async fn ac_draft_20_reading_a_leaf_and_polling_its_presence_write_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = current(&app, "ada", "leaf.about", "demo-en").await;
    let revisions = crate::revision::revision_count(&app, "leaf.about", "demo-en").await;

    for _ in 0..5 {
        draft(&app, "ada", "leaf.about", "demo-en").await;
        app.as_user("ada")
            .read_json(
                "presence_poll",
                json!({ "leaf": id("leaf.about"), "site": "demo-en" }),
            )
            .await
            .expect("ada polls the presence on about");
    }

    assert_eq!(current(&app, "ada", "leaf.about", "demo-en").await, before);
    assert_eq!(
        crate::revision::revision_count(&app, "leaf.about", "demo-en").await,
        revisions
    );
    assert!(app.write_log().is_empty(), "{:?}", app.write_log());
}

#[laravel::test]
async fn ac_draft_21_a_save_emits_leaf_updated_and_records_one_write() {
    let app = TestApp::fixture(Fixture::Ux).await;

    save(
        &app,
        "ada",
        "leaf.contact",
        "demo-en",
        json!({ "title": "Contact us" }),
    )
    .await
    .expect("ada saves contact");

    let events = app.events();
    let updated: Vec<Value> = events
        .iter()
        .filter(|event| event.name() == "LeafUpdated")
        .map(ContentEvent::to_json)
        .collect();
    assert_eq!(updated.len(), 1, "{updated:#?}");
    let event = &updated[0];
    assert_eq!(event["leaf"], id("leaf.contact"), "{event:#}");
    assert_eq!(event["site"], "demo-en");
    assert_eq!(event["revision"], 2);
    assert_eq!(event["autosave"], false);
    let writes = app.write_log();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0].action, "UpdateLeaf");
}

#[laravel::test]
async fn a_save_appends_a_revision_on_its_site_and_on_every_synced_site_and_is_audited_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let hello = leaf("leaf.helloOxleaf");
    let storage = app.storage();
    let en_before = storage
        .revisions(hello, "demo-en")
        .await
        .expect("revisions");
    let nl_before = storage
        .revisions(hello, "demo-nl")
        .await
        .expect("revisions");
    let previous =
        draft(&app, "ada", "leaf.helloOxleaf", "demo-en").await["draft"]["revision"].clone();
    let (_, audit_before) = newest_audit_entry(&app).await;

    let saved = save(
        &app,
        "ada",
        "leaf.helloOxleaf",
        "demo-en",
        json!({ "featured": false, "summary": "Edited.", "title": "Hello Oxleaf" }),
    )
    .await
    .expect("ada saves");

    let en = storage
        .revisions(hello, "demo-en")
        .await
        .expect("revisions");
    let nl = storage
        .revisions(hello, "demo-nl")
        .await
        .expect("revisions");
    assert_eq!(en.len(), en_before.len() + 1);
    assert_eq!(nl.len(), nl_before.len() + 1);
    let (own, synced) = (&en[0], &nl[0]);
    assert_eq!(own.number, saved.revision);
    assert_eq!(own.event, "updated");
    assert_eq!(own.details, Some(json!({})));
    assert_eq!(synced.event, "updated");
    assert_eq!(synced.details, Some(json!({ "synced_from": "demo-en" })));
    for revision in [own, synced] {
        assert!(
            matches!(revision.actor, StampActor::User(user) if user.to_string() == id("user.ada")),
            "{:?}",
            revision.actor
        );
        assert_eq!(revision.source, StampSource::Admin);
        assert_eq!(revision.actor_names.name.as_deref(), Some("Ada Admin"));
        assert_eq!(revision.autosave_run, None);
        assert_eq!(
            revision.created_at,
            oxleaf::testing::FIXTURE_NOW
                .parse::<laravel::time::Timestamp>()
                .expect("a time")
        );
    }
    let nl_draft = draft(&app, "ada", "leaf.helloOxleaf", "demo-nl").await;
    assert_eq!(nl_draft["draft"]["revision"], synced.number, "{nl_draft:#}");
    assert_eq!(
        nl_draft["fields"]["summary"], "Ons eerste artikel.",
        "only featured is synced"
    );

    let (entry, audit_after) = newest_audit_entry(&app).await;
    assert_eq!(audit_after, audit_before + 1, "one entry for the two sites");
    assert_eq!(entry["code"], "updated", "{entry:#}");
    assert_eq!(entry["action"], "UpdateLeaf");
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(entry["site_group"], "demo");
    assert_eq!(entry["target"]["kind"], "leaf");
    assert_eq!(entry["target"]["id"], id("leaf.helloOxleaf"));
    assert_eq!(entry["target"]["label"], "Hello Oxleaf");
    assert_eq!(
        entry["details"],
        json!({
            "changed_fields": ["summary", "featured"],
            "previous_revision": previous,
            "revision": saved.revision,
            "slug_changed": false,
            "synced_sites": ["demo-nl"],
        })
    );
    let events = app.events();
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].to_json(),
        json!({
            "event": "LeafUpdated",
            "action": "UpdateLeaf",
            "actor": { "kind": "user", "user": id("user.ada") },
            "source": "admin",
            "at": "2026-12-01T12:00:00Z",
            "leaf": id("leaf.helloOxleaf"),
            "site": "demo-en",
            "version": saved.version.get(),
            "revision": saved.revision,
            "autosave": false,
            "synced_sites": ["demo-nl"],
        })
    );
    let writes = app.write_log();
    assert_eq!(writes.len(), 1, "the write log holds the one action");
    assert_eq!(writes[0].site.as_deref(), Some("demo-en"));
}

#[laravel::test]
async fn an_autosave_run_is_kept_on_the_revision_and_marks_the_event() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let run: uuid::Uuid = "5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10"
        .parse()
        .expect("a uuid");
    let base = current(&app, "eddie", "leaf.contact", "demo-en").await;
    let (_, audit_before) = newest_audit_entry(&app).await;
    let mut input = update(
        "leaf.contact",
        "demo-en",
        base,
        json!({ "title": "Contact u" }),
    );
    input.autosave_run = Some(run);

    let saved = app
        .as_user("eddie")
        .dispatch(input)
        .await
        .expect("an autosave");

    let revisions = app
        .storage()
        .revisions(leaf("leaf.contact"), "demo-en")
        .await
        .expect("revisions");
    assert_eq!(revisions[0].number, saved.revision);
    assert_eq!(revisions[0].autosave_run, Some(run));
    assert_eq!(app.events()[0].to_json()["autosave"], true);
    let (_, audit_after) = newest_audit_entry(&app).await;
    assert_eq!(audit_after, audit_before + 1);
}

#[laravel::test]
async fn a_stale_save_carries_the_current_version_its_writer_and_how_to_retry() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "eddie", "leaf.contact", "demo-en").await;
    app.as_user("eddie")
        .dispatch(update(
            "leaf.contact",
            "demo-en",
            base,
            json!({ "title": "Contact us" }),
        ))
        .await
        .expect("the first save");
    let now = plus(base, 1);

    let mut answers = Vec::new();
    for stale in [base, plus(base, 5)] {
        answers.push(
            app.as_user("ada")
                .dispatch(update(
                    "leaf.contact",
                    "demo-en",
                    stale,
                    json!({ "title": "a".repeat(121) }),
                ))
                .await
                .expect_err("a stale version"),
        );
    }

    for (error, stale) in answers.iter().zip([base, plus(base, 5)]) {
        assert_eq!(error.kind, ErrorKind::StaleVersion, "{error}");
        assert_eq!(
            error.message,
            format!(
                "The working draft is at version {now}, not {stale}. Read the leaf again and \
                 retry with base_version {now}."
            )
        );
        let json = error.to_json();
        assert_eq!(json["error"]["current_version"], now.get(), "{json:#}");
        assert_eq!(
            json["error"]["actor"],
            json!({ "kind": "user", "user": id("user.eddie"), "name": "Eddie Editor" })
        );
        assert_eq!(json["error"]["at"], "2026-12-01T12:00:00Z");
    }
    assert_eq!(current(&app, "ada", "leaf.contact", "demo-en").await, now);
}

#[laravel::test]
async fn a_save_of_the_stored_values_still_grows_the_version_and_appends_a_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let detail = draft(&app, "ada", "leaf.about", "demo-en").await;
    let title = detail["fields"]["title"].clone();
    let revisions = app
        .storage()
        .revisions(leaf("leaf.about"), "demo-en")
        .await
        .expect("revisions")
        .len();

    let saved = save(
        &app,
        "ada",
        "leaf.about",
        "demo-en",
        json!({ "title": title }),
    )
    .await
    .expect("a save of the stored title");

    assert_eq!(saved.version, plus(version_of(&detail), 1));
    assert_eq!(
        saved.status,
        Status::Published,
        "nothing differs from the live version"
    );
    let after = app
        .storage()
        .revisions(leaf("leaf.about"), "demo-en")
        .await
        .expect("revisions");
    assert_eq!(after.len(), revisions + 1);
    let (entry, _) = newest_audit_entry(&app).await;
    assert_eq!(entry["details"]["changed_fields"], json!([]), "{entry:#}");
}

#[laravel::test]
async fn a_save_where_the_leaf_is_not_enabled_or_in_the_trash_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let absent = app
        .as_user("ada")
        .dispatch(update(
            "leaf.team",
            "demo-nl",
            Version::FIRST,
            json!({ "title": "Team" }),
        ))
        .await
        .expect_err("leaf.team has no localization on demo-nl");
    let trashed = app
        .as_user("ada")
        .dispatch(update(
            "leaf.oldPromo",
            "demo-en",
            Version::FIRST,
            json!({ "summary": "X" }),
        ))
        .await
        .expect_err("leaf.oldPromo is in the trash");

    assert_eq!(absent.kind, ErrorKind::Conflict, "{absent}");
    assert_eq!(
        absent.to_json()["error"]["reason"],
        "not_enabled",
        "{absent}"
    );
    assert_eq!(
        absent.to_json()["error"]["details"],
        json!({ "site": "demo-nl" })
    );
    assert_eq!(trashed.kind, ErrorKind::Trashed, "{trashed}");
    assert!(app.events().is_empty());
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn a_save_without_fields_and_slug_is_refused_on_the_json_path_before_the_target() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "eddie", "leaf.contact", "demo-en").await;

    let mut answers = Vec::new();
    for leaf in [
        id("leaf.contact"),
        "00000000-0000-4000-8000-00000000abcd".to_owned(),
    ] {
        answers.push(
            app.as_user("eddie")
                .dispatch_json(
                    "leaf_update",
                    json!({ "leaf": leaf, "site": "demo-en", "base_version": base.get() }),
                )
                .await
                .expect_err("nothing to save"),
        );
    }

    for error in answers {
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
        let issues = &error.to_json()["error"]["issues"];
        assert_eq!(issues[0]["pointer"], "", "{issues:#}");
        assert_eq!(issues[0]["code"], "missing", "{issues:#}");
    }
    assert_eq!(
        current(&app, "eddie", "leaf.contact", "demo-en").await,
        base
    );
}

#[laravel::test]
async fn the_content_problems_of_a_save_come_before_its_slug_problem() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = current(&app, "ada", "leaf.helloOxleaf", "demo-en").await;
    let mut input = update(
        "leaf.helloOxleaf",
        "demo-en",
        base,
        json!({ "summary": "a".repeat(301), "titel": "Hallo" }),
    );
    input.slug = Some("!!!".to_owned());

    let error = app
        .as_user("ada")
        .dispatch(input)
        .await
        .expect_err("the input is invalid");

    let found: Vec<(Value, Value)> = problems(&error)
        .into_iter()
        .map(|problem| (problem["path"].clone(), problem["key"].clone()))
        .collect();
    assert_eq!(
        found,
        [
            (json!("titel"), json!("validation.unknownField")),
            (json!("summary"), json!("validation.maxLength")),
            (json!("@slug"), json!("validation.slug.invalid")),
        ]
    );
    assert_eq!(
        current(&app, "ada", "leaf.helloOxleaf", "demo-en").await,
        base
    );
}

#[laravel::test]
async fn ac_draft_16_a_save_on_a_disabled_localization_is_not_enabled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = crate::publish::version(&app, "leaf.services", "demo-nl").await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables services on demo-nl");

    let error = app
        .as_user("ada")
        .dispatch(UpdateLeaf {
            leaf: leaf("leaf.services"),
            site: handle("demo-nl"),
            base_version: before,
            fields: Some(fields(json!({ "title": "X" }))),
            slug: None,
            autosave_run: None,
        })
        .await
        .expect_err("services is disabled on demo-nl");

    assert_eq!(error.kind, ErrorKind::Conflict, "{error}");
    match &error.data {
        ErrorData::Conflict { reason, details } => {
            assert_eq!(reason, "not_enabled");
            assert_eq!(details, &json!({ "site": "demo-nl" }));
        }
        other => panic!("not a conflict payload: {other:?}"),
    }
}

#[laravel::test]
async fn ac_draft_17_a_save_of_a_leaf_in_the_trash_says_who_trashed_it() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": fixture_id("leaf.oldPromo").to_string(),
                "site": "demo-en",
                "base_version": 1,
                "fields": { "summary": "X" },
            }),
        )
        .await
        .expect_err("in the trash");

    assert_eq!(error.kind, ErrorKind::Trashed, "{error}");
    let ErrorData::Trashed {
        trashed_by,
        trashed_at,
    } = &error.data
    else {
        panic!("no trash payload: {error:?}");
    };
    assert_eq!(trashed_by.name.as_deref(), Some("Paula Publisher"));
    assert_eq!(
        *trashed_at,
        "2026-11-12T10:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("a time")
    );
}
