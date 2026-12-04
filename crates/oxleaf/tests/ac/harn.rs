//! HARN: the test kit (docs/spec/harness.md 3.6, 4.4 and 13).
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test the kit
//! itself; they carry no AC ID and run on both databases like every other test.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use oxleaf::clock::Clock as _;
use oxleaf::testing::{Db, FIXTURE_NOW, TestApp, TestAppBuilder, current_db};
use serde_json::{Value, json};

/// Set in a process that a test of this file started: it names what that process has to do.
const CHILD_ROLE: &str = "OXLEAF_KIT_CHILD";

/// The repository root: two directories above this crate.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/oxleaf lies two directories below the workspace root")
        .to_path_buf()
}

/// Whether this process is the child with the given role.
fn is_child(role: &str) -> bool {
    std::env::var(CHILD_ROLE).is_ok_and(|value| value == role)
}

/// Runs one test of this binary again, alone, in a process of its own. `environment` sets
/// (`Some`) or removes (`None`) variables for that process.
fn rerun(test: &str, role: &str, environment: &[(&str, Option<&str>)]) -> Output {
    let mut command = Command::new(std::env::current_exe().expect("the test executable"));
    command
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ROLE, role);
    for (name, value) in environment {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command.output().expect("the test executable starts again")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

// --- ACs ---------------------------------------------------------------------------------------

#[laravel::test]
async fn ac_harn_21_an_unknown_test_database_panics() {
    if is_child("build") {
        // Given a process started with OXLEAF_TEST_DB=mysql: this one.
        eprintln!("child: calling build");
        let _app = TestApp::builder().build().await;
        eprintln!("child: build returned");
        return;
    }

    let child = rerun(
        "harn::ac_harn_21_an_unknown_test_database_panics",
        "build",
        &[("OXLEAF_TEST_DB", Some("mysql"))],
    );
    let stderr = text(&child.stderr);

    assert!(!child.status.success(), "the child passed:\n{stderr}");
    assert!(stderr.contains("child: calling build"), "{stderr}");
    assert!(stderr.contains("panicked at"), "{stderr}");
    assert!(
        stderr.contains(r#"OXLEAF_TEST_DB must be "sqlite" or "postgres""#),
        "{stderr}"
    );
    assert!(!stderr.contains("child: build returned"), "{stderr}");
}

#[test]
fn ac_harn_64_outcome_reads_what_the_harness_prints() {
    /// What `pnpm harness outcome` prints for the arguments; `None` for `not recorded`.
    fn harness(arguments: &[&str]) -> Option<String> {
        let output = Command::new("pnpm")
            .args(["--silent", "harness", "outcome"])
            .args(arguments)
            .current_dir(workspace_root())
            .env("COREPACK_ENABLE_DOWNLOAD_PROMPT", "0")
            .output()
            .expect("pnpm starts");
        let printed = text(&output.stdout).trim_end().to_owned();
        match output.status.code() {
            Some(0) => Some(printed),
            Some(1) if printed == "not recorded" => None,
            code => panic!(
                "pnpm harness outcome {arguments:?} exited with {code:?}: {printed}\n{}",
                text(&output.stderr)
            ),
        }
    }

    assert_eq!(
        oxleaf::testing::outcome("inertia-dual", None),
        harness(&["inertia-dual"])
    );
    assert_eq!(
        oxleaf::testing::outcome("image-formats", Some("avif")),
        harness(&["image-formats", "avif"])
    );
}

// --- The kit itself ----------------------------------------------------------------------------

/// The registration of the kit's own tests: one site group with one site, which the kit gives
/// its default origin. An app without a site group does not boot (`site.no_groups`,
/// docs/spec/multisite.md 2.4).
fn one_site_group(ox: &mut oxleaf::Oxleaf) {
    ox.site_group("kit", |group| {
        group.site("kit-en", |site| site.locale("en"));
    });
}

/// An app of the kit's own tests: [`one_site_group`].
fn kit_app() -> TestAppBuilder {
    TestApp::builder().configure(one_site_group)
}

/// The name of the app's database: the file's path on SQLite, the database name on Postgres.
async fn database_name(app: &TestApp) -> String {
    let rows = match app.db() {
        Db::Sqlite => app.database().query("PRAGMA database_list", &[]).await,
        Db::Postgres => {
            app.database()
                .query("SELECT current_database()::text AS file", &[])
                .await
        }
    };
    rows[0]["file"].as_str().expect("a name").to_owned()
}

/// Whether a database still exists, asked through another app (`witness`) on Postgres.
async fn database_exists(witness: &TestApp, db: Db, name: &str) -> bool {
    match db {
        Db::Sqlite => Path::new(name).exists(),
        Db::Postgres => {
            let rows = witness
                .database()
                .query(
                    "SELECT 1 AS found FROM pg_database WHERE datname = $1",
                    &[json!(name)],
                )
                .await;
            !rows.is_empty()
        }
    }
}

#[laravel::test]
async fn an_app_runs_on_the_database_of_the_process_with_the_defaults_of_the_kit() {
    let app = kit_app().build().await;

    assert_eq!(app.db(), current_db());
    // The clock is a test clock at the fixtures' now.
    assert_eq!(
        app.clock()
            .now()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        FIXTURE_NOW
    );

    let name = database_name(&app).await;
    let harness = workspace_root().join("target/harness");
    match app.db() {
        Db::Sqlite => {
            let file = Path::new(&name);
            assert_eq!(file.parent(), Some(harness.join("db").as_path()), "{name}");
            let file_name = file
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a file name");
            let hex = file_name
                .strip_prefix("t_")
                .and_then(|rest| rest.strip_suffix(".sqlite"))
                .unwrap_or_else(|| panic!("{file_name} is not t_<hex>.sqlite"));
            assert_eq!(hex.len(), 12, "{file_name}");
            assert!(
                hex.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "{file_name}"
            );
        }
        Db::Postgres => {
            let hex = name
                .strip_prefix("oxleaf_t_")
                .unwrap_or_else(|| panic!("{name} does not start with oxleaf_t_"));
            assert_eq!(hex.len(), 12, "{name}");
            assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
        }
    }

    // Every migration ran on the template the database was copied from: the six storage
    // migrations of docs/spec/storage.md 3.10.
    assert_eq!(app.database().count("migrations").await, 6);
}

#[laravel::test]
async fn two_apps_in_one_process_are_isolated() {
    let first = kit_app()
        .env("APP_URL", "http://first.localhost:8000")
        .route("GET", "/who", 200, "first")
        .build()
        .await;
    let second = kit_app()
        .env("APP_URL", "http://second.localhost:8000")
        .env("OXLEAF_TEST_NOW", "2027-01-05T08:30:00.123456Z")
        .route("GET", "/who", 200, "second")
        .route("GET", "/only-second", 200, "here")
        .build()
        .await;

    // Each has its own routes and its own environment.
    assert_eq!(first.request("GET", "/who").send().await.text(), "first");
    assert_eq!(second.request("GET", "/who").send().await.text(), "second");
    assert_eq!(
        first.request("GET", "/only-second").send().await.status,
        404
    );
    assert_eq!(
        second.request("GET", "/only-second").send().await.status,
        200
    );

    // Its own clock.
    first.clock().advance(Duration::from_secs(90));
    let now = |response: oxleaf::testing::TestResponse| {
        response.header("oxleaf-test-now").map(str::to_owned)
    };
    assert_eq!(
        now(first.request("GET", "/who").send().await).as_deref(),
        Some("2026-12-01T12:01:30Z")
    );
    assert_eq!(
        now(second.request("GET", "/who").send().await).as_deref(),
        Some("2027-01-05T08:30:00.123Z")
    );

    // And its own database.
    assert_ne!(database_name(&first).await, database_name(&second).await);
    first
        .database()
        .query(
            "CREATE TABLE kit_notes (id INTEGER PRIMARY KEY, title TEXT NOT NULL)",
            &[],
        )
        .await;
    first
        .database()
        .query(
            "INSERT INTO kit_notes (id, title) VALUES ($1, $2)",
            &[json!(1), json!("One")],
        )
        .await;
    second
        .database()
        .query(
            "CREATE TABLE kit_notes (id INTEGER PRIMARY KEY, title TEXT NOT NULL)",
            &[],
        )
        .await;
    assert_eq!(first.database().count("kit_notes").await, 1);
    assert_eq!(second.database().count("kit_notes").await, 0);
}

#[laravel::test]
async fn a_request_goes_through_the_http_layer_to_a_route() {
    let app = kit_app()
        .route("GET", "/ping", 200, "pong")
        .route("POST", "/things", 201, r#"{"created":true}"#)
        .route("DELETE", "/things/7", 204, "")
        .build()
        .await;

    let pong = app.request("GET", "/ping").send().await;
    assert_eq!(pong.status, 200);
    assert_eq!(pong.body, b"pong");
    assert_eq!(pong.text(), "pong");
    // The route's handler reads the app clock inside the request.
    assert_eq!(pong.header("Oxleaf-Test-Now"), Some(FIXTURE_NOW));

    let created = app
        .request("POST", "/things")
        .header("accept", "application/json")
        .json(json!({ "title": "One" }))
        .send()
        .await;
    assert_eq!(created.status, 201);
    assert_eq!(created.json(), json!({ "created": true }));

    let deleted = app
        .request("DELETE", "/things/7")
        .body("application/octet-stream", vec![0, 159, 146, 150])
        .send()
        .await;
    assert_eq!(deleted.status, 204);
    assert!(deleted.body.is_empty());

    // The method and the path both count; nothing else answers.
    assert_eq!(app.request("POST", "/ping").send().await.status, 405);
    assert_eq!(app.request("GET", "/missing").send().await.status, 404);
    // The framework's health route, which every app of the kit registers as the fixture apps do.
    let health = app.request("GET", "/up").send().await;
    assert_eq!(health.status, 200, "{}", health.text());
    assert_eq!(health.header("oxleaf-test-url"), None);
}

#[laravel::test]
async fn a_request_carries_the_host_of_the_admin_origin_unless_the_test_names_another() {
    let app = kit_app()
        .env("APP_URL", "http://shop.localhost:8000")
        .env("OXLEAF_ADMIN_URL", "http://admin.localhost:8000")
        .route("GET", "/ping", 200, "pong")
        .build()
        .await;

    let default = app.request("GET", "/ping?page=2").send().await;
    // The host of APP_URL is a known host too.
    let named = app
        .request("GET", "/ping?page=2")
        .host("shop.localhost:8000")
        .send()
        .await;
    // The site of the kit's registration has the kit's default origin.
    let site = app.request("GET", "/ping").site("kit-en").send().await;
    // A path without its leading slash is the same path.
    let bare = app.request("GET", "ping").send().await;

    // The route's handler answers the URL of the request as the app saw it.
    assert_eq!(
        default.header("oxleaf-test-url"),
        Some("http://admin.localhost:8000/ping?page=2")
    );
    assert_eq!(
        named.header("oxleaf-test-url"),
        Some("http://shop.localhost:8000/ping?page=2")
    );
    assert_eq!(
        site.header("oxleaf-test-url"),
        Some("http://localhost:8000/ping")
    );
    assert_eq!(
        bare.header("oxleaf-test-url"),
        Some("http://admin.localhost:8000/ping")
    );

    // A host the app does not know gets the unknown-host answer instead of the route.
    let unknown = app
        .request("GET", "/ping")
        .host("brand-b.localhost:8000")
        .send()
        .await;
    assert_eq!(unknown.status, 400, "{}", unknown.text());
    assert_eq!(unknown.header("oxleaf-test-url"), None);
}

#[laravel::test]
async fn a_console_command_runs_in_the_test_process() {
    let app = kit_app().build().await;

    // A framework command that reads this app's database: every migration ran.
    let status = app.command(&["migrate:status"]).await;
    assert_eq!(status.exit_code, 0, "{status:?}");
    assert_eq!(status.stderr, "", "{status:?}");
    let ran: Vec<&str> = status
        .stdout
        .lines()
        .skip(1)
        .filter(|line| line.ends_with(" ran"))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(
        ran,
        [
            "2026_12_02_100001_oxleaf_trees",
            "2026_12_02_100002_oxleaf_localizations",
            "2026_12_02_100003_oxleaf_documents",
            "2026_12_02_100004_oxleaf_indexes",
            "2026_12_02_100005_oxleaf_relations",
            "2026_12_02_100006_oxleaf_search",
        ],
        "{status:?}"
    );

    let list = app.command(&["list"]).await;
    assert_eq!(list.exit_code, 0, "{list:?}");
    assert!(list.stdout.contains("migrate:status"), "{list:?}");
    assert_eq!(list.stderr, "", "{list:?}");

    let unknown = app.command(&["kit:no-such-command"]).await;
    assert_ne!(unknown.exit_code, 0, "{unknown:?}");
    assert!(
        unknown.stderr.contains("kit:no-such-command"),
        "{unknown:?}"
    );
}

#[laravel::test]
async fn the_database_is_read_as_json_rows() {
    let app = kit_app().build().await;
    let database = app.database();
    let (id, time, document) = match app.db() {
        Db::Sqlite => ("TEXT", "TEXT", "TEXT"),
        Db::Postgres => ("uuid", "timestamptz", "jsonb"),
    };
    database
        .query(
            &format!(
                "CREATE TABLE kit_things (id {id} PRIMARY KEY, title TEXT NOT NULL, position INTEGER NOT NULL, \
                 weight DOUBLE PRECISION, done BOOLEAN NOT NULL, created_at {time} NOT NULL, document {document}, note TEXT)"
            ),
            &[],
        )
        .await;

    let insert = "INSERT INTO kit_things (id, title, position, weight, done, created_at, document, note) \
                  VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";
    let inserted = database
        .query(
            insert,
            &[
                json!("0b9f4a6e-1c2d-4e3f-8a9b-0c1d2e3f4a5b"),
                json!("One"),
                json!(1),
                json!(2.5),
                json!(true),
                json!("2026-12-01T12:00:00.000Z"),
                json!({ "title": "One", "tags": ["a", "b"] }),
                Value::Null,
            ],
        )
        .await;
    assert!(inserted.is_empty());
    database
        .query(
            insert,
            &[
                json!("7c1e2d3f-4a5b-4c6d-9e8f-0a1b2c3d4e5f"),
                json!("Two"),
                json!(2),
                Value::Null,
                json!(false),
                json!("2026-12-01T12:00:01.500Z"),
                Value::Null,
                json!("second"),
            ],
        )
        .await;

    assert_eq!(database.count("kit_things").await, 2);

    let rows = database
        .query(
            "SELECT id, title, position, weight, done, created_at, note FROM kit_things WHERE position >= $1 ORDER BY position",
            &[json!(1)],
        )
        .await;
    assert_eq!(
        rows.iter().cloned().map(Value::Object).collect::<Vec<_>>(),
        [
            json!({
                "id": "0b9f4a6e-1c2d-4e3f-8a9b-0c1d2e3f4a5b", "title": "One", "position": 1, "weight": 2.5,
                "done": true, "created_at": "2026-12-01T12:00:00.000Z", "note": null
            }),
            json!({
                "id": "7c1e2d3f-4a5b-4c6d-9e8f-0a1b2c3d4e5f", "title": "Two", "position": 2, "weight": null,
                "done": false, "created_at": "2026-12-01T12:00:01.500Z", "note": "second"
            }),
        ]
    );
    // The columns come in the order of the statement.
    assert_eq!(
        rows[0].keys().collect::<Vec<_>>(),
        [
            "id",
            "title",
            "position",
            "weight",
            "done",
            "created_at",
            "note"
        ]
    );

    // A parameter in the form of a UUID or a time finds its row on both databases.
    let found = database
        .query(
            "SELECT title FROM kit_things WHERE id = $1 AND created_at = $2",
            &[
                json!("7c1e2d3f-4a5b-4c6d-9e8f-0a1b2c3d4e5f"),
                json!("2026-12-01T12:00:01.500Z"),
            ],
        )
        .await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["title"], json!("Two"));

    // A JSON column: a value on Postgres, the stored text on SQLite.
    let documents = database
        .query("SELECT document FROM kit_things ORDER BY position", &[])
        .await;
    let stored = json!({ "title": "One", "tags": ["a", "b"] });
    match app.db() {
        Db::Sqlite => assert_eq!(
            serde_json::from_str::<Value>(documents[0]["document"].as_str().expect("text"))
                .expect("JSON"),
            stored
        ),
        Db::Postgres => assert_eq!(documents[0]["document"], stored),
    }
    assert_eq!(documents[1]["document"], Value::Null);
}

#[laravel::test]
#[should_panic(expected = "TestDatabase::query failed")]
async fn a_statement_that_fails_panics() {
    let app = kit_app().build().await;

    app.database()
        .query("SELECT * FROM kit_no_such_table", &[])
        .await;
}

#[laravel::test]
#[should_panic(expected = "TestDatabase::count takes a table name")]
async fn count_takes_only_a_table_name() {
    let app = kit_app().build().await;

    app.database()
        .count("migrations; DROP TABLE migrations")
        .await;
}

#[laravel::test]
async fn the_database_is_gone_after_the_last_handle_drops() {
    let witness = kit_app().build().await;
    let app = kit_app().build().await;
    let db = app.db();
    let name = database_name(&app).await;
    assert!(database_exists(&witness, db, &name).await);

    // A clone and a database handle keep the app alive.
    let clone = app.clone();
    let database = app.database();
    drop(app);
    assert!(database_exists(&witness, db, &name).await);
    assert_eq!(database.count("migrations").await, 6);
    drop(database);
    assert!(database_exists(&witness, db, &name).await);
    assert_eq!(clone.request("GET", "/missing").send().await.status, 404);

    drop(clone);
    assert!(
        !database_exists(&witness, db, &name).await,
        "{name} is still there"
    );
    // The other app is untouched.
    assert_eq!(witness.database().count("migrations").await, 6);
}

#[laravel::test]
async fn the_builder_can_name_the_database_whatever_the_process_says() {
    let app = kit_app().db(Db::Sqlite).build().await;

    assert_eq!(app.db(), Db::Sqlite);
    let rows = app
        .database()
        .query("SELECT sqlite_version() AS version", &[])
        .await;
    let version = rows[0]["version"].as_str().expect("a version");
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u32>().expect("a number"));
    let (major, minor) = (parts.next().expect("major"), parts.next().expect("minor"));
    // The lowest SQLite that Oxleaf supports is 3.35.
    assert!((major, minor) >= (3, 35), "{version}");
}

#[laravel::test]
async fn the_registration_function_runs_once_per_app() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let app = TestApp::builder()
        .configure(move |oxleaf| {
            counted.fetch_add(1, Ordering::SeqCst);
            one_site_group(oxleaf);
        })
        .route("GET", "/ping", 200, "pong")
        .build()
        .await;

    assert_eq!(app.request("GET", "/ping").send().await.status, 200);
    assert_eq!(app.command(&["list"]).await.exit_code, 0);

    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[laravel::test]
async fn an_app_that_does_not_boot_is_a_boot_failure() {
    let failure = kit_app()
        .env("OXLEAF_TEST_NOW", "yesterday")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(
        failure
            .message
            .contains("oxleaf: OXLEAF_TEST_NOW is not an RFC 3339 UTC time"),
        "{}",
        failure.message
    );

    // A value the framework refuses when the app is created is a boot failure as well.
    let failure = kit_app()
        .env("APP_DEBUG", "maybe")
        .try_build()
        .await
        .err()
        .expect("the app is not created");
    assert!(failure.message.contains("APP_DEBUG"), "{}", failure.message);
}

#[laravel::test]
#[should_panic(expected = "oxleaf: OXLEAF_TEST_NOW is not an RFC 3339 UTC time")]
async fn build_panics_with_the_boot_error() {
    let _app = kit_app().env("OXLEAF_TEST_NOW", "yesterday").build().await;
}

#[laravel::test]
async fn an_app_outside_test_mode_has_no_test_clock() {
    let app = kit_app()
        .env("OXLEAF_TEST_MODE", "0")
        .route("GET", "/now", 200, "")
        .build()
        .await;

    // The system clock answers, not the fixtures' now.
    let response = app.request("GET", "/now").send().await;
    let now = response.header("oxleaf-test-now").expect("the header");
    assert!(now > "2026-12-02", "{now}");

    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = app.clock();
    }))
    .expect_err("clock() panics");
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .expect("a message");
    assert!(message.contains("the app has no test clock"), "{message}");
}

