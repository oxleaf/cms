//! SCHED: `ScheduleLeaf` and `UnscheduleLeaf`, the rules of the scheduled times and the scheduled
//! snapshot, and the scheduler's job `schedule.run_due` with its system operations
//! `PublishScheduled` and `UnpublishScheduled`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the ACs
//! stand on: the event and the audit details of a schedule, of a cancel and of a scheduled publish,
//! a schedule taken again, every rule of the times at once, a scheduled publish that a slug clash
//! cancels and a scheduled unpublish with nothing to remove; they carry no AC ID. AC-SCHED-23 is
//! not checked here: its setup deletes a leaf, which arrives with the trash. Every test runs on
//! both databases; the check of the `starter` binary runs it through `TestApp::bin` on the test's
//! database, which the gate `build` builds.

use laravel::time::Timestamp;
use oxleaf::ErrorKind;
use oxleaf::editorial::{ExecutedJob, JobOutcome, Status, UpdateLeaf};
use oxleaf::storage::{Stamp, StampActor, StampNames, StampSource};
use oxleaf::testing::{Fixture, TestApp};
use serde_json::{Value, json};

use crate::publish::{
    FIXTURE_NOW, at, audit_count, conflict_reason, events_named, get, get_live, handle, id, leaf,
    newest_entry, problems, save_now, schedule_now, unschedule_now, version,
};
use crate::revision::{revision_count, revision_list};

/// The jobs of a run that executed an operation for a leaf of the UX fixture, as (operation,
/// outcome), in execution order.
pub(crate) fn jobs_for(executed: &[ExecutedJob], name: &str) -> Vec<(String, JobOutcome)> {
    let leaf = leaf(name);
    executed
        .iter()
        .filter(|job| job.leaf == Some(leaf))
        .map(|job| (job.operation.clone().unwrap_or_default(), job.outcome))
        .collect()
}

/// The app clock is set to `now` and the scheduler runs once.
pub(crate) async fn run_at(app: &TestApp, now: &str) -> Vec<ExecutedJob> {
    app.clock().set(at(now));
    app.run_scheduler().await
}

/// The newest entry of `audit_list`, as `ada` reads it, whose target is a leaf of the UX fixture.
async fn newest_entry_of(app: &TestApp, name: &str) -> Value {
    let page = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("ada reads the audit log");
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|entry| entry["target"]["id"] == id(name))
        .cloned()
        .unwrap_or_else(|| panic!("no audit entry of {name} in {page:#}"))
}

#[laravel::test]
async fn ac_sched_01_scheduling_a_draft_takes_a_snapshot_with_revision_2() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let scheduled = schedule_now(
        &app,
        "paula",
        "leaf.contact",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        None,
    )
    .await
    .expect("paula schedules contact");

    assert_eq!(scheduled.status, Status::Scheduled, "{scheduled:?}");
    let schedule = serde_json::to_value(&scheduled.schedule).expect("serializes");
    assert_eq!(
        schedule["publish_at"], "2026-12-10T09:00:00Z",
        "{schedule:#}"
    );
    assert_eq!(schedule["snapshot_revision"], 2);
    assert_eq!(schedule["snapshot_is_current"], true);
    let items = revision_list(&app, "ada", "leaf.contact", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 2, "{newest:#}");
    assert_eq!(newest["event"], "scheduled");
    assert_eq!(newest["is_draft"], true);
    assert_eq!(newest["is_scheduled"], true);
    assert_eq!(newest_entry(&app).await["code"], "scheduled_publish");
    assert_eq!(events_named(&app, "LeafScheduled").len(), 1);
}

#[laravel::test]
async fn ac_sched_02_a_publish_time_in_the_past_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = schedule_now(
        &app,
        "paula",
        "leaf.contact",
        "demo-en",
        Some("2026-11-30T09:00:00Z"),
        None,
    )
    .await
    .expect_err("the time is in the past");

    let found = problems(&refused);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["path"], "@publish_at");
    assert_eq!(found[0]["key"], "schedule.future");
    assert_eq!(found[0]["tier"], "save");
    assert_eq!(
        get(&app, "leaf.contact", "demo-en").await["schedule"],
        Value::Null
    );
}

#[laravel::test]
async fn ac_sched_03_a_publish_time_equal_to_now_is_not_in_the_future() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = schedule_now(
        &app,
        "paula",
        "leaf.contact",
        "demo-en",
        Some(FIXTURE_NOW),
        None,
    )
    .await
    .expect_err("now is not later than now");

    let found = problems(&refused);
    assert!(
        found
            .iter()
            .any(|problem| problem["key"] == "schedule.future"),
        "{found:#?}"
    );
}

