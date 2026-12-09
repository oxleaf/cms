//! HARN: the test kit on the UX fixture the starter kit serves.
//!
//! The check names the audit table, which no Rust source of the `oxleaf` crate outside its audit
//! module and its migrations may name, so it lives here.

use crate::support::ux;

#[laravel::test]
async fn ac_harn_43_the_database_of_the_ux_fixture_holds_its_ten_audit_entries() {
    let app = ux().await;

    let count = app.database().count("oxleaf_audit_log").await;

    assert_eq!(count, 10);
}
