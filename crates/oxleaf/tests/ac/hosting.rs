//! HOSTING: the environment variables and their parsing, the boot warnings of production, the
//! scheduled tasks the provider registers and the deploy command `oxleaf:deploy`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. AC-HOSTING-01 (the
//! literals of `crates/oxleaf/src` against the catalogue) will be a static check. Every test runs
//! on both databases; the checks of the `starter` binary run it through `TestApp::bin` on the
//! test's database, which the gate `build` builds.

use std::path::Path;

use oxleaf::action::Source;
use oxleaf::audit::{AuditList, AuditLog};
use oxleaf::editorial::SchedulerRunner;
use oxleaf::install::{ENVIRONMENT, EnvScope, OxleafConfig, unknown_variables};
use oxleaf::testing::{Db, Fixture, TestApp};
use serde_json::{Value, json};

use crate::publish::{at, get};
use crate::schemas::{deploy_lab, harness_mini};

/// `HarnessMini` with none of the optional variables set: the kit's default poll interval (1000)
/// and its `OXLEAF_ADMIN_URL` are taken away again, since an empty value counts as unset, and
/// `APP_URL` is an origin no default could give.
fn without_optional_variables() -> oxleaf::testing::TestAppBuilder {
    harness_mini::builder()
        .env("OXLEAF_ADMIN_POLL_INTERVAL_MS", "")
        .env("OXLEAF_ADMIN_URL", "")
        .env("APP_URL", "http://admin.lab.test:8080")
}

#[laravel::test]
async fn ac_hosting_03_the_configuration_has_the_defaults_of_the_catalogue() {
    let app = without_optional_variables().build().await;

    let config: OxleafConfig = app.config();

    assert_eq!(config.poll_interval_ms, 15_000);
    assert_eq!(config.mcp_timeout_ms, 30_000);
    assert_eq!(config.mcp_rate_limit, 600);
    assert!(
        config.mcp_allowed_origins.is_empty(),
        "{:?}",
        config.mcp_allowed_origins
    );
    assert_eq!(config.admin_origin(), "http://admin.lab.test:8080");
}

#[laravel::test]
async fn ac_hosting_04_a_value_outside_what_a_variable_accepts_stops_the_boot() {
    let cases = [
        (
            "OXLEAF_ADMIN_POLL_INTERVAL_MS",
            "fast",
            "an integer from 250 to 600000",
        ),
        (
            "OXLEAF_ADMIN_POLL_INTERVAL_MS",
            "100",
            "an integer from 250 to 600000",
        ),
        ("OXLEAF_MCP_RATE_LIMIT", "-1", "an integer of 0 or more"),
    ];
    for (name, value, reason) in cases {
        let failure = harness_mini::builder()
            .env(name, value)
            .try_build()
            .await
            .err()
            .unwrap_or_else(|| panic!("{name}={value} boots"));

        // The framework's environment error (boot check 1): one line names the variable with
        // the reason, and no later check ran.
        let line = failure
            .message
            .lines()
            .find(|line| line.contains(name))
            .unwrap_or_else(|| panic!("{name}={value}: {}", failure.message));
        assert!(line.contains(reason), "{name}={value}: {}", failure.message);
        assert!(failure.site_errors.is_empty(), "{:?}", failure.site_errors);
        assert!(
            failure.schema_errors.is_empty(),
            "{:?}",
            failure.schema_errors
        );
    }
}

#[laravel::test]
async fn ac_hosting_05_an_empty_value_counts_as_unset() {
    let app = harness_mini::builder()
        .env("OXLEAF_ADMIN_POLL_INTERVAL_MS", "")
        .try_build()
        .await
        .unwrap_or_else(|failure| panic!("the boot fails: {}", failure.message));

    assert_eq!(app.config().poll_interval_ms, 15_000);
}

#[test]
fn ac_hosting_06_unknown_variables_are_the_oxleaf_names_no_catalogue_entry_or_site_claims() {
    let names = [
        "OXLEAF_ADMIN_URL",
        "OXLEAF_SITE_LAB_EN_URL",
        "OXLEAF_SITE_MARS_URL",
        "OXLEAF_ADMIN_POLL_MS",
        "APP_URL",
    ];

    let unknown = unknown_variables(names.map(String::from).into_iter(), &["lab-en", "lab-nl"]);

    assert_eq!(unknown, ["OXLEAF_ADMIN_POLL_MS", "OXLEAF_SITE_MARS_URL"]);
}