#[laravel::test]
async fn ac_sched_04_an_unpublish_before_the_publish_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = schedule_now(
        &app,
        "paula",
        "leaf.contact",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        Some("2026-12-09T09:00:00Z"),
    )
    .await
    .expect_err("the unpublish comes first");

    let found = problems(&refused);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["path"], "@unpublish_at");
    assert_eq!(found[0]["key"], "schedule.order");
}

#[laravel::test]
async fn ac_sched_05_a_schedule_without_a_time_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = schedule_now(&app, "paula", "leaf.contact", "demo-en", None, None)
        .await
        .expect_err("no time");

    let found = problems(&refused);
    assert!(
        found
            .iter()
            .any(|problem| problem["key"] == "schedule.required"),
        "{found:#?}"
    );
    assert_eq!(found[0]["path"], "@publish_at");
}

#[laravel::test]
async fn ac_sched_06_a_scheduled_unpublish_keeps_the_status_and_appends_no_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let scheduled = schedule_now(
        &app,
        "paula",
        "leaf.home",
        "demo-en",
        None,
        Some("2027-01-15T09:00:00Z"),
    )
    .await
    .expect("paula schedules the unpublish of home");

    assert_eq!(scheduled.status, Status::Published, "{scheduled:?}");
    let schedule = serde_json::to_value(&scheduled.schedule).expect("serializes");
    assert_eq!(
        schedule["unpublish_at"], "2027-01-15T09:00:00Z",
        "{schedule:#}"
    );
    assert_eq!(revision_count(&app, "leaf.home", "demo-en").await, 2);
}

#[laravel::test]
async fn ac_sched_07_an_unpublish_of_a_leaf_that_is_not_published_needs_a_publish_time() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = schedule_now(
        &app,
        "paula",
        "leaf.contact",
        "demo-en",
        None,
        Some("2027-01-15T09:00:00Z"),
    )
    .await
    .expect_err("contact has no live version");

    let found = problems(&refused);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0]["path"], "@publish_at");
    assert_eq!(found[0]["key"], "schedule.publishRequired");
}

#[laravel::test]
async fn ac_sched_08_an_editor_may_not_schedule_or_unschedule() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let schedule = schedule_now(
        &app,
        "eddie",
        "leaf.contact",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        None,
    )
    .await
    .expect_err("eddie has no publish");
    let unschedule = unschedule_now(&app, "eddie", "leaf.spring", "demo-en")
        .await
        .expect_err("eddie has no publish");

    assert_eq!(schedule.kind, ErrorKind::PermissionDenied, "{schedule}");
    assert_eq!(unschedule.kind, ErrorKind::PermissionDenied, "{unschedule}");
    assert_eq!(
        get(&app, "leaf.spring", "demo-en").await["status"],
        "scheduled"
    );
}

#[laravel::test]
async fn ac_sched_14_a_save_after_scheduling_leaves_the_snapshot_alone() {
    let app = TestApp::fixture(Fixture::Ux).await;

    save_now(
        &app,
        "paula",
        "leaf.spring",
        "demo-en",
        json!({ "title": "Spring sale" }),
    )
    .await;

    let spring = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(spring["status"], "scheduled", "{spring:#}");
    assert_eq!(spring["schedule"]["snapshot_revision"], 2);
    assert_eq!(spring["draft"]["revision"], 3);
    assert_eq!(spring["schedule"]["snapshot_is_current"], false);
}

#[laravel::test]
async fn ac_sched_20_a_leaf_without_a_schedule_cannot_be_unscheduled() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = unschedule_now(&app, "paula", "leaf.contact", "demo-en")
        .await
        .expect_err("contact has no schedule");

    assert_eq!(conflict_reason(&refused), "not_scheduled");
}

#[laravel::test]
async fn ac_sched_21_unscheduling_a_scheduled_unpublish_keeps_the_leaf_published() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let cancelled = unschedule_now(&app, "paula", "leaf.winterSale", "demo-en")
        .await
        .expect("paula cancels the unpublish");

    assert_eq!(cancelled.schedule, None);
    let winter = get(&app, "leaf.winterSale", "demo-en").await;
    assert_eq!(winter["status"], "published", "{winter:#}");
    assert_eq!(winter["schedule"], Value::Null);
}

