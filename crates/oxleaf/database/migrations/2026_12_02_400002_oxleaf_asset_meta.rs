//! `oxleaf_asset_meta`, built with the framework's schema builder: the alt text and the title of an
//! asset on one site, keyed by both. A row exists only while one of the two is not empty; a row for
//! a site the code no longer defines is kept and ignored.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let meta = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_asset_meta", |table| {
            table.uuid("asset_id").references("oxleaf_assets");
            meta.text(table, "site");
            meta.text(table, "alt");
            meta.text(table, "title");

            table.primary(["asset_id", "site"]);
        })
        .await?;
    Ok(())
}