#[laravel::test]
async fn an_app_of_the_kit_polls_every_second_and_parses_the_variables_it_is_given() {
    let defaults = harness_mini::builder().build().await.config();
    assert_eq!(defaults.poll_interval_ms, 1000);
    assert_eq!(defaults.admin_origin(), "http://localhost:8000");

    let app = harness_mini::builder()
        .env("OXLEAF_ADMIN_POLL_INTERVAL_MS", "600000")
        .env("OXLEAF_MCP_TIMEOUT_MS", "1")
        .env("OXLEAF_MCP_RATE_LIMIT", "0")
        .env(
            "OXLEAF_MCP_ALLOWED_ORIGINS",
            "https://Tools.Example.test/, http://localhost:5173",
        )
        .env("OXLEAF_ADMIN_URL", "https://admin.lab.test")
        .env("OXLEAF_ASSETS_LOCAL_ROOT", "/srv/oxleaf/assets")
        .build()
        .await;
    let config = app.config();

    assert_eq!(config.poll_interval_ms, 600_000);
    assert_eq!(config.mcp_timeout_ms, 1);
    assert_eq!(config.mcp_rate_limit, 0);
    assert_eq!(
        config.mcp_allowed_origins,
        ["https://tools.example.test", "http://localhost:5173"]
    );
    assert_eq!(config.admin_origin(), "https://admin.lab.test");
    assert_eq!(config.assets_local_root(), Path::new("/srv/oxleaf/assets"));
}

#[laravel::test]
async fn every_refused_value_is_one_line_of_the_environment_error() {
    let failure = harness_mini::builder()
        .env("OXLEAF_MCP_TIMEOUT_MS", "0")
        .env(
            "OXLEAF_MCP_ALLOWED_ORIGINS",
            "https://ok.test,ftp://files.test",
        )
        .env("OXLEAF_TOKEN", "oxa_not-a-token")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    let lines: Vec<&str> = failure.message.lines().collect();
    assert_eq!(
        lines,
        [
            "the environment is invalid:",
            "  - `OXLEAF_MCP_TIMEOUT_MS` is set to `0`, which is invalid: it isn't a positive integer",
            "  - `OXLEAF_MCP_ALLOWED_ORIGINS` is set to `https://ok.test,ftp://files.test`, which is \
             invalid: `ftp://files.test` isn't an origin: its scheme is not http or https",
        ],
        "{}",
        failure.message
    );
    // The token is never validated, so its value never reaches the message.
    assert!(!failure.message.contains("oxa_"), "{}", failure.message);
}

#[laravel::test]
async fn test_mode_is_on_in_an_app_of_the_kit_and_off_unless_the_variable_is_1() {
    let on = harness_mini::builder().build().await;
    let off = TestApp::builder()
        .configure(harness_mini::configure)
        .env("OXLEAF_TEST_MODE", "true")
        .build()
        .await;

    let path = "/__oxleaf/test/actions";
    assert_eq!(on.request("GET", path).send().await.status, 200);
    assert_eq!(off.request("GET", path).send().await.status, 404);
}

#[test]
fn the_catalogue_has_the_variables_of_section_8_1_with_their_defaults_and_scopes() {
    let rows: Vec<(&str, Option<&str>, EnvScope)> = ENVIRONMENT
        .iter()
        .map(|variable| (variable.name, variable.default, variable.scope))
        .collect();

    assert_eq!(
        rows,
        [
            ("OXLEAF_SITE_<HANDLE>_URL", None, EnvScope::App),
            ("OXLEAF_ADMIN_URL", None, EnvScope::App),
            (
                "OXLEAF_ASSETS_LOCAL_ROOT",
                Some("storage/app/oxleaf-assets"),
                EnvScope::App
            ),
            (
                "OXLEAF_ADMIN_POLL_INTERVAL_MS",
                Some("15000"),
                EnvScope::App
            ),
            ("OXLEAF_MCP_TIMEOUT_MS", Some("30000"), EnvScope::App),
            ("OXLEAF_MCP_RATE_LIMIT", Some("600"), EnvScope::App),
            ("OXLEAF_MCP_ALLOWED_ORIGINS", Some(""), EnvScope::App),
            ("OXLEAF_TOKEN", None, EnvScope::App),
            ("OXLEAF_TEST_MODE", None, EnvScope::Testing),
            (
                "OXLEAF_TEST_NOW",
                Some("2026-12-01T12:00:00Z"),
                EnvScope::Testing
            ),
            ("OXLEAF_FIXTURE", None, EnvScope::Testing),
        ]
    );
    assert!(
        ENVIRONMENT
            .iter()
            .all(|variable| !variable.owner.is_empty())
    );
}

