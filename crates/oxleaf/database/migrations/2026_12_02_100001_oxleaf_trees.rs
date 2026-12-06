//! `oxleaf_trees` and `oxleaf_leaves` (docs/spec/storage.md 3.1, 3.2), built with the framework's
//! schema builder in the logical types of 2.2 (3.10).
//!
//! `seq` is the primary key of `oxleaf_leaves` and the logical key `id` is unique. The
//! self-reference `parent_id` is added once that unique key exists, because Postgres refuses a
//! foreign key to a column without one. The root rule is a partial unique index, which the
//! builder has no form for.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let trees = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_trees", |table| {
            trees.text(table, "site_group").primary();
            table.big_integer("tree_version");
        })
        .await?;
    trees.timestamptz(tx, "oxleaf_trees").await?;

    let mut leaves = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_leaves", |table| {
            table.uuid("id");
            table.big_increments("seq");
            leaves.text(table, "site_group");
            leaves.text(table, "area");
            leaves.text(table, "content_type");
            table.uuid("parent_id").nullable();
            table.integer("position");
            leaves.text(table, "lineage");
            table.integer("depth");
            table.uuid("trashed_in").nullable();
            leaves.time(table, "created_at");
            leaves.time(table, "updated_at");

            table.unique("id").name("oxleaf_leaves_id");
            table
                .index(["site_group", "area", "parent_id", "position"])
                .name("oxleaf_leaves_children");
            table.index("lineage").name("oxleaf_leaves_lineage");
            table
                .index(["site_group", "content_type"])
                .name("oxleaf_leaves_content_type");
            table.index("trashed_in").name("oxleaf_leaves_trashed_in");
        })
        .await?;
    leaves.timestamptz(tx, "oxleaf_leaves").await?;
    tx.schema()
        .alter("oxleaf_leaves", |table| {
            table.foreign("parent_id").references("oxleaf_leaves", "id");
        })
        .await?;
    tx.query(
        "CREATE UNIQUE INDEX oxleaf_leaves_root ON oxleaf_leaves (site_group) \
         WHERE parent_id IS NULL AND area = 'site' AND trashed_in IS NULL",
    )
    .statement()
    .await?;
    Ok(())
}
