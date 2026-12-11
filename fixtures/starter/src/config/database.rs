//! The database: the framework's section from the environment, with a short idle timeout.

use laravel::config::database::Database;
use laravel::config::{self, Env};
use laravel::time::ToSpan as _;

/// `DB_CONNECTION`, `DATABASE_URL` and the other database variables, as the framework reads them,
/// with one change: the default connection closes a pooled connection after 30 seconds without
/// use instead of the framework's 10 minutes.
///
/// A serverless database that sleeps while no connection is open, such as Laravel Cloud's
/// Postgres with scale to zero, can then sleep about a minute and a half after the last request.
/// An editor at work keeps one connection, because the admin checks who else is editing every 15
/// seconds. On a host that never sleeps the shorter timeout costs a reconnect after a quiet
/// minute.
#[config::section]
fn database(env: &Env) -> Database {
    let mut database = Database::from_env(env);
    let default = database.default.clone();
    if let Some(connection) = database.connections.remove(&default) {
        database.add_connection(default, connection.idle_timeout(30.seconds()));
    }
    database
}
