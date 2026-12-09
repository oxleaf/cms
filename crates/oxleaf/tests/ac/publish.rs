//! PUBLISH: the status of a leaf on a site, and `PublishLeaf` and `UnpublishLeaf`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: the event and the audit details of an unpublish, a publish that takes a pending slug,
//! the order of the checks, and the tools and commands of the four publishing actions; they carry
//! no AC ID. The helpers at the top are shared with the scheduling checks. Every test runs on both
//! databases.

use laravel::time::Timestamp;
use oxleaf::action::{ActionRegistry, ContentEvent, ErrorData, Handle};
use oxleaf::editorial::{
    LeafPublishState, LeafScheduleState, PublishLeaf, ScheduleLeaf, Status, UnpublishLeaf,
    UnscheduleLeaf, UpdateLeaf,
};
use oxleaf::id::LeafId;
use oxleaf::storage::Version;
use oxleaf::testing::{Fixture, TestApp, fixture_id};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::revision::{revision_count, revision_list};

/// The UUID string of a symbolic name of the UX fixture.
pub(crate) fn id(name: &str) -> String {
    fixture_id(name).to_string()
}

pub(crate) fn leaf(name: &str) -> LeafId {
    id(name).parse().expect("a leaf id")
}

pub(crate) fn handle(text: &str) -> Handle {
    Handle::new(text).expect("a handle")
}

pub(crate) fn at(text: &str) -> Timestamp {
    text.parse().expect("a time")
}

/// What `ada` gets from `leaf_get` for a leaf of the UX fixture on a site.
pub(crate) async fn get(app: &TestApp, name: &str, site: &str) -> Value {
    app.as_user("ada")
        .read_json("leaf_get", json!({ "leaf": id(name), "site": site }))
        .await
        .unwrap_or_else(|error| panic!("ada reads {name} on {site}: {error}"))
}

/// What `ada` gets from `leaf_get` with `variant` `live`.
pub(crate) async fn get_live(app: &TestApp, name: &str, site: &str) -> Value {
    app.as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id(name), "site": site, "variant": "live" }),
        )
        .await
        .unwrap_or_else(|error| panic!("ada reads the live {name} on {site}: {error}"))
}

/// "The current version" of a leaf of the UX fixture on a site.
pub(crate) async fn version(app: &TestApp, name: &str, site: &str) -> Version {
    Version::new(
        get(app, name, site).await["version"]
            .as_u64()
            .expect("a version"),
    )
    .expect("at least 1")
}

pub(crate) fn publish(name: &str, site: &str, base: Version) -> PublishLeaf {
    PublishLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
    }
}

pub(crate) fn unpublish(name: &str, site: &str, base: Version) -> UnpublishLeaf {
    UnpublishLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
    }
}

pub(crate) fn schedule(
    name: &str,
    site: &str,
    base: Version,
    publish_at: Option<&str>,
    unpublish_at: Option<&str>,
) -> ScheduleLeaf {
    ScheduleLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
        publish_at: publish_at.map(at),
        unpublish_at: unpublish_at.map(at),
    }
}

pub(crate) fn unschedule(name: &str, site: &str, base: Version) -> UnscheduleLeaf {
    UnscheduleLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
    }
}

/// `UpdateLeaf` of a leaf of the UX fixture on a site with `fields`, based on `base`.
pub(crate) fn update(name: &str, site: &str, base: Version, fields: Value) -> UpdateLeaf {
    UpdateLeaf {
        leaf: leaf(name),
        site: handle(site),
        base_version: base,
        fields: Some(fields.as_object().expect("an object").clone()),
        slug: None,
        autosave_run: None,
    }
}

/// `user` publishes a leaf on a site at the current version.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn publish_now(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
) -> Result<LeafPublishState, Error> {
    let base = version(app, name, site).await;
    app.as_user(user).dispatch(publish(name, site, base)).await
}

/// `user` unpublishes a leaf on a site at the current version.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn unpublish_now(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
) -> Result<LeafPublishState, Error> {
    let base = version(app, name, site).await;
    app.as_user(user)
        .dispatch(unpublish(name, site, base))
        .await
}

/// `user` schedules a leaf on a site at the current version.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn schedule_now(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
    publish_at: Option<&str>,
    unpublish_at: Option<&str>,
) -> Result<LeafScheduleState, Error> {
    let base = version(app, name, site).await;
    app.as_user(user)
        .dispatch(schedule(name, site, base, publish_at, unpublish_at))
        .await
}

