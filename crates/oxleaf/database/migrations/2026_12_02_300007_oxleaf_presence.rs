//! `oxleaf_presence`, built with the framework's schema builder: who has which leaf open. One row
//! per user and leaf, keyed by both: the site of the user's latest poll, `beat`, which grows by 1
//! with every poll of the user for the leaf, `last_seen_at`, the app clock's time of that poll,
//! and `observed`, what the user last saw of the others (`{ "<user id>": { "beat", "misses" } }`).
//! No time column has a default: the poll passes the app clock's time.
//!
//! The leaf has no foreign key: a presence row is information only, and the job `auth.prune`
//! removes it an hour after the last poll.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut presence = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_presence", |table| {
            table.uuid("user_id").references("oxleaf_users");
            table.uuid("leaf_id");
            presence.text(table, "site");
            table.big_integer("beat");
            presence.time(table, "last_seen_at");
            table.jsonb("observed");

            table.primary(["user_id", "leaf_id"]);
            table.index("leaf_id").name("oxleaf_presence_leaf");
        })
        .await?;
    presence.timestamptz(tx, "oxleaf_presence").await
}
