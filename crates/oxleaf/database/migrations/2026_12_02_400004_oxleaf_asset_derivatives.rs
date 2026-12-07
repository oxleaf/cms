//! `oxleaf_asset_derivatives`, built with the framework's schema builder: one row per derivative of
//! an asset, keyed by the asset and the hash of the derivative's spec. `transform` is null for an
//! ad-hoc derivative; `storage_key` is the key after the asset's prefix; `size` is null until the
//! derivative is `ready`. No time column has a default.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut derivatives = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_asset_derivatives", |table| {
            table.uuid("asset_id").references("oxleaf_assets");
            derivatives.text(table, "spec_hash");
            derivatives.text(table, "transform").nullable();
            table.integer("width");
            table.integer("height");
            derivatives.text(table, "format");
            table.boolean("lossless");
            derivatives.text(table, "storage_key");
            table.big_integer("size").nullable();
            derivatives.text(table, "state");
            derivatives.text(table, "error").nullable();
            derivatives.time(table, "created_at");
            derivatives.time(table, "updated_at");

            table.primary(["asset_id", "spec_hash"]);
            table.index("state").name("oxleaf_asset_derivatives_state");
        })
        .await?;
    derivatives
        .timestamptz(tx, "oxleaf_asset_derivatives")
        .await
}