/// `user` cancels the schedule of a leaf on a site at the current version.
#[allow(
    clippy::result_large_err,
    reason = "it hands on the dispatch's result, whose error is oxleaf::Error"
)]
pub(crate) async fn unschedule_now(
    app: &TestApp,
    user: &str,
    name: &str,
    site: &str,
) -> Result<LeafScheduleState, Error> {
    let base = version(app, name, site).await;
    app.as_user(user)
        .dispatch(unschedule(name, site, base))
        .await
}

/// `user` saves `fields` on a leaf on a site at the current version.
pub(crate) async fn save_now(app: &TestApp, user: &str, name: &str, site: &str, fields: Value) {
    let base = version(app, name, site).await;
    app.as_user(user)
        .dispatch(update(name, site, base, fields))
        .await
        .unwrap_or_else(|error| panic!("{user} saves {name} on {site}: {error}"));
}

/// "The audit count": the `total` that `ada` gets from `audit_list` without filters.
pub(crate) async fn audit_count(app: &TestApp) -> u64 {
    audit_page(app).await["total"].as_u64().expect("a total")
}

/// The newest entry of `audit_list` as `ada` reads it.
pub(crate) async fn newest_entry(app: &TestApp) -> Value {
    audit_page(app).await["items"][0].clone()
}

async fn audit_page(app: &TestApp) -> Value {
    app.as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log")
}

/// The JSON forms of the emitted events named `name`, in emission order.
pub(crate) fn events_named(app: &TestApp, name: &str) -> Vec<Value> {
    app.events()
        .iter()
        .filter(|event| event.name() == name)
        .map(|event| event.to_json())
        .collect()
}

/// The problems of a `ValidationFailed` error as JSON.
#[track_caller]
pub(crate) fn problems(error: &Error) -> Vec<Value> {
    assert_eq!(error.kind, ErrorKind::ValidationFailed, "{error}");
    error.to_json()["error"]["problems"]
        .as_array()
        .expect("problems")
        .clone()
}

/// The reason of a `Conflict` error.
#[track_caller]
pub(crate) fn conflict_reason(error: &Error) -> String {
    assert_eq!(error.kind, ErrorKind::Conflict, "{error}");
    match &error.data {
        ErrorData::Conflict { reason, .. } => reason.clone(),
        other => panic!("not a conflict payload: {other:?}"),
    }
}

/// The time the app clock stands at in the UX fixture.
pub(crate) const FIXTURE_NOW: &str = "2026-12-01T12:00:00Z";

#[laravel::test]
async fn ac_publish_01_the_fixture_shows_each_status() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let mut statuses = Vec::new();

    for (name, site) in [
        ("leaf.home", "demo-en"),
        ("leaf.services", "demo-en"),
        ("leaf.contact", "demo-en"),
        ("leaf.spring", "demo-en"),
        ("leaf.team", "demo-nl"),
    ] {
        statuses.push(get(&app, name, site).await["status"].clone());
    }

    assert_eq!(
        statuses,
        ["published", "changed", "draft", "scheduled", "disabled"]
    );
}

#[laravel::test]
async fn ac_publish_02_a_scheduled_unpublish_leaves_winter_sale_published() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let winter = get(&app, "leaf.winterSale", "demo-en").await;

    assert_eq!(winter["status"], "published", "{winter:#}");
    let schedule = &winter["schedule"];
    assert_eq!(schedule["publish_at"], Value::Null, "{schedule:#}");
    assert_eq!(schedule["unpublish_at"], "2026-12-31T23:00:00Z");
    assert_eq!(schedule["snapshot_revision"], Value::Null);
}

#[laravel::test]
async fn ac_publish_03_spring_shows_its_scheduled_snapshot() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let spring = get(&app, "leaf.spring", "demo-en").await;

    assert_eq!(spring["live"], Value::Null, "{spring:#}");
    assert_eq!(spring["draft"]["revision"], 2);
    let schedule = &spring["schedule"];
    assert_eq!(
        schedule["publish_at"], "2026-12-08T09:00:00Z",
        "{schedule:#}"
    );
    assert_eq!(schedule["snapshot_revision"], 2);
    assert_eq!(schedule["snapshot_is_current"], true);
    assert_eq!(schedule["scheduled_by"]["name"], "Paula Publisher");
}