#[laravel::test]
async fn a_postgres_app_without_the_cluster_url_panics_with_the_command_to_run() {
    if is_child("build") {
        eprintln!("child: calling build");
        let _app = TestApp::builder().db(Db::Postgres).build().await;
        eprintln!("child: build returned");
        return;
    }

    let child = rerun(
        "harn::a_postgres_app_without_the_cluster_url_panics_with_the_command_to_run",
        "build",
        &[("OXLEAF_TEST_PG_URL", None)],
    );
    let stderr = text(&child.stderr);

    assert!(!child.status.success(), "the child passed:\n{stderr}");
    assert!(stderr.contains("child: calling build"), "{stderr}");
    assert!(
        stderr.contains("OXLEAF_TEST_PG_URL is not set; run: pnpm harness pg start"),
        "{stderr}"
    );
    assert!(!stderr.contains("child: build returned"), "{stderr}");
}

/// The body after the macro runs only on the named database.
fn runs_on(db: Db) -> bool {
    fn guarded(db: Db, ran: &mut bool) {
        oxleaf::testing::skip_unless_db!(db);
        *ran = true;
    }
    let mut ran = false;
    guarded(db, &mut ran);
    ran
}

/// The body after the macro runs only when the experiment recorded the value.
fn runs_for_outcome(two: Option<(&str, &str)>, three: Option<(&str, &str, &str)>) -> bool {
    fn guarded_two(experiment: &str, value: &str, ran: &mut bool) {
        oxleaf::testing::skip_unless_outcome!(experiment, value);
        *ran = true;
    }
    fn guarded_three(experiment: &str, key: &str, value: &str, ran: &mut bool) {
        oxleaf::testing::skip_unless_outcome!(experiment, key, value);
        *ran = true;
    }
    let mut ran = false;
    if let Some((experiment, value)) = two {
        guarded_two(experiment, value, &mut ran);
    }
    if let Some((experiment, key, value)) = three {
        guarded_three(experiment, key, value, &mut ran);
    }
    ran
}