#[test]
fn the_variable_of_a_site_that_is_not_registered_and_the_kits_own_are_unknown() {
    let unknown = unknown_variables(
        [
            "OXLEAF_SITE_LAB_NL_URL",
            "OXLEAF_TEST_DB",
            "OXLEAF_TOKEN",
            "OXLEAF_SITE_LAB_EN_URL",
            "OXLEAF_MCP_RATE_LIMIT",
        ]
        .map(String::from)
        .into_iter(),
        &["lab-en"],
    );

    assert_eq!(unknown, ["OXLEAF_SITE_LAB_NL_URL", "OXLEAF_TEST_DB"]);
}

#[laravel::test]
async fn ac_hosting_09_a_site_host_comes_from_the_environment() {
    let app = TestApp::builder()
        .fixture(Fixture::Ux)
        .env("OXLEAF_SITE_DEMO_EN_URL", "https://www.example.test")
        .env("OXLEAF_SITE_DEMO_NL_URL", "https://www.example.test")
        .env("APP_ENV", "production")
        .build()
        .await;

    let response = app
        .request("GET", "/about")
        .host("www.example.test")
        .send()
        .await;

    assert_eq!(response.status, 200, "{}", response.text());
    let url = response.json()["site"]["url"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_default();
    assert!(url.starts_with("https://www.example.test"), "{url}");
}

#[laravel::test]
async fn ac_hosting_21_schedule_list_lists_one_oxleaf_task_per_job_of_the_runner() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app.command(&["schedule:list", "--json"]).await;

    assert_eq!(output.exit_code, 0, "{}{}", output.stdout, output.stderr);
    let listing = output
        .stdout
        .lines()
        .find(|line| line.starts_with('['))
        .unwrap_or_else(|| panic!("no JSON listing: {}", output.stdout));
    let tasks: Vec<Value> = serde_json::from_str(listing).expect("the listing is JSON");
    let oxleaf: Vec<&Value> = tasks
        .iter()
        .filter(|task| {
            task["description"]
                .as_str()
                .is_some_and(|name| name.starts_with("oxleaf:"))
        })
        .collect();
    let mut listed: Vec<&str> = oxleaf
        .iter()
        .filter_map(|task| task["description"].as_str())
        .collect();
    listed.sort_unstable();
    let mut expected: Vec<String> = app
        .resolve::<SchedulerRunner>()
        .job_names()
        .into_iter()
        .map(|job| format!("oxleaf:{job}"))
        .collect();
    expected.sort_unstable();

    assert!(!expected.is_empty(), "the runner has no job");
    assert_eq!(listed, expected, "{listing}");
    for task in oxleaf {
        assert_eq!(task["on_one_server"], true, "{task}");
    }
}

/// The tasks of `schedule:list --json` whose description starts with `oxleaf:`.
async fn oxleaf_tasks(app: &TestApp) -> Vec<Value> {
    let output = app.command(&["schedule:list", "--json"]).await;
    assert_eq!(output.exit_code, 0, "{}{}", output.stdout, output.stderr);
    let listing = output
        .stdout
        .lines()
        .find(|line| line.starts_with('['))
        .unwrap_or_else(|| panic!("no JSON listing: {}", output.stdout));
    let tasks: Vec<Value> = serde_json::from_str(listing).expect("the listing is JSON");
    tasks
        .into_iter()
        .filter(|task| {
            task["description"]
                .as_str()
                .is_some_and(|name| name.starts_with("oxleaf:"))
        })
        .collect()
}