#[laravel::test]
async fn the_schedules_of_the_fixture_carry_their_times_and_actors_in_reads() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let spring = get(&app, "leaf.spring", "demo-en").await;
    let winter = get(&app, "leaf.winterSale", "demo-en").await;
    let rows = app
        .as_user("ada")
        .read_json(
            "tree_list",
            json!({ "site": "demo-en", "parent": id("leaf.news") }),
        )
        .await
        .expect("ada lists the news");

    assert_eq!(spring["schedule"]["scheduled_at"], "2026-11-29T09:00:00Z");
    assert_eq!(spring["schedule"]["scheduled_by"]["kind"], "user");
    assert_eq!(spring["schedule"]["scheduled_by"]["user"], id("user.paula"));
    assert_eq!(spring["schedule"]["unpublish_at"], Value::Null);
    assert_eq!(spring["publish_at"], "2026-12-08T09:00:00Z");
    assert_eq!(spring["unpublish_at"], Value::Null);
    assert_eq!(winter["schedule"]["scheduled_at"], "2026-11-10T09:05:00Z");
    assert_eq!(winter["schedule"]["scheduled_by"]["name"], "Ada Admin");
    assert_eq!(winter["schedule"]["snapshot_is_current"], Value::Null);
    assert_eq!(winter["publish_at"], Value::Null);
    assert_eq!(winter["unpublish_at"], "2026-12-31T23:00:00Z");
    // A list row carries the scheduled times too, and only the scheduled leaf has them.
    let items = rows["items"].as_array().expect("items");
    let row = |name: &str| {
        items
            .iter()
            .find(|item| item["leaf"] == id(name))
            .unwrap_or_else(|| panic!("{name}: {rows:#}"))
            .clone()
    };
    assert_eq!(
        row("leaf.winterSale")["unpublish_at"],
        "2026-12-31T23:00:00Z"
    );
    assert_eq!(row("leaf.winterSale")["publish_at"], Value::Null);
    assert_eq!(row("leaf.helloOxleaf")["unpublish_at"], Value::Null);
}

#[laravel::test]
async fn ac_publish_05_no_approval_action_and_exactly_five_statuses() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    let names: Vec<&str> = actions.all().iter().map(|entry| entry.meta.name).collect();
    let wire: Vec<Value> = [
        Status::Draft,
        Status::Published,
        Status::Changed,
        Status::Scheduled,
        Status::Disabled,
    ]
    .into_iter()
    .map(|status| serde_json::to_value(status).expect("serializes"))
    .collect();

    assert!(names.contains(&"PublishLeaf"), "{names:?}");
    for name in &names {
        for word in ["Approve", "Review", "Reject"] {
            assert!(!name.contains(word), "{name}");
        }
    }
    assert_eq!(
        wire,
        ["draft", "published", "changed", "scheduled", "disabled"]
    );
    for text in ["draft", "published", "changed", "scheduled", "disabled"] {
        assert!(Status::from_wire(text).is_some(), "{text}");
    }
    assert_eq!(Status::from_wire("approved"), None);
    assert_eq!(Status::from_wire("in_review"), None);
}

#[laravel::test]
async fn ac_publish_06_a_leaf_never_enabled_on_a_site_has_no_lifecycle_there() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let team = get(&app, "leaf.team", "demo-nl").await;

    assert_eq!(team["status"], "disabled", "{team:#}");
    assert_eq!(team["enabled"], false);
    for member in ["version", "draft", "live", "schedule"] {
        assert_eq!(team[member], Value::Null, "{member}: {team:#}");
    }
}

#[laravel::test]
async fn ac_publish_07_publishing_services_appends_revision_4_live_and_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = version(&app, "leaf.services", "demo-en").await;

    let published = publish_now(&app, "paula", "leaf.services", "demo-en")
        .await
        .expect("paula publishes services");

    assert_eq!(published.status, Status::Published, "{published:?}");
    assert_eq!(published.revision, 4);
    assert_eq!(published.published_at, Some(at(FIXTURE_NOW)));
    assert_eq!(published.version, before);
    let draft = get(&app, "leaf.services", "demo-en").await;
    let live = get_live(&app, "leaf.services", "demo-en").await;
    assert_eq!(live["fields"], draft["fields"], "{live:#}");
    assert_eq!(draft["version"], json!(before.get()));
    let items = revision_list(&app, "ada", "leaf.services", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 4, "{newest:#}");
    assert_eq!(newest["event"], "published");
    assert_eq!(newest["actor"]["kind"], "user");
    assert_eq!(newest["actor"]["user"], id("user.paula"));
    assert_eq!(newest["source"], "admin");
    assert_eq!(newest["is_live"], true);
    assert_eq!(newest["is_draft"], true);
}

