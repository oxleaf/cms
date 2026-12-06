//! `oxleaf_localizations` (docs/spec/storage.md 3.3), built with the framework's schema builder in
//! the logical types of 2.2 (3.10). A row with `state = 'absent'` is a placeholder. The path rule
//! is a partial unique index, which the builder has no form for.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut localizations = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_localizations", |table| {
            table.uuid("leaf_id").references("oxleaf_leaves");
            localizations.text(table, "site");
            localizations.text(table, "site_group");
            localizations.text(table, "content_type");
            localizations.text(table, "state");
            table.boolean("reachable");
            table.boolean("trashed");
            localizations.text(table, "slug").nullable();
            localizations.text(table, "path").nullable();
            localizations.text(table, "status");
            table.big_integer("version");
            localizations.text(table, "title");
            localizations.text(table, "title_key");
            localizations.text(table, "title_site");
            localizations.text(table, "live_title").nullable();
            localizations.text(table, "live_title_key").nullable();
            localizations.text(table, "draft_hash").nullable();
            localizations.text(table, "live_hash").nullable();
            localizations.text(table, "scheduled_hash").nullable();
            localizations.text(table, "draft_derived").nullable();
            localizations.text(table, "live_derived").nullable();
            localizations.time(table, "draft_updated_at").nullable();
            localizations.text(table, "draft_actor_kind").nullable();
            table.uuid("draft_actor_id").nullable();
            table.uuid("draft_actor_user_id").nullable();
            localizations.text(table, "draft_actor_name").nullable();
            localizations.text(table, "draft_actor_token_name").nullable();
            localizations.time(table, "published_at").nullable();
            table.integer("last_revision");
            localizations.time(table, "created_at").nullable();

            table.primary(["leaf_id", "site"]);
            table
                .index(["site", "content_type", "title_key"])
                .name("oxleaf_localizations_title");
            table
                .index(["site", "status"])
                .name("oxleaf_localizations_status");
            table
                .index(["site", "draft_updated_at"])
                .name("oxleaf_localizations_updated");
        })
        .await?;
    localizations
        .timestamptz(tx, "oxleaf_localizations")
        .await?;
    tx.query(
        "CREATE UNIQUE INDEX oxleaf_localizations_path ON oxleaf_localizations (site, path) \
         WHERE NOT trashed",
    )
    .statement()
    .await?;
    Ok(())
}