#[laravel::test]
async fn ac_sched_26_a_schedule_without_a_publish_time_removes_the_snapshot() {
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
    .expect("paula schedules the publish of home");
    let revisions = revision_count(&app, "leaf.home", "demo-en").await;

    schedule_now(
        &app,
        "paula",
        "leaf.home",
        "demo-en",
        None,
        Some("2026-12-20T09:00:00Z"),
    )
    .await
    .expect("paula replaces it with an unpublish");

    let home = get(&app, "leaf.home", "demo-en").await;
    assert_eq!(home["status"], "published", "{home:#}");
    assert_eq!(home["schedule"]["publish_at"], Value::Null);
    assert_eq!(home["schedule"]["snapshot_revision"], Value::Null);
    assert_eq!(home["schedule"]["unpublish_at"], "2026-12-20T09:00:00Z");
    assert_eq!(
        revision_count(&app, "leaf.home", "demo-en").await,
        revisions
    );
}

#[laravel::test]
async fn a_schedule_is_audited_and_emits_leaf_scheduled_with_its_times() {
    let app = TestApp::fixture(Fixture::Ux).await;

    schedule_now(
        &app,
        "paula",
        "leaf.home",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        Some("2026-12-20T09:00:00Z"),
    )
    .await
    .expect("paula schedules home");

    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "scheduled_publish", "{entry:#}");
    assert_eq!(entry["action"], "ScheduleLeaf");
    assert_eq!(entry["target"]["id"], id("leaf.home"));
    assert_eq!(entry["site"], "demo-en");
    assert_eq!(
        entry["details"],
        json!({
            "publish_at": "2026-12-10T09:00:00Z",
            "unpublish_at": "2026-12-20T09:00:00Z",
            "revision": 3,
        })
    );
    let events = events_named(&app, "LeafScheduled");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["leaf"], id("leaf.home"), "{:#}", events[0]);
    assert_eq!(events[0]["publish_at"], "2026-12-10T09:00:00Z");
    assert_eq!(events[0]["unpublish_at"], "2026-12-20T09:00:00Z");
    let items = revision_list(&app, "ada", "leaf.home", "demo-en").await;
    assert_eq!(
        items[0]["detail"],
        json!({ "publish_at": "2026-12-10T09:00:00Z", "unpublish_at": "2026-12-20T09:00:00Z" })
    );
    let home = get(&app, "leaf.home", "demo-en").await;
    assert_eq!(home["schedule"]["scheduled_at"], FIXTURE_NOW);
    assert_eq!(home["schedule"]["scheduled_by"]["user"], id("user.paula"));
    assert_eq!(home["version"], json!(1));
}

#[laravel::test]
async fn a_cancel_is_audited_with_the_cancelled_times_and_appends_no_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    assert_eq!(revision_count(&app, "leaf.spring", "demo-en").await, 2);

    let cancelled = unschedule_now(&app, "paula", "leaf.spring", "demo-en")
        .await
        .expect("paula cancels the publish of spring");

    assert_eq!(cancelled.status, Status::Draft, "{cancelled:?}");
    assert_eq!(revision_count(&app, "leaf.spring", "demo-en").await, 2);
    let items = revision_list(&app, "ada", "leaf.spring", "demo-en").await;
    assert_eq!(items[0]["event"], "scheduled", "{items:#?}");
    assert_eq!(items[0]["is_scheduled"], false);
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "cancelled_schedule", "{entry:#}");
    assert_eq!(
        entry["details"],
        json!({ "publish_at": "2026-12-08T09:00:00Z", "unpublish_at": null, "reason": "cancelled" })
    );
    let events = events_named(&app, "LeafUnscheduled");
    assert_eq!(events.len(), 1, "{events:#?}");
    assert_eq!(events[0]["reason"], "cancelled");
}

#[laravel::test]
async fn scheduling_again_takes_a_new_snapshot() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_now(
        &app,
        "paula",
        "leaf.spring",
        "demo-en",
        json!({ "title": "Spring sale" }),
    )
    .await;

    let scheduled = schedule_now(
        &app,
        "paula",
        "leaf.spring",
        "demo-en",
        Some("2026-12-08T09:00:00Z"),
        None,
    )
    .await
    .expect("paula updates the scheduled version");

    let schedule = serde_json::to_value(&scheduled.schedule).expect("serializes");
    assert_eq!(schedule["snapshot_revision"], 4, "{schedule:#}");
    assert_eq!(schedule["snapshot_is_current"], true);
    let items = revision_list(&app, "ada", "leaf.spring", "demo-en").await;
    let marked: Vec<&Value> = items
        .iter()
        .filter(|item| item["is_scheduled"] == true)
        .collect();
    assert_eq!(marked.len(), 1, "{items:#?}");
    assert_eq!(marked[0]["number"], 4);
}