#[laravel::test]
async fn ac_publish_08_an_editor_may_not_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let denied = publish_now(&app, "eddie", "leaf.services", "demo-en")
        .await
        .expect_err("eddie has no publish");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    let services = get(&app, "leaf.services", "demo-en").await;
    assert_eq!(services["status"], "changed");
    assert_eq!(services["live"]["revision"], 2);
    assert_eq!(revision_count(&app, "leaf.services", "demo-en").await, 3);
}

#[laravel::test]
async fn ac_publish_09_the_content_agent_may_not_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = version(&app, "leaf.helloOxleaf", "demo-en").await;

    let denied = app
        .as_token("token.contentAgent")
        .dispatch(publish("leaf.helloOxleaf", "demo-en", base))
        .await
        .expect_err("the token's scopes are view and edit");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    let live = get_live(&app, "leaf.helloOxleaf", "demo-en").await;
    assert_eq!(live["fields"]["summary"], "Our first article.", "{live:#}");
}

#[laravel::test]
async fn ac_publish_10_publishing_a_draft_makes_revision_2_live() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let published = publish_now(&app, "paula", "leaf.contact", "demo-en")
        .await
        .expect("paula publishes contact");

    assert_eq!(published.status, Status::Published, "{published:?}");
    assert_eq!(published.revision, 2);
    let contact = get(&app, "leaf.contact", "demo-en").await;
    assert_eq!(contact["live"]["revision"], 2, "{contact:#}");
    assert_eq!(contact["live"]["published_at"], FIXTURE_NOW);
}

#[laravel::test]
async fn ac_publish_11_publishing_a_pending_slug_moves_the_path_and_redirects_the_old_one() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let base = version(&app, "leaf.services", "demo-en").await;
    app.as_user("paula")
        .dispatch(UpdateLeaf {
            slug: Some("what-we-do".to_owned()),
            fields: None,
            ..update("leaf.services", "demo-en", base, json!({}))
        })
        .await
        .expect("paula saves the slug");

    let published = publish_now(&app, "paula", "leaf.services", "demo-en")
        .await
        .expect("paula publishes services");

    assert_eq!(published.path, "/what-we-do", "{published:?}");
    assert_eq!(published.redirects_created, 1, "{published:?}");
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["details"]["redirects_created"], 1, "{entry:#}");
}

#[laravel::test]
async fn ac_publish_12_a_publish_supersedes_the_scheduled_publish_of_spring() {
    let app = TestApp::fixture(Fixture::Ux).await;

    publish_now(&app, "paula", "leaf.spring", "demo-en")
        .await
        .expect("paula publishes spring");
    let spring = get(&app, "leaf.spring", "demo-en").await;
    let entry = newest_entry(&app).await;
    app.clock().set(at("2026-12-08T09:00:01Z"));
    let executed = app.run_scheduler().await;

    assert_eq!(spring["status"], "published", "{spring:#}");
    assert_eq!(spring["schedule"], Value::Null);
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["details"]["superseded_schedule"], true);
    let spring_id = leaf("leaf.spring");
    assert!(
        !executed.iter().any(|job| job.leaf == Some(spring_id)),
        "{executed:?}"
    );
    assert_eq!(revision_count(&app, "leaf.spring", "demo-en").await, 3);
}

#[laravel::test]
async fn ac_publish_13_a_publish_keeps_a_scheduled_unpublish() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let published = publish_now(&app, "paula", "leaf.winterSale", "demo-en")
        .await
        .expect("paula publishes the winter sale");

    assert_eq!(published.status, Status::Published);
    let winter = get(&app, "leaf.winterSale", "demo-en").await;
    assert_eq!(
        winter["schedule"]["unpublish_at"], "2026-12-31T23:00:00Z",
        "{winter:#}"
    );
    assert_eq!(winter["schedule"]["publish_at"], Value::Null);
}