#[test]
fn skip_unless_db_returns_from_the_test_in_the_other_run() {
    if is_child("skip") {
        // In a process on SQLite, a Postgres test returns after printing its line.
        let ran = runs_on(Db::Postgres);
        eprintln!("child: ran={ran}");
        return;
    }

    assert_eq!(runs_on(Db::Sqlite), current_db() == Db::Sqlite);
    assert_eq!(runs_on(Db::Postgres), current_db() == Db::Postgres);

    let child = rerun(
        "harn::skip_unless_db_returns_from_the_test_in_the_other_run",
        "skip",
        &[("OXLEAF_TEST_DB", Some("sqlite"))],
    );
    let stderr = text(&child.stderr);
    assert!(child.status.success(), "{stderr}");
    assert!(
        stderr.lines().any(|line| line == "oxleaf-skip: db"),
        "{stderr}"
    );
    assert!(stderr.contains("child: ran=false"), "{stderr}");
}

#[test]
fn skip_unless_outcome_returns_from_the_test_unless_the_outcome_is_recorded() {
    // What the repository records decides; the reader is the one of AC-HARN-64.
    let dual = oxleaf::testing::outcome("inertia-dual", None);
    let avif = oxleaf::testing::outcome("image-formats", Some("avif"));

    if is_child("skip") {
        let ran = runs_for_outcome(Some(("inertia-dual", "no-such-outcome")), None)
            || runs_for_outcome(None, Some(("image-formats", "avif", "no-such-value")));
        eprintln!("child: ran={ran}");
        return;
    }

    for value in ["inertia-react", "spa"] {
        assert_eq!(
            runs_for_outcome(Some(("inertia-dual", value)), None),
            dual.as_deref() == Some(value),
            "{value}"
        );
    }
    for value in ["on", "off"] {
        assert_eq!(
            runs_for_outcome(None, Some(("image-formats", "avif", value))),
            avif.as_deref() == Some(value),
            "{value}"
        );
    }

    let child = rerun(
        "harn::skip_unless_outcome_returns_from_the_test_unless_the_outcome_is_recorded",
        "skip",
        &[],
    );
    let stderr = text(&child.stderr);
    assert!(child.status.success(), "{stderr}");
    assert_eq!(
        stderr
            .lines()
            .filter(|line| *line == "oxleaf-skip: outcome")
            .count(),
        2,
        "{stderr}"
    );
    assert!(stderr.contains("child: ran=false"), "{stderr}");
}
