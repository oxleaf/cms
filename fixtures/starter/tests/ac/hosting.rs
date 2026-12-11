//! HOSTING: what the starter kit sets for a host that sleeps between requests.

use laravel::Application;
use laravel::config::database::Database;
use laravel::time::ToSpan as _;

#[laravel::test]
async fn ac_hosting_27_the_default_connection_closes_an_idle_connection_after_30_seconds(
    app: Application,
) {
    let database = app.config().section::<Database>();

    let default = database
        .connections
        .get(&database.default)
        .unwrap_or_else(|| panic!("no default connection {:?}", database.default));
    assert_eq!(default.idle_timeout, Some(30.seconds().into()));
}
