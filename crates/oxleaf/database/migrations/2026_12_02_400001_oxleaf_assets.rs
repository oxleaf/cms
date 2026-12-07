//! `oxleaf_assets`, built with the framework's schema builder: one row per asset, in the library or
//! in the trash. `folder_key` is the folder path in ASCII lowercase; `storage_name` is the last key
//! segment of the original, fixed at upload; `uploaded_by_*` and `updated_by_*` are the actor kind
//! and the user or token identifier. No time column has a default: the module passes the app
//! clock's time.
//!
//! The filename is unique per folder among the assets that are not in the trash: a partial unique
//! index, which the builder has no form for, so it is one statement both databases run.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut assets = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_assets", |table| {
            table.uuid("id").primary();
            assets.text(table, "filename");
            assets.text(table, "folder");
            assets.text(table, "folder_key");
            assets.text(table, "file_type");
            assets.text(table, "media_type");
            assets.text(table, "kind");
            table.big_integer("size");
            table.integer("width").nullable();
            table.integer("height").nullable();
            table.boolean("transformable");
            assets.text(table, "source_class").nullable();
            table.boolean("has_alpha").nullable();
            table.integer("focal_x").nullable();
            table.integer("focal_y").nullable();
            assets.text(table, "credit");
            assets.text(table, "storage_name");
            assets.text(table, "checksum");
            assets.text(table, "uploaded_by_kind");
            table.uuid("uploaded_by_id").nullable();
            assets.text(table, "updated_by_kind");
            table.uuid("updated_by_id").nullable();
            table.big_integer("version");
            assets.time(table, "created_at");
            assets.time(table, "updated_at");
            assets.time(table, "trashed_at").nullable();
            assets.text(table, "trash_token").nullable();
            table.boolean("objects_in_trash");

            table.index("created_at").name("oxleaf_assets_created_at");
            table.index("kind").name("oxleaf_assets_kind");
        })
        .await?;
    assets.timestamptz(tx, "oxleaf_assets").await?;
    tx.query(
        "CREATE UNIQUE INDEX oxleaf_assets_folder_filename ON oxleaf_assets (folder_key, filename) \
         WHERE trashed_at IS NULL",
    )
    .statement()
    .await?;
    Ok(())
}