#[laravel::test]
async fn ac_publish_14_unpublishing_removes_the_live_version_and_the_scheduled_unpublish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = get(&app, "leaf.winterSale", "demo-en").await;

    let unpublished = unpublish_now(&app, "paula", "leaf.winterSale", "demo-en")
        .await
        .expect("paula unpublishes the winter sale");

    assert_eq!(unpublished.status, Status::Draft, "{unpublished:?}");
    assert_eq!(unpublished.revision, 3);
    assert_eq!(unpublished.published_at, None);
    let after = get(&app, "leaf.winterSale", "demo-en").await;
    assert_eq!(after["live"], Value::Null, "{after:#}");
    assert_eq!(after["schedule"], Value::Null);
    assert_eq!(after["version"], before["version"]);
    assert_eq!(after["fields"], before["fields"]);
    let items = revision_list(&app, "ada", "leaf.winterSale", "demo-en").await;
    assert_eq!(items[0]["number"], 3, "{items:#?}");
    assert_eq!(items[0]["event"], "unpublished");
}

#[laravel::test]
async fn ac_publish_15_a_draft_cannot_be_unpublished() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = unpublish_now(&app, "paula", "leaf.contact", "demo-en")
        .await
        .expect_err("contact has no live version");

    assert_eq!(conflict_reason(&refused), "not_published");
}

#[laravel::test]
async fn ac_publish_16_an_editor_may_not_unpublish() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let denied = unpublish_now(&app, "eddie", "leaf.winterSale", "demo-en")
        .await
        .expect_err("eddie has no publish");

    assert_eq!(denied.kind, ErrorKind::PermissionDenied, "{denied}");
    assert_eq!(
        get(&app, "leaf.winterSale", "demo-en").await["status"],
        "published"
    );
}

#[laravel::test]
async fn ac_publish_19_the_publish_is_audited_and_emits_leaf_published() {
    let app = TestApp::fixture(Fixture::Ux).await;
    publish_now(&app, "paula", "leaf.services", "demo-en")
        .await
        .expect("paula publishes services");

    let entry = newest_entry(&app).await;

    assert_eq!(audit_count(&app).await, 11);
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["action"], "PublishLeaf");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], id("user.paula"));
    assert_eq!(entry["source"], "admin");
    assert_eq!(entry["target"]["kind"], "leaf");
    assert_eq!(entry["target"]["id"], id("leaf.services"));
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(entry["details"]["revision"], 4);
    assert_eq!(entry["details"]["previous_live_revision"], 2);
    assert_eq!(entry["details"]["redirects_created"], 0);
    assert_eq!(entry["details"]["superseded_schedule"], false);
    let published = events_named(&app, "LeafPublished");
    assert_eq!(published.len(), 1, "{published:#?}");
    let event = &published[0];
    assert_eq!(event["leaf"], id("leaf.services"), "{event:#}");
    assert_eq!(event["site"], "demo-en");
    assert_eq!(event["revision"], 4);
    assert_eq!(event["scheduled"], false);
    assert_eq!(event["action"], "PublishLeaf");
}

#[laravel::test]
async fn ac_publish_20_a_publish_on_one_site_leaves_the_other_site_alone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = get(&app, "leaf.about", "demo-en").await;

    publish_now(&app, "paula", "leaf.about", "demo-nl")
        .await
        .expect("paula publishes about on demo-nl");

    let after = get(&app, "leaf.about", "demo-en").await;
    assert_eq!(after["version"], before["version"]);
    assert_eq!(after["draft"]["revision"], before["draft"]["revision"]);
    assert_eq!(after["live"]["revision"], before["live"]["revision"]);
    assert!(after["live"]["revision"].is_u64(), "{after:#}");
}

#[laravel::test]
async fn ac_publish_21_an_unpublish_keeps_a_scheduled_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    schedule_now(
        &app,
        "paula",
        "leaf.home",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        None,
    )
    .await
    .expect("paula schedules home");

    unpublish_now(&app, "paula", "leaf.home", "demo-en")
        .await
        .expect("paula unpublishes home");

    let home = get(&app, "leaf.home", "demo-en").await;
    assert_eq!(home["status"], "scheduled", "{home:#}");
    assert_eq!(home["live"], Value::Null);
    assert_eq!(home["schedule"]["publish_at"], "2026-12-10T09:00:00Z");
}

