//! `gate_reports`, the table of the test extension `Gate`.

use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("gate_reports", |table| {
            table.uuid("id").primary();
            table.text("title");
        })
        .await
}
