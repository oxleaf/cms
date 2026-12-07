//! `oxleaf_asset_folders`, built with the framework's schema builder: one row per folder, its path
//! as entered and its key, the path in ASCII lowercase, which is unique. The identifier is internal
//! and never leaves the module. No time column has a default.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut folders = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_asset_folders", |table| {
            table.uuid("id").primary();
            folders.text(table, "path");
            folders.text(table, "path_key");
            folders.time(table, "created_at");

            table
                .unique("path_key")
                .name("oxleaf_asset_folders_path_key");
        })
        .await?;
    folders.timestamptz(tx, "oxleaf_asset_folders").await
}