#[laravel::test]
async fn ac_publish_22_the_children_of_an_unpublished_leaf_stay_published() {
    let app = TestApp::fixture(Fixture::Ux).await;

    unpublish_now(&app, "paula", "leaf.about", "demo-en")
        .await
        .expect("paula unpublishes about");

    assert_eq!(get(&app, "leaf.about", "demo-en").await["status"], "draft");
    assert_eq!(
        get(&app, "leaf.team", "demo-en").await["status"],
        "published"
    );
}

#[laravel::test]
async fn ac_publish_23_publishing_a_published_leaf_publishes_it_again() {
    let app = TestApp::fixture(Fixture::Ux).await;
    assert_eq!(revision_count(&app, "leaf.home", "demo-en").await, 2);

    let published = publish_now(&app, "paula", "leaf.home", "demo-en")
        .await
        .expect("paula publishes home again");

    assert_eq!(published.status, Status::Published);
    assert_eq!(revision_count(&app, "leaf.home", "demo-en").await, 3);
    assert_eq!(
        get(&app, "leaf.home", "demo-en").await["live"]["published_at"],
        FIXTURE_NOW
    );
}

#[laravel::test]
async fn a_publish_supersedes_a_scheduled_publish_and_removes_its_snapshot() {
    let app = TestApp::fixture(Fixture::Ux).await;

    publish_now(&app, "paula", "leaf.spring", "demo-en")
        .await
        .expect("paula publishes spring");

    let spring = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(spring["status"], "published", "{spring:#}");
    assert_eq!(spring["schedule"], Value::Null);
    assert_eq!(spring["live"]["revision"], 3);
    assert_eq!(
        newest_entry(&app).await["details"]["superseded_schedule"],
        true
    );
    let items = revision_list(&app, "ada", "leaf.spring", "demo-en").await;
    assert!(
        items.iter().all(|item| item["is_scheduled"] == false),
        "{items:#?}"
    );
}

#[laravel::test]
async fn an_unpublish_is_audited_and_emits_leaf_unpublished() {
    let app = TestApp::fixture(Fixture::Ux).await;

    unpublish_now(&app, "paula", "leaf.winterSale", "demo-en")
        .await
        .expect("paula unpublishes the winter sale");

    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "unpublished", "{entry:#}");
    assert_eq!(entry["action"], "UnpublishLeaf");
    assert_eq!(
        entry["details"],
        json!({ "revision": 3, "redirects_created": 0 })
    );
    let events = events_named(&app, "LeafUnpublished");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["revision"], 3);
    assert_eq!(events[0]["scheduled"], false);
    assert_eq!(app.write_log().len(), 1);
    assert_eq!(app.write_log()[0].action, "UnpublishLeaf");
}

#[laravel::test]
async fn a_publish_on_a_disabled_or_trashed_leaf_is_refused_in_the_order_of_the_checks() {
    let app = TestApp::fixture(Fixture::Ux).await;

    // `leaf.team` was never enabled on `demo-nl`: it has no working draft there.
    let not_enabled = app
        .as_user("ada")
        .dispatch(publish("leaf.team", "demo-nl", Version::FIRST))
        .await
        .expect_err("team is not enabled on demo-nl");
    let trashed = app
        .as_user("ada")
        .dispatch(publish("leaf.oldPromo", "demo-en", Version::FIRST))
        .await
        .expect_err("old promo is in the trash");
    let unknown_site = app
        .as_user("ada")
        .dispatch(publish("leaf.home", "no-such-site", Version::FIRST))
        .await
        .expect_err("no such site");

    assert_eq!(conflict_reason(&not_enabled), "not_enabled");
    assert_eq!(trashed.kind, ErrorKind::Trashed, "{trashed}");
    assert_eq!(unknown_site.kind, ErrorKind::NotFound, "{unknown_site}");
    assert_eq!(audit_count(&app).await, 10);
    assert!(app.write_log().is_empty());
}

