//! `oxleaf_asset_uploads`, built with the framework's schema builder: the uploads that are not
//! finalized yet. The identifier becomes the asset's on finalize. `actor_*` is who asked for the
//! upload; `expires_at` is when the sweep removes an upload that was never finalized. No time
//! column has a default.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut uploads = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_asset_uploads", |table| {
            table.uuid("id").primary();
            uploads.text(table, "filename");
            uploads.text(table, "folder");
            uploads.text(table, "file_type");
            table.big_integer("size");
            uploads.text(table, "actor_kind");
            table.uuid("actor_id").nullable();
            uploads.time(table, "created_at");
            uploads.time(table, "expires_at");
        })
        .await?;
    uploads.timestamptz(tx, "oxleaf_asset_uploads").await
}