#[laravel::test]
async fn ac_hosting_26_every_oxleaf_task_runs_at_minutes_0_to_2_of_every_hour() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let tasks = oxleaf_tasks(&app).await;

    assert!(!tasks.is_empty(), "no oxleaf: task");
    for task in &tasks {
        assert_eq!(task["expression"], "0-2 * * * *", "{task}");
    }
}

/// An empty directory of the test's own under `target/harness/tmp`, removed when the value is
/// dropped.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/harness/tmp")
            .join(format!("{name}_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&directory).expect("a scratch directory");
        Scratch(directory)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An 8 × 8 PNG.
fn small_png() -> Vec<u8> {
    use image::ImageEncoder as _;
    let pixels: Vec<u8> = (0..8 * 8 * 3)
        .map(|n| u8::try_from(n % 251).expect("a byte"))
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&pixels, 8, 8, image::ExtendedColorType::Rgb8)
        .expect("an 8 × 8 PNG");
    png
}

#[laravel::test]
async fn ac_hosting_07_the_default_disk_stores_at_the_variable_s_directory_and_serves_the_file() {
    use oxleaf::asset::{ImportAsset, ImportDerivatives, import};

    let directory = Scratch::new("hosting_07");
    let app = harness_mini::builder()
        .env(
            "OXLEAF_ASSETS_LOCAL_ROOT",
            directory.0.to_str().expect("a UTF-8 path"),
        )
        .build()
        .await;
    let png = small_png();
    let id = oxleaf::id::AssetId::new();

    let storage = app.storage();
    app.scope(async || {
        let mut tx = storage.begin().await.expect("a transaction");
        import(
            &mut tx,
            ImportAsset {
                id,
                filename: "logo.png".to_owned(),
                folder: String::new(),
                bytes: png.clone().into(),
                meta: std::collections::BTreeMap::new(),
                credit: String::new(),
                focal_point: None,
                uploaded_by: oxleaf::action::Actor::System,
                created_at: oxleaf::testing::FIXTURE_NOW.parse().expect("a time"),
                derivatives: ImportDerivatives::All,
                trashed: None,
            },
        )
        .await
        .expect("imported");
        tx.commit().await.expect("committed");
    })
    .await;
    let stored = std::fs::read(directory.0.join(format!("assets/{id}/logo.png")));
    let asset = app
        .as_user("uma")
        .read_json("asset_get", serde_json::json!({ "asset": id }))
        .await
        .expect("asset_get as uma");
    let url = asset["url"].as_str().expect("a url").to_owned();
    let path = url::Url::parse(&url)
        .expect("an absolute URL")
        .path()
        .to_owned();
    let response = app.request("GET", &path).send().await;

    assert_eq!(stored.ok().as_deref(), Some(png.as_slice()));
    assert!(path.starts_with("/storage/oxleaf-assets/"), "{url}");
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.body, png);
}

