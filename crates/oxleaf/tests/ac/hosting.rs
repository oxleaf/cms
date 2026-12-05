//! HOSTING: the environment variables and their parsing (docs/spec/starter-hosting.md 8), and
//! the scheduled tasks the provider registers (3.1).
//!
//! The tests whose names start with `ac_` are the checks of their ACs. AC-HOSTING-01 (the
//! literals of `crates/oxleaf/src` against the catalogue) is a static check of a later slice.

use std::path::Path;

use oxleaf::editorial::SchedulerRunner;
use oxleaf::install::{ENVIRONMENT, EnvScope, OxleafConfig, unknown_variables};
use oxleaf::testing::{Fixture, TestApp};
use serde_json::Value;

use crate::schemas::harness_mini;

/// `HarnessMini` with none of the optional variables set: the kit's default poll interval (1000,
/// docs/spec/harness.md 4.2) and its `OXLEAF_ADMIN_URL` are taken away again, since an empty
/// value counts as unset (8.2 rule 3), and `APP_URL` is an origin no default could give.
fn without_optional_variables() -> oxleaf::testing::TestAppBuilder {
    harness_mini::builder()
        .env("OXLEAF_ADMIN_POLL_INTERVAL_MS", "")
        .env("OXLEAF_ADMIN_URL", "")
        .env("APP_URL", "http://admin.lab.test:8080")
}

// --- ACs ---------------------------------------------------------------------------------------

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

// --- The kit and the catalogue -----------------------------------------------------------------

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
    // The token is never validated, so its value never reaches the message (8.1 item 6).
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

// --- The scheduled tasks ----------------------------------------------------------------------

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
        assert_eq!(task["expression"], "* * * * *", "{task}");
        assert_eq!(task["on_one_server"], true, "{task}");
    }
}