#[laravel::test]
async fn every_failing_rule_of_the_times_is_reported_in_order() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let refused = schedule_now(
        &app,
        "paula",
        "leaf.home",
        "demo-en",
        Some("2026-11-01T09:00:00Z"),
        Some("2026-10-01T09:00:00Z"),
    )
    .await
    .expect_err("both times are in the past and in the wrong order");

    let found: Vec<(Value, Value)> = problems(&refused)
        .into_iter()
        .map(|problem| (problem["path"].clone(), problem["key"].clone()))
        .collect();
    assert_eq!(
        found,
        [
            (json!("@publish_at"), json!("schedule.future")),
            (json!("@unpublish_at"), json!("schedule.future")),
            (json!("@unpublish_at"), json!("schedule.order")),
        ]
    );
    assert_eq!(
        get(&app, "leaf.home", "demo-en").await["schedule"],
        Value::Null
    );
}

#[laravel::test]
async fn ac_sched_09_the_scheduler_publishes_spring_at_its_time_as_paula() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let executed = run_at(&app, "2026-12-08T09:00:01Z").await;

    assert_eq!(
        executed,
        [ExecutedJob {
            job: "schedule.run_due".to_owned(),
            operation: Some("PublishScheduled".to_owned()),
            leaf: Some(leaf("leaf.spring")),
            asset: None,
            site: Some("demo-en".to_owned()),
            outcome: JobOutcome::Done,
        }]
    );
    let spring = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(spring["status"], "published", "{spring:#}");
    assert_eq!(spring["schedule"], Value::Null);
    let items = revision_list(&app, "ada", "leaf.spring", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 3, "{newest:#}");
    assert_eq!(newest["event"], "published");
    assert_eq!(newest["actor"]["kind"], "user");
    assert_eq!(newest["actor"]["user"], id("user.paula"));
    assert_eq!(newest["source"], "scheduler");
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["source"], "scheduler");
    assert_eq!(entry["actor"]["kind"], "user");
    assert_eq!(entry["actor"]["user"], id("user.paula"));
    let published = events_named(&app, "LeafPublished");
    assert_eq!(published.len(), 1, "{published:#?}");
    assert_eq!(published[0]["leaf"], id("leaf.spring"));
    assert_eq!(published[0]["scheduled"], true);
}

#[laravel::test]
async fn ac_sched_10_a_second_before_its_time_spring_stays_scheduled() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let executed = run_at(&app, "2026-12-08T08:59:59Z").await;

    assert_eq!(jobs_for(&executed, "leaf.spring"), [], "{executed:?}");
    assert_eq!(
        get(&app, "leaf.spring", "demo-en").await["status"],
        "scheduled"
    );
    assert_eq!(revision_count(&app, "leaf.spring", "demo-en").await, 2);
}

#[laravel::test]
async fn ac_sched_11_at_exactly_its_time_spring_is_published() {
    let app = TestApp::fixture(Fixture::Ux).await;

    run_at(&app, "2026-12-08T09:00:00Z").await;

    assert_eq!(
        get(&app, "leaf.spring", "demo-en").await["status"],
        "published"
    );
}

#[laravel::test]
async fn ac_sched_12_a_save_after_scheduling_stays_in_the_working_draft() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_now(
        &app,
        "paula",
        "leaf.spring",
        "demo-en",
        json!({ "title": "Spring sale" }),
    )
    .await;

    run_at(&app, "2026-12-08T09:00:01Z").await;

    let live = get_live(&app, "leaf.spring", "demo-en").await;
    let draft = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(live["fields"]["title"], "Spring campaign", "{live:#}");
    assert_eq!(draft["fields"]["title"], "Spring sale", "{draft:#}");
    assert_eq!(draft["status"], "changed");
    assert_eq!(draft["live"]["revision"], 4);
    assert_eq!(draft["draft"]["revision"], 3);
}