#[laravel::test]
async fn the_four_publishing_actions_are_listed_with_publish_and_unpublish_is_destructive() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let actions = app.resolve::<ActionRegistry>();

    for (wire, name, code, event, destructive) in [
        (
            "leaf_publish",
            "PublishLeaf",
            "published",
            "LeafPublished",
            false,
        ),
        (
            "leaf_unpublish",
            "UnpublishLeaf",
            "unpublished",
            "LeafUnpublished",
            true,
        ),
        (
            "leaf_schedule",
            "ScheduleLeaf",
            "scheduled_publish",
            "LeafScheduled",
            false,
        ),
        (
            "leaf_unschedule",
            "UnscheduleLeaf",
            "cancelled_schedule",
            "LeafUnscheduled",
            false,
        ),
    ] {
        let entry = actions.get(wire).unwrap_or_else(|| panic!("{wire}"));
        let meta = &entry.meta;
        assert_eq!(
            (meta.name, meta.audit_code, meta.event),
            (name, code, event)
        );
        assert_eq!(
            meta.needs,
            [oxleaf::action::Permission::Leaf(
                oxleaf::auth::LeafAction::Publish
            )],
            "{wire}"
        );
        assert!(!meta.user_only, "{wire}");
        assert_eq!(
            [meta.cli, meta.mcp, meta.destructive],
            [true, true, destructive],
            "{wire}"
        );
        let mut required: Vec<&str> = entry.input_schema["required"]
            .as_array()
            .expect("required")
            .iter()
            .map(|key| key.as_str().expect("a key"))
            .collect();
        required.sort_unstable();
        assert_eq!(required, ["base_version", "leaf", "site"], "{wire}");
    }
    let schedule = actions.get("leaf_schedule").expect("registered");
    let mut keys: Vec<&str> = schedule.input_schema["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["base_version", "leaf", "publish_at", "site", "unpublish_at"]
    );
}

#[laravel::test]
async fn ac_publish_17_a_publish_on_a_disabled_localization_is_not_enabled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let before = version(&app, "leaf.services", "demo-nl").await;
    let revisions = revision_count(&app, "leaf.services", "demo-nl").await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables services on demo-nl");

    let error = app
        .as_user("paula")
        .dispatch(publish("leaf.services", "demo-nl", before))
        .await
        .expect_err("services is disabled on demo-nl");

    assert_eq!(conflict_reason(&error), "not_enabled");
    assert_eq!(
        revision_count(&app, "leaf.services", "demo-nl").await,
        revisions
    );
    assert!(events_named(&app, "LeafPublished").is_empty());
}

#[laravel::test]
async fn the_other_publishing_actions_on_a_disabled_localization_are_not_enabled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let services = version(&app, "leaf.services", "demo-nl").await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.services"), "site": "demo-nl" }),
        )
        .await
        .expect("paula disables services on demo-nl");
    let paula = app.as_user("paula");

    let unpublished = paula
        .dispatch(unpublish("leaf.services", "demo-nl", services))
        .await
        .expect_err("disabled");
    let scheduled = paula
        .dispatch(schedule(
            "leaf.services",
            "demo-nl",
            services,
            Some("2026-12-10T09:00:00Z"),
            None,
        ))
        .await
        .expect_err("disabled");
    let unscheduled = paula
        .dispatch(unschedule("leaf.services", "demo-nl", services))
        .await
        .expect_err("disabled");
    let restored = app
        .as_user("ada")
        .dispatch_json(
            "revision_restore",
            json!({
                "leaf": id("leaf.services"), "site": "demo-nl",
                "base_version": services, "revision": 1,
            }),
        )
        .await
        .expect_err("disabled");
    let absent = paula
        .dispatch(publish("leaf.team", "demo-nl", Version::FIRST))
        .await
        .expect_err("team is absent on demo-nl");

    for error in [&unpublished, &scheduled, &unscheduled, &restored, &absent] {
        assert_eq!(conflict_reason(error), "not_enabled", "{error}");
    }
}

#[laravel::test]
async fn ac_publish_04_a_leaf_in_the_trash_is_not_found() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .read_json(
            "leaf_get",
            json!({ "leaf": id("leaf.oldPromo"), "site": "demo-en" }),
        )
        .await
        .expect_err("in the trash");

    assert_eq!(error.kind, ErrorKind::NotFound, "{error}");
}

#[laravel::test]
async fn ac_publish_18_a_leaf_in_the_trash_cannot_be_published() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let error = app
        .as_user("ada")
        .dispatch(publish("leaf.oldPromo", "demo-en", Version::FIRST))
        .await
        .expect_err("in the trash");

    assert_eq!(error.kind, ErrorKind::Trashed, "{error}");
}
