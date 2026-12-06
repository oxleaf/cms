//! `oxleaf_audit_log` (docs/spec/editorial-access.md 14.2), built with the framework's schema
//! builder in the logical types of docs/spec/storage.md 2.2 (3.10). `id` is the sequence number:
//! a big integer the database assigns in insertion order (the logical type `seq`). `actor_*` are
//! the five `ActorRef` columns of editorial-access.md 6.1. `at` has no default: the dispatcher
//! passes the app clock's time (docs/spec/architecture.md 4.1).

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut log = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_audit_log", |table| {
            table.big_increments("id");
            log.time(table, "at");
            log.text(table, "actor_kind");
            table.uuid("actor_user_id").nullable();
            table.uuid("actor_token_id").nullable();
            log.text(table, "actor_name").nullable();
            log.text(table, "actor_token_name").nullable();
            log.text(table, "source");
            log.text(table, "code");
            log.text(table, "action");
            log.text(table, "target_kind").nullable();
            table.uuid("target_id").nullable();
            log.text(table, "target_label").nullable();
            log.text(table, "site").nullable();
            log.text(table, "site_group").nullable();
            table.jsonb("details");

            table.index(["at", "id"]).name("oxleaf_audit_log_at");
            table
                .index(["target_kind", "target_id"])
                .name("oxleaf_audit_log_target");
            table
                .index("actor_user_id")
                .name("oxleaf_audit_log_actor_user");
            table
                .index("actor_token_id")
                .name("oxleaf_audit_log_actor_token");
            table.index("code").name("oxleaf_audit_log_code");
            table.index("site").name("oxleaf_audit_log_site");
        })
        .await?;
    log.timestamptz(tx, "oxleaf_audit_log").await
}
