//! `oxleaf_schedules`, built with the framework's schema builder: one row per localization with a
//! pending scheduled publish, a pending scheduled unpublish, or both. `id` is a big integer the
//! database assigns in insertion order, the tiebreak when two items are due at the same time.
//! `publish_at` and `unpublish_at` are nullable; at least one of them is set while the row exists.
//! `scheduled_at` is when the schedule was last set, and the five `actor_*` columns are who set it,
//! as the audit log stores an `ActorRef`. No time column has a default: the action passes the app
//! clock's time.
//!
//! The leaf has no foreign key: removing a leaf removes its schedules in the same transaction.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut schedules = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_schedules", |table| {
            table.big_increments("id");
            table.uuid("leaf_id");
            schedules.text(table, "site");
            schedules.time(table, "publish_at").nullable();
            schedules.time(table, "unpublish_at").nullable();
            schedules.time(table, "scheduled_at");
            schedules.text(table, "actor_kind");
            table.uuid("actor_user_id").nullable();
            table.uuid("actor_token_id").nullable();
            schedules.text(table, "actor_name").nullable();
            schedules.text(table, "actor_token_name").nullable();

            table
                .unique(["leaf_id", "site"])
                .name("oxleaf_schedules_localization");
            table
                .index("publish_at")
                .name("oxleaf_schedules_publish_at");
            table
                .index("unpublish_at")
                .name("oxleaf_schedules_unpublish_at");
        })
        .await?;
    schedules.timestamptz(tx, "oxleaf_schedules").await
}
