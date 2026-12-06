//! `oxleaf_ui_state`, built with the framework's schema builder: one row per user, `recent_leaves`
//! a JSON array of `{ leaf, site }`, newest first, at most 5.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let state = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_ui_state", |table| {
            table.uuid("user_id").primary().references("oxleaf_users");
            state.text(table, "last_site").nullable();
            table.boolean("sidebar_collapsed");
            table.jsonb("recent_leaves");
        })
        .await?;
    state.timestamptz(tx, "oxleaf_ui_state").await
}
