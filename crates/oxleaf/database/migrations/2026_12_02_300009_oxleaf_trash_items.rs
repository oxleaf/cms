//! `oxleaf_trash_items`, built with the framework's schema builder: one row per trash item, a leaf
//! with the part of its subtree that went with it, or one asset. `seq` is the insertion order (the
//! logical type `seq`, so the primary key) and `id` the trashed leaf's or asset's identifier, which
//! is unique. The five `actor_*` columns are who moved the item to the trash, as the audit log
//! stores an `ActorRef`. No time column has a default: the action passes the app clock's time.
//!
//! The leaf and the asset have no foreign key: a purge removes the item in the same transaction.

use laravel::db::Transaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let mut items = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_trash_items", |table| {
            table.big_increments("seq");
            table.uuid("id");
            items.text(table, "kind");
            items.text(table, "site_group").nullable();
            items.text(table, "content_type").nullable();
            table.uuid("parent_id").nullable();
            items.text(table, "label");
            table.jsonb("titles");
            items.text(table, "search_text");
            table.integer("child_count");
            items.time(table, "trashed_at");
            items.time(table, "purge_at");
            items.text(table, "actor_kind");
            table.uuid("actor_user_id").nullable();
            table.uuid("actor_token_id").nullable();
            items.text(table, "actor_name").nullable();
            items.text(table, "actor_token_name").nullable();

            table.unique("id").name("oxleaf_trash_items_id");
            table
                .index("purge_at")
                .name("oxleaf_trash_items_purge_at");
            table
                .index("trashed_at")
                .name("oxleaf_trash_items_trashed_at");
        })
        .await?;
    items.timestamptz(tx, "oxleaf_trash_items").await
}
