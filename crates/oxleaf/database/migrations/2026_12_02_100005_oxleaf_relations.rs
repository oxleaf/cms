//! `oxleaf_relations`, the relation index (docs/spec/storage.md 3.7), built with the framework's
//! schema builder in the logical types of 2.2 (3.10). `target_id` is not a foreign key: a target
//! may be in the trash, purged, or in another site group.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let relations = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_relations", |table| {
            table.uuid("source_leaf_id");
            relations.text(table, "site");
            relations.text(table, "variant");
            table.integer("ord");
            relations.text(table, "field_key").nullable();
            relations.text(table, "field_path");
            relations.text(table, "target_kind");
            table.uuid("target_id");

            table.primary(["source_leaf_id", "site", "variant", "ord"]);
            table
                .index(["target_id", "target_kind", "field_key", "site", "variant"])
                .name("oxleaf_relations_target");
        })
        .await?;
    relations.timestamptz(tx, "oxleaf_relations").await
}