#[laravel::test]
async fn ac_hosting_08_an_own_filesystems_section_without_the_disk_stops_the_boot() {
    let failure = harness_mini::builder()
        .without_asset_disk()
        .try_build()
        .await
        .map(|_| panic!("the app booted"))
        .unwrap_or_else(|failure| failure);

    assert!(
        failure
            .message
            .contains("storage disk \"oxleaf-assets\" is not configured"),
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn ac_hosting_22_a_local_disk_that_is_private_or_has_no_mount_has_no_public_url() {
    use laravel::config::filesystems::LocalDisk;

    let directory = Scratch::new("hosting_22");
    let disks = [
        LocalDisk::new(&directory.0).mount("/files"),
        LocalDisk::new(&directory.0).public(),
    ];
    for disk in disks {
        let failure = harness_mini::builder()
            .asset_disk(disk)
            .try_build()
            .await
            .map(|_| panic!("the app booted"))
            .unwrap_or_else(|failure| failure);

        assert!(
            failure
                .message
                .contains("storage disk \"oxleaf-assets\" has no public URL"),
            "{}",
            failure.message
        );
    }
}

#[laravel::test]
async fn ac_hosting_23_production_on_the_local_default_without_its_variable_warns_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let warning = "oxleaf: storage disk \"oxleaf-assets\" is the local default at";
    let run = |root: Option<&str>| {
        let mut command = app
            .bin("starter")
            .args(&["schedule:list"])
            .env("APP_ENV", "production")
            .env("LOG_CHANNEL", "stdout");
        if let Some(root) = root {
            command = command.env("OXLEAF_ASSETS_LOCAL_ROOT", root);
        }
        command.run()
    };

    let unset = run(Some("")).await;
    let set = run(None).await;

    assert_eq!(unset.exit_code, 0, "{unset:?}");
    assert_eq!(set.exit_code, 0, "{set:?}");
    let count = |stdout: &str| stdout.lines().filter(|line| line.contains(warning)).count();
    assert_eq!(count(&unset.stdout), 1, "{}", unset.stdout);
    assert_eq!(count(&set.stdout), 0, "{}", set.stdout);
}

#[laravel::test]
async fn ac_hosting_24_production_on_the_memory_cache_store_warns_once() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let warning = "oxleaf: the default cache store uses the memory driver";
    let run = |store: &str| {
        app.bin("starter")
            .args(&["schedule:list"])
            .env("APP_ENV", "production")
            .env("LOG_CHANNEL", "stdout")
            .env("CACHE_STORE", store)
            .run()
    };

    let memory = run("memory").await;
    // The tables of the database store come with the starter kit's own migrations, which the
    // kit's databases leave out; the deploy's first command runs them.
    let migrated = app.bin("starter").args(&["migrate", "--force"]).run().await;
    let database = run("database").await;

    assert_eq!(migrated.exit_code, 0, "{migrated:?}");
    assert_eq!(memory.exit_code, 0, "{memory:?}");
    assert_eq!(database.exit_code, 0, "{database:?}");
    let count = |stdout: &str| stdout.lines().filter(|line| line.contains(warning)).count();
    assert_eq!(count(&memory.stdout), 1, "{}", memory.stdout);
    assert_eq!(count(&database.stdout), 0, "{}", database.stdout);
}

#[laravel::test]
async fn ac_hosting_14_schedule_run_publishes_spring_and_schedule_list_names_the_task() {
    let app = TestApp::fixture(Fixture::Ux).await;
    app.clock().set(at("2026-12-08T09:00:01Z"));

    let run = app.command(&["schedule:run"]).await;
    app.run_queue().await;
    let list = app.command(&["schedule:list"]).await;

    assert_eq!(run.exit_code, 0, "{run:?}");
    let spring = get(&app, "leaf.spring", "demo-en").await;
    assert_eq!(spring["status"], "published", "{spring:#}");
    let published: Vec<_> = app
        .write_log()
        .into_iter()
        .filter(|entry| entry.action == "PublishScheduled")
        .collect();
    assert_eq!(published.len(), 1, "{published:#?}");
    assert_eq!(published[0].source, Source::Scheduler, "{published:#?}");
    assert_eq!(list.exit_code, 0, "{list:?}");
    assert!(
        list.stdout.contains("oxleaf:schedule.run_due"),
        "{}",
        list.stdout
    );
}

/// The number of entries of the audit log.
async fn audit_total(app: &TestApp) -> u64 {
    app.resolve::<AuditLog>()
        .list(AuditList::default())
        .await
        .expect("a page")
        .total
}

/// Asserts that `stdout` has lines matching `expected`, in this order, with any lines between
/// them.
#[track_caller]
fn assert_lines_in_order(stdout: &str, expected: &[&dyn Fn(&str) -> bool]) {
    let mut lines = stdout.lines();
    for (n, matches) in expected.iter().enumerate() {
        assert!(
            lines.by_ref().any(matches),
            "expected line {n} is missing or out of order: {stdout}"
        );
    }
}

#[laravel::test]
async fn ac_hosting_10_deploy_runs_the_three_steps_in_order_and_completes() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app.bin("starter").args(&["oxleaf:deploy"]).run().await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_lines_in_order(
        &output.stdout,
        &[
            &|line| line == "==> oxleaf:content:migrate",
            &|line| line == "Nothing to migrate.",
            &|line| line == "==> oxleaf:index:rebuild",
            &|line| line == "indexes are current",
            &|line| line == "==> oxleaf:assets:transforms",
            &|line| line.starts_with("planned: "),
            &|line| line == "Deploy steps complete.",
        ],
    );
    assert_eq!(
        output.stdout.lines().last(),
        Some("Deploy steps complete."),
        "{output:?}"
    );
    assert_eq!(audit_total(&app).await, 10);
}

