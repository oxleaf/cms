//! `oxleaf_documents` and `oxleaf_revisions` (docs/spec/storage.md 3.4, 3.5), built with the
//! framework's schema builder in the logical types of 2.2 (3.10).

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut documents = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_documents", |table| {
            table.uuid("leaf_id").references("oxleaf_leaves");
            documents.text(table, "site");
            documents.text(table, "variant");
            table.jsonb("body");
            documents.text(table, "hash");
            table.integer("bytes");
            documents.time(table, "written_at");
            table.integer("revision").nullable();

            table.primary(["leaf_id", "site", "variant"]);
        })
        .await?;
    documents.timestamptz(tx, "oxleaf_documents").await?;

    let mut revisions = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_revisions", |table| {
            table.uuid("id").primary();
            table.uuid("leaf_id").references("oxleaf_leaves");
            revisions.text(table, "site");
            table.integer("number");
            revisions.text(table, "event");
            revisions.text(table, "actor_kind");
            table.uuid("actor_id").nullable();
            revisions.text(table, "source");
            revisions.time(table, "created_at");
            table.jsonb("body");
            revisions.text(table, "hash");
            table.integer("bytes");
            revisions.text(table, "title");
            table.jsonb("details").nullable();
            table.uuid("autosave_run").nullable();
            table.uuid("actor_user_id").nullable();
            revisions.text(table, "actor_name").nullable();
            revisions.text(table, "actor_token_name").nullable();

            table
                .unique(["leaf_id", "site", "number"])
                .name("oxleaf_revisions_number");
        })
        .await?;
    revisions.timestamptz(tx, "oxleaf_revisions").await
}