#[laravel::test]
async fn ac_sched_13_scheduling_again_after_a_save_publishes_the_new_content() {
    let app = TestApp::fixture(Fixture::Ux).await;
    save_now(
        &app,
        "paula",
        "leaf.spring",
        "demo-en",
        json!({ "title": "Spring sale" }),
    )
    .await;
    schedule_now(
        &app,
        "paula",
        "leaf.spring",
        "demo-en",
        Some("2026-12-08T09:00:00Z"),
        None,
    )
    .await
    .expect("paula schedules the new version");

    run_at(&app, "2026-12-08T09:00:01Z").await;

    let live = get_live(&app, "leaf.spring", "demo-en").await;
    assert_eq!(live["fields"]["title"], "Spring sale", "{live:#}");
    assert_eq!(
        get(&app, "leaf.spring", "demo-en").await["status"],
        "published"
    );
}

#[laravel::test]
async fn ac_sched_15_a_second_run_at_the_same_clock_publishes_nothing_again() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let first = run_at(&app, "2026-12-08T09:00:01Z").await;
    assert_eq!(
        jobs_for(&first, "leaf.spring"),
        [("PublishScheduled".to_owned(), JobOutcome::Done)]
    );

    let again = app.run_scheduler().await;

    assert_eq!(jobs_for(&again, "leaf.spring"), [], "{again:?}");
    assert_eq!(revision_count(&app, "leaf.spring", "demo-en").await, 3);
}

#[laravel::test]
async fn ac_sched_16_a_late_run_publishes_with_the_time_of_the_run() {
    let app = TestApp::fixture(Fixture::Ux).await;

    run_at(&app, "2026-12-20T00:00:00Z").await;

    let spring = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(spring["status"], "published", "{spring:#}");
    assert_eq!(spring["live"]["published_at"], "2026-12-20T00:00:00Z");
}

#[laravel::test]
async fn ac_sched_17_the_scheduler_unpublishes_winter_sale_at_its_time() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let executed = run_at(&app, "2026-12-31T23:00:01Z").await;

    assert_eq!(
        jobs_for(&executed, "leaf.winterSale"),
        [("UnpublishScheduled".to_owned(), JobOutcome::Done)]
    );
    let winter = get(&app, "leaf.winterSale", "demo-en").await;
    assert_eq!(winter["status"], "draft", "{winter:#}");
    assert_eq!(winter["live"], Value::Null);
    assert_eq!(winter["schedule"], Value::Null);
    let items = revision_list(&app, "ada", "leaf.winterSale", "demo-en").await;
    let newest = &items[0];
    assert_eq!(newest["number"], 3, "{newest:#}");
    assert_eq!(newest["event"], "unpublished");
    assert_eq!(newest["source"], "scheduler");
    let entry = newest_entry_of(&app, "leaf.winterSale").await;
    assert_eq!(entry["code"], "unpublished", "{entry:#}");
    assert_eq!(entry["source"], "scheduler");
}

#[laravel::test]
async fn ac_sched_18_both_due_times_run_the_publish_then_the_unpublish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    schedule_now(
        &app,
        "paula",
        "leaf.contact",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        Some("2026-12-11T09:00:00Z"),
    )
    .await
    .expect("paula schedules contact");

    let executed = run_at(&app, "2026-12-12T00:00:00Z").await;

    assert_eq!(
        jobs_for(&executed, "leaf.contact"),
        [
            ("PublishScheduled".to_owned(), JobOutcome::Done),
            ("UnpublishScheduled".to_owned(), JobOutcome::Done),
        ]
    );
    assert_eq!(
        get(&app, "leaf.contact", "demo-en").await["status"],
        "draft"
    );
    let items = revision_list(&app, "ada", "leaf.contact", "demo-en").await;
    let events: Vec<(Value, Value)> = items
        .iter()
        .take(3)
        .map(|item| (item["event"].clone(), item["number"].clone()))
        .collect();
    assert_eq!(
        events,
        [
            (json!("unpublished"), json!(4)),
            (json!("published"), json!(3)),
            (json!("scheduled"), json!(2)),
        ]
    );
}

#[laravel::test]
async fn ac_sched_19_an_unscheduled_publish_does_not_run() {
    let app = TestApp::fixture(Fixture::Ux).await;

    unschedule_now(&app, "paula", "leaf.spring", "demo-en")
        .await
        .expect("paula unschedules spring");
    let spring = get(&app, "leaf.spring", "demo-en").await;
    let entry = newest_entry(&app).await;
    let executed = run_at(&app, "2026-12-08T09:00:01Z").await;

    assert_eq!(spring["status"], "draft", "{spring:#}");
    assert_eq!(spring["schedule"], Value::Null);
    assert_eq!(entry["code"], "cancelled_schedule", "{entry:#}");
    assert_eq!(entry["details"]["reason"], "cancelled");
    assert_eq!(revision_count(&app, "leaf.spring", "demo-en").await, 2);
    assert_eq!(jobs_for(&executed, "leaf.spring"), [], "{executed:?}");
}

