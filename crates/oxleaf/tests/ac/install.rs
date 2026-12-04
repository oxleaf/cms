//! INSTALL: the service provider and its boot checks (docs/spec/starter-hosting.md 3).
//!
//! The tests whose names start with `ac_` are the checks of their ACs. AC-INSTALL-06 is a static
//! check (`tests/harness/checks/starter.checks.ts`).

use crate::schemas::harness_mini;

// --- ACs ---------------------------------------------------------------------------------------

#[laravel::test]
async fn ac_install_04_check_3_stops_the_boot_before_check_5() {
    let failure = harness_mini::builder()
        .without_guard()
        // An empty value leaves the variable unset (harness.md 4.2).
        .env("OXLEAF_SITE_LAB_EN_URL", "")
        .try_build()
        .await
        .err()
        .expect("the app does not boot");

    assert!(!failure.site_errors.is_empty(), "{}", failure.message);
    assert!(
        failure.site_errors.iter().any(
            |error| error.code == "site.url_missing" && error.site.as_deref() == Some("lab-en")
        ),
        "{:#?}",
        failure.site_errors
    );
    assert!(
        !failure.message.contains("register_guard"),
        "{}",
        failure.message
    );
}
