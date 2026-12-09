//! `kit_stamps`, the table of the test extension `Kit`.

use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("kit_stamps", |table| {
            table.uuid("id").primary();
            table.text("label");
            table.boolean("refunded").default(false);
            table.timestamp("created_at");
        })
        .await
}
