//! HOSTING: the environment variables and their parsing (docs/spec/starter-hosting.md 8).
//!
//! The tests whose names start with `ac_` are the checks of their ACs. AC-HOSTING-01 (the
//! literals of `crates/oxleaf/src` against the catalogue) is a static check of a later slice.

use std::path::Path;

use oxleaf::install::{AssetsDisk, ENVIRONMENT, EnvScope, OxleafConfig, unknown_variables};
use oxleaf::testing::TestApp;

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
    assert_eq!(config.admin_origin, "http://admin.lab.test:8080");
    assert_eq!(config.assets_disk, AssetsDisk::Local);
}

#[laravel::test]
async fn ac_hosting_04_a_value_outside_what_a_variable_accepts_stops_the_boot() {
    let cases = [
        ("OXLEAF_ADMIN_POLL_INTERVAL_MS", "fast"),
        ("OXLEAF_ADMIN_POLL_INTERVAL_MS", "100"),
        ("OXLEAF_MCP_RATE_LIMIT", "-1"),
        ("OXLEAF_ASSETS_DISK", "s3"),
    ];
    for (name, value) in cases {
        let failure = harness_mini::builder()
            .env(name, value)
            .try_build()
            .await
            .err()
            .unwrap_or_else(|| panic!("{name}={value} boots"));

        assert!(
            failure.message.starts_with("oxleaf: "),
            "{name}={value}: {}",
            failure.message
        );
        assert!(
            failure.message.contains(name),
            "{name}={value}: {}",
            failure.message
        );
        // Boot check 1: the first line names the variable, and no later check ran.
        assert!(
            failure.message.starts_with(&format!("oxleaf: {name} ")),
            "{name}={value}: {}",
            failure.message
        );
        assert!(failure.site_errors.is_empty(), "{:?}", failure.site_errors);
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
    assert_eq!(defaults.admin_origin, "http://localhost:8000");
    assert!(defaults.test_mode);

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
    assert_eq!(config.admin_origin, "https://admin.lab.test");
    assert_eq!(config.assets_local_root, Path::new("/srv/oxleaf/assets"));
}

#[laravel::test]
async fn every_refused_value_is_one_line_of_the_boot_error() {
    let failure = harness_mini::builder()
        .env("OXLEAF_MCP_TIMEOUT_MS", "0")
        .env(
            "OXLEAF_MCP_ALLOWED_ORIGINS",
            "https://ok.test,ftp://files.test",
        )
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    let lines: Vec<&str> = failure.message.lines().collect();
    assert_eq!(
        lines,
        [
            "oxleaf: OXLEAF_MCP_TIMEOUT_MS must be a positive integer",
            "oxleaf: OXLEAF_MCP_ALLOWED_ORIGINS must be a comma-separated list of origins: \
             \"ftp://files.test\" is not an origin: its scheme is not http or https",
        ],
        "{}",
        failure.message
    );
}

#[laravel::test]
async fn test_mode_is_off_in_the_configuration_unless_the_variable_is_1() {
    let app = TestApp::builder()
        .configure(harness_mini::configure)
        .env("OXLEAF_TEST_MODE", "true")
        .build()
        .await;

    assert!(!app.config().test_mode);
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
            ("OXLEAF_ASSETS_DISK", Some("local"), EnvScope::App),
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