#[laravel::test]
async fn ac_hosting_11_a_second_deploy_changes_no_storage_statistic() {
    let app = TestApp::fixture(Fixture::Ux).await;
    // On Postgres `database_bytes` is the size of the database's files, which autovacuum may grow
    // by a page between the two reads; every count and payload size must stay exactly the same.
    let stats = async || {
        let output = app
            .bin("starter")
            .args(&["oxleaf:storage:stats"])
            .run()
            .await;
        assert_eq!(output.exit_code, 0, "{output:?}");
        let mut stats =
            serde_json::from_str::<Value>(output.stdout.trim_end()).expect("one JSON object");
        if app.db() == Db::Postgres {
            stats
                .as_object_mut()
                .expect("an object")
                .remove("database_bytes")
                .expect("database_bytes");
        }
        stats
    };

    let before = stats().await;
    let first = app.bin("starter").args(&["oxleaf:deploy"]).run().await;
    let second = app.bin("starter").args(&["oxleaf:deploy"]).run().await;
    let after = stats().await;

    assert_eq!(first.exit_code, 0, "{first:?}");
    assert_eq!(second.exit_code, 0, "{second:?}");
    assert_eq!(after, before);
}

/// `CreateLeaf` of a note titled `title` on `lab-en` as `uma`; returns its leaf id.
async fn create_note(app: &TestApp, title: &str) -> String {
    let created = app
        .as_user("uma")
        .dispatch_json(
            "leaf_create",
            json!({ "site": "lab-en", "content_type": "note", "fields": { "title": title } }),
        )
        .await
        .expect("uma creates a note");
    created["leaf"].as_str().expect("a leaf id").to_owned()
}

/// The title of a note's working draft on `lab-en`, as `uma` reads it.
async fn note_title(app: &TestApp, leaf: &str) -> String {
    let detail = app
        .as_user("uma")
        .read_json("leaf_get", json!({ "leaf": leaf, "site": "lab-en" }))
        .await
        .expect("uma reads the note");
    detail["fields"]["title"]
        .as_str()
        .expect("a title")
        .to_owned()
}

#[laravel::test]
async fn ac_hosting_12_check_reports_the_pending_migration_and_deploy_runs_it() {
    let app = deploy_lab::builder().build().await;
    let note = create_note(&app, "Hello").await;

    let first = app.command(&["oxleaf:deploy", "--check"]).await;
    let title_after_check = note_title(&app, &note).await;
    let second = app.command(&["oxleaf:deploy"]).await;
    let title_after_deploy = note_title(&app, &note).await;
    let third = app.command(&["oxleaf:deploy", "--check"]).await;

    assert_eq!(first.exit_code, 10, "{first:?}");
    assert!(
        first
            .stdout
            .lines()
            .any(|line| line == "pending content migrations: 1"),
        "{first:?}"
    );
    assert_eq!(title_after_check, "Hello");
    assert_eq!(second.exit_code, 0, "{second:?}");
    assert!(
        title_after_deploy.starts_with(deploy_lab::PREFIX),
        "{title_after_deploy}"
    );
    assert_eq!(third.exit_code, 0, "{third:?}");
    assert_eq!(
        third.stdout, "pending content migrations: 0\nstale indexes: no\n",
        "{third:?}"
    );
}

#[laravel::test]
async fn ac_hosting_13_deploy_stops_at_the_failing_step_with_its_exit_code() {
    let app = deploy_lab::builder_fail().build().await;
    create_note(&app, "Hello").await;
    let same = deploy_lab::builder_fail().build().await;
    create_note(&same, "Hello").await;

    let deploy = app.command(&["oxleaf:deploy"]).await;
    let alone = same.command(&["oxleaf:content:migrate"]).await;

    assert_ne!(alone.exit_code, 0, "{alone:?}");
    assert_eq!(deploy.exit_code, alone.exit_code, "{deploy:?}");
    let lines: Vec<&str> = deploy.stdout.lines().collect();
    assert!(lines.contains(&"==> oxleaf:content:migrate"), "{deploy:?}");
    assert!(!lines.contains(&"==> oxleaf:index:rebuild"), "{deploy:?}");
    assert!(!lines.contains(&"Deploy steps complete."), "{deploy:?}");
}
