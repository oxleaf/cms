//! `shop_variants`: one row per variant of a leaf. `sku` is unique; `price` is in minor units;
//! `version` counts the saves of the row.

use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("shop_variants", |table| {
            table.uuid("id").primary();
            table.uuid("leaf_id").index();
            table.text("sku").unique();
            table.text("label");
            table.big_integer("price");
            table.boolean("active");
            table.integer("version");
            table.timestamps();
        })
        .await
}