#[laravel::test]
async fn ac_sched_24_a_scheduled_publish_runs_although_paula_lost_publish() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let paula = id("user.paula");
    let stored = app
        .as_user("ada")
        .read_json("user_get", json!({ "user": paula }))
        .await
        .expect("ada reads paula");
    app.as_user("ada")
        .dispatch_json(
            "user_update",
            json!({
                "user": paula,
                "base_version": stored["version"],
                "assignments": [{ "role": "viewer", "scope": { "site_group": "demo" }, "panels": "all" }],
            }),
        )
        .await
        .expect("ada narrows paula to Viewer on demo");

    run_at(&app, "2026-12-08T09:00:01Z").await;

    assert_eq!(
        get(&app, "leaf.spring", "demo-en").await["status"],
        "published"
    );
    let items = revision_list(&app, "ada", "leaf.spring", "demo-en").await;
    let first = &items[0];
    assert_eq!(first["event"], "published", "{first:#}");
    assert_eq!(first["source"], "scheduler");
    assert_eq!(first["actor"]["user"], paula);
}

#[laravel::test]
async fn ac_sched_27_two_concurrent_runs_publish_spring_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock().set(at("2026-12-08T09:00:01Z"));

    let (first, second) = tokio::join!(app.run_scheduler(), app.run_scheduler());

    let done: Vec<&ExecutedJob> = first
        .iter()
        .chain(&second)
        .filter(|job| {
            job.leaf == Some(leaf("leaf.spring"))
                && job.operation.as_deref() == Some("PublishScheduled")
        })
        .collect();
    assert_eq!(done.len(), 1, "{first:?} {second:?}");
    assert_eq!(done[0].outcome, JobOutcome::Done);
    assert_eq!(revision_count(&app, "leaf.spring", "demo-en").await, 3);
}

#[laravel::test]
async fn ac_sched_28_starter_schedule_run_publishes_with_the_system_clock() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock().set(at("2020-01-01T00:00:00Z"));
    schedule_now(
        &app,
        "paula",
        "leaf.contact",
        "demo-en",
        Some("2020-01-02T00:00:00Z"),
        None,
    )
    .await
    .expect("paula schedules contact in 2020");

    // In test mode the binary's Oxleaf clock starts at `OXLEAF_TEST_NOW`, which the kit sets to the
    // app clock; the binary is given the system clock's now instead.
    let now = Timestamp::now().to_string();
    let ran = crate::cli::starter(
        &app,
        &["schedule:run".to_owned()],
        &[("OXLEAF_TEST_NOW", now.as_str())],
    )
    .await;

    assert_eq!(ran.exit_code, 0, "{ran:?}");
    assert_eq!(
        get(&app, "leaf.contact", "demo-en").await["status"],
        "published"
    );
}

#[laravel::test]
async fn a_scheduled_publish_is_audited_with_the_scheduled_time_and_its_previous_live_revision() {
    let app = TestApp::fixture(Fixture::Ux).await;
    schedule_now(
        &app,
        "paula",
        "leaf.services",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        None,
    )
    .await
    .expect("paula schedules services");

    run_at(&app, "2026-12-10T09:30:00Z").await;

    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "published", "{entry:#}");
    assert_eq!(entry["action"], "PublishScheduled");
    assert_eq!(entry["details"]["revision"], 5);
    assert_eq!(entry["details"]["previous_live_revision"], 2);
    assert_eq!(entry["details"]["scheduled_for"], "2026-12-10T09:00:00Z");
    assert_eq!(entry["details"]["redirects_created"], 0);
    let services = get(&app, "leaf.services", "demo-en").await;
    assert_eq!(services["status"], "published", "{services:#}");
    assert_eq!(services["live"]["published_at"], "2026-12-10T09:30:00Z");
    assert_eq!(services["live"]["revision"], 5);
    assert_eq!(services["draft"]["revision"], 5);
}

