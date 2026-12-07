//! `oxleaf_content_migrations`, built with the framework's schema builder: one row per applied
//! content migration, keyed by its ID, with the time it was applied and the number of documents
//! and revisions whose JSON it changed. `applied_at` has no default: the runner passes the app
//! clock's time.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut migrations = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_content_migrations", |table| {
            migrations.text(table, "id").primary();
            migrations.time(table, "applied_at");
            table.big_integer("documents_changed");
            table.big_integer("revisions_changed");
        })
        .await?;
    migrations
        .timestamptz(tx, "oxleaf_content_migrations")
        .await
}
