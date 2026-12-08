//! `oxleaf_redirects`, built with the framework's schema builder: one row per redirect of a site.
//! `from_path` is the normalized path within the site, unique per site. Exactly one of
//! `target_leaf_id` and `target_url` is set. The leaf has no foreign key: purging a leaf removes
//! the redirects that target it in the same transaction. `status_code` is 301 or 302, `origin`
//! `automatic` or `manual`. No time column has a default: the module passes the app clock's time.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut redirects = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_redirects", |table| {
            table.uuid("id").primary();
            redirects.text(table, "site");
            redirects.text(table, "from_path");
            table.uuid("target_leaf_id").nullable();
            redirects.text(table, "target_url").nullable();
            table.integer("status_code");
            redirects.text(table, "origin");
            redirects.time(table, "created_at");
            redirects.time(table, "updated_at");

            table
                .unique(["site", "from_path"])
                .name("oxleaf_redirects_site_from");
            table
                .index("target_leaf_id")
                .name("oxleaf_redirects_target_leaf");
        })
        .await?;
    redirects.timestamptz(tx, "oxleaf_redirects").await
}