#[laravel::test]
async fn a_scheduled_publish_whose_slug_a_sibling_took_is_cancelled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // services has a live version, so its new slug waits in the working draft and in the snapshot;
    // contact has none, so the same slug takes effect for it at once.
    let rename = |name: &str, base| UpdateLeaf {
        leaf: leaf(name),
        site: handle("demo-en"),
        base_version: base,
        fields: None,
        slug: Some("reach-us".to_owned()),
        autosave_run: None,
    };
    let base = version(&app, "leaf.services", "demo-en").await;
    app.as_user("paula")
        .dispatch(rename("leaf.services", base))
        .await
        .expect("paula renames services");
    schedule_now(
        &app,
        "paula",
        "leaf.services",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        None,
    )
    .await
    .expect("paula schedules services");
    let base = version(&app, "leaf.contact", "demo-en").await;
    app.as_user("paula")
        .dispatch(rename("leaf.contact", base))
        .await
        .expect("contact takes the slug first");
    let revisions = revision_count(&app, "leaf.services", "demo-en").await;

    let executed = run_at(&app, "2026-12-10T09:00:01Z").await;

    assert_eq!(
        jobs_for(&executed, "leaf.services"),
        [("PublishScheduled".to_owned(), JobOutcome::Cancelled)]
    );
    let services = get(&app, "leaf.services", "demo-en").await;
    assert_eq!(services["status"], "changed", "{services:#}");
    assert_eq!(services["live"]["revision"], 2);
    assert_eq!(services["schedule"], Value::Null);
    assert_eq!(services["path"], "/services");
    assert_eq!(
        revision_count(&app, "leaf.services", "demo-en").await,
        revisions
    );
    let entry = newest_entry(&app).await;
    assert_eq!(entry["code"], "cancelled_schedule", "{entry:#}");
    assert_eq!(entry["action"], "PublishScheduled");
    assert_eq!(entry["source"], "scheduler");
    assert_eq!(entry["actor"]["user"], id("user.paula"));
    assert_eq!(entry["details"]["reason"], "validation_failed");
    assert_eq!(entry["details"]["publish_at"], "2026-12-10T09:00:00Z");
    assert_eq!(entry["details"]["problems"][0]["path"], "@slug");
    assert_eq!(
        entry["details"]["problems"][0]["key"],
        "validation.slug.taken"
    );
    let unscheduled = events_named(&app, "LeafUnscheduled");
    assert_eq!(unscheduled.len(), 1, "{unscheduled:#?}");
    assert_eq!(unscheduled[0]["reason"], "validation_failed");
    // The run publishes spring, whose time came before; services is not published.
    assert!(
        events_named(&app, "LeafPublished")
            .iter()
            .all(|event| event["leaf"] != id("leaf.services"))
    );
}

#[laravel::test]
async fn a_scheduled_unpublish_without_a_live_version_only_removes_the_schedule() {
    let app = TestApp::fixture(Fixture::Ux).await;
    schedule_now(
        &app,
        "paula",
        "leaf.home",
        "demo-en",
        None,
        Some("2026-12-05T00:00:00Z"),
    )
    .await
    .expect("paula schedules the unpublish of home");
    // The live version goes below the dispatcher, so the schedule stays.
    let paula = oxleaf::id::UserId::from_uuid(oxleaf::testing::fixture_id("user.paula"))
        .expect("never nil");
    let mut tx = app.storage().begin().await.expect("a transaction");
    tx.unpublish(
        leaf("leaf.home"),
        "demo-en",
        Stamp {
            actor: StampActor::User(paula),
            source: StampSource::Admin,
            at: at(FIXTURE_NOW),
            names: StampNames::default(),
        },
    )
    .await
    .expect("unpublishes");
    tx.commit().await.expect("commits");
    let entries = audit_count(&app).await;
    let revisions = revision_count(&app, "leaf.home", "demo-en").await;

    let executed = run_at(&app, "2026-12-05T00:00:01Z").await;

    assert_eq!(
        jobs_for(&executed, "leaf.home"),
        [("UnpublishScheduled".to_owned(), JobOutcome::Skipped)]
    );
    assert_eq!(
        get(&app, "leaf.home", "demo-en").await["schedule"],
        Value::Null
    );
    assert_eq!(audit_count(&app).await, entries);
    assert_eq!(
        revision_count(&app, "leaf.home", "demo-en").await,
        revisions
    );
    assert!(events_named(&app, "LeafUnpublished").is_empty());
}

