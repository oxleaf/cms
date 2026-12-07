//! `oxleaf_asset_garbage`, built with the framework's schema builder: the objects of the asset
//! disk that wait to be deleted, each by its full key, which is unique. No time column has a
//! default.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut garbage = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_asset_garbage", |table| {
            table.uuid("id").primary();
            garbage.text(table, "storage_key");
            garbage.time(table, "created_at");

            table
                .unique("storage_key")
                .name("oxleaf_asset_garbage_storage_key");
        })
        .await?;
    garbage.timestamptz(tx, "oxleaf_asset_garbage").await
}
