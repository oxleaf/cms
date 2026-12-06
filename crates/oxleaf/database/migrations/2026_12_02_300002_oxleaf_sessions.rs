//! `oxleaf_sessions` and `oxleaf_throttles` (docs/spec/editorial-access.md 11.1, 11.3, 11.4),
//! built with the framework's schema builder in the logical types of docs/spec/storage.md 2.2
//! (3.10). A session's secret is stored only as its hash; a throttle row is keyed by its text, for
//! example `sign_in:ada@oxleaf.test`.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut sessions = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_sessions", |table| {
            table.uuid("id").primary();
            table.uuid("user_id").references("oxleaf_users");
            sessions.text(table, "secret_hash");
            sessions.time(table, "created_at");
            sessions.time(table, "last_active_at");

            table
                .unique("secret_hash")
                .name("oxleaf_sessions_secret_hash");
            table.index("user_id").name("oxleaf_sessions_user");
        })
        .await?;
    sessions.timestamptz(tx, "oxleaf_sessions").await?;

    let mut throttles = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_throttles", |table| {
            throttles.text(table, "key").primary();
            throttles.time(table, "window_started_at");
            table.integer("count");
        })
        .await?;
    throttles.timestamptz(tx, "oxleaf_throttles").await
}