#[laravel::test]
async fn ac_sched_25_a_scheduled_publish_runs_on_a_disabled_localization() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_disable",
            json!({ "leaf": id("leaf.spring"), "site": "demo-en" }),
        )
        .await
        .expect("paula disables spring on demo-en");

    let executed = run_at(&app, "2026-12-08T09:00:01Z").await;
    let between = get(&app, "leaf.spring", "demo-en").await;
    app.as_user("paula")
        .dispatch_json(
            "leaf_enable",
            json!({ "leaf": id("leaf.spring"), "site": "demo-en" }),
        )
        .await
        .expect("paula enables spring again");

    assert_eq!(
        jobs_for(&executed, "leaf.spring"),
        [("PublishScheduled".to_owned(), JobOutcome::Done)]
    );
    assert_eq!(between["status"], "disabled", "{between:#}");
    let after = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(after["status"], "published", "{after:#}");
    assert_eq!(after["schedule"], Value::Null, "{after:#}");
}

/// The setup of AC-SCHED-22: on `leaf.releaseNotes` (`demo-en`) `paula` saves the category
/// Community, schedules the publish (and the unpublish, when given), saves the category Product,
/// and then moves `leaf.catCommunity` to the trash.
async fn snapshot_with_a_trashed_category(app: &TestApp, unpublish_at: Option<&str>) {
    let community = json!({ "category": crate::publish::id("leaf.catCommunity") });
    crate::publish::save_now(app, "paula", "leaf.releaseNotes", "demo-en", community).await;
    crate::publish::schedule_now(
        app,
        "paula",
        "leaf.releaseNotes",
        "demo-en",
        Some("2026-12-10T09:00:00Z"),
        unpublish_at,
    )
    .await
    .expect("paula schedules the release notes");
    let product = json!({ "category": crate::publish::id("leaf.catProduct") });
    crate::publish::save_now(app, "paula", "leaf.releaseNotes", "demo-en", product).await;
    crate::bin::delete_as(app, "paula", "leaf.catCommunity")
        .await
        .expect("only the snapshot and the trashed old promo refer to it");
}

#[laravel::test]
async fn ac_sched_22_a_snapshot_with_a_missing_item_is_cancelled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    snapshot_with_a_trashed_category(&app, None).await;

    let executed = run_at(&app, "2026-12-10T09:00:01Z").await;

    assert_eq!(
        jobs_for(&executed, "leaf.releaseNotes"),
        [("PublishScheduled".to_owned(), JobOutcome::Cancelled)],
        "{executed:?}"
    );
    let notes = crate::publish::get(&app, "leaf.releaseNotes", "demo-en").await;
    assert_eq!(notes["status"], "draft", "{notes:#}");
    assert_eq!(notes["live"], Value::Null);
    assert_eq!(notes["schedule"], Value::Null);
    let entry = crate::publish::newest_entry(&app).await;
    assert_eq!(entry["code"], "cancelled_schedule", "{entry:#}");
    assert_eq!(entry["source"], "scheduler", "{entry:#}");
    assert_eq!(entry["actor"]["user"], crate::publish::id("user.paula"));
    assert_eq!(entry["details"]["reason"], "validation_failed", "{entry:#}");
}

#[laravel::test]
async fn ac_sched_23_the_unpublish_of_a_cancelled_publish_is_skipped() {
    let app = TestApp::fixture(Fixture::Ux).await;
    snapshot_with_a_trashed_category(&app, Some("2026-12-11T09:00:00Z")).await;
    let entries = async || {
        app.as_user("ada")
            .read_json(
                "audit_list",
                json!({ "leaf": crate::publish::id("leaf.releaseNotes") }),
            )
            .await
            .expect("the audit log")["total"]
            .as_u64()
            .expect("a total")
    };
    let before = entries().await;

    let executed = run_at(&app, "2026-12-12T00:00:00Z").await;

    assert_eq!(
        jobs_for(&executed, "leaf.releaseNotes"),
        [
            ("PublishScheduled".to_owned(), JobOutcome::Cancelled),
            ("UnpublishScheduled".to_owned(), JobOutcome::Skipped),
        ],
        "{executed:?}"
    );
    assert_eq!(entries().await, before + 1);
    let rows = app
        .database()
        .query(
            "SELECT id FROM oxleaf_schedules WHERE leaf_id = $1",
            &[json!(crate::publish::id("leaf.releaseNotes"))],
        )
        .await;
    assert!(rows.is_empty(), "{rows:?}");
}
