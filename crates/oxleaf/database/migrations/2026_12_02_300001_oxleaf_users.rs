//! `oxleaf_users` and `oxleaf_role_assignments` (docs/spec/editorial-access.md 11.1), built with
//! the framework's schema builder in the logical types of docs/spec/storage.md 2.2 (3.10).
//! `updated_by_*` are the five `ActorRef` columns of editorial-access.md 6.1: the actor of the
//! user's last versioned change.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut users = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_users", |table| {
            table.uuid("id").primary();
            users.text(table, "name");
            users.text(table, "email");
            users.text(table, "email_key");
            users.text(table, "password_hash").nullable();
            users.text(table, "admin_language");
            users.text(table, "theme");
            users.text(table, "status");
            users.time(table, "last_sign_in_at").nullable();
            table.big_integer("version");
            users.time(table, "created_at");
            users.time(table, "updated_at");
            users.text(table, "updated_by_kind");
            table.uuid("updated_by_user_id").nullable();
            table.uuid("updated_by_token_id").nullable();
            users.text(table, "updated_by_name").nullable();
            users.text(table, "updated_by_token_name").nullable();

            table.unique("email_key").name("oxleaf_users_email_key");
        })
        .await?;
    users.timestamptz(tx, "oxleaf_users").await?;

    let mut assignments = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_role_assignments", |table| {
            table.uuid("id").primary();
            table.uuid("user_id").references("oxleaf_users");
            assignments.text(table, "role");
            assignments.text(table, "site_group");
            assignments.text(table, "site").nullable();
            table.jsonb("panels").nullable();
            assignments.time(table, "created_at");

            table.index("user_id").name("oxleaf_role_assignments_user");
            table.index("role").name("oxleaf_role_assignments_role");
        })
        .await?;
    assignments
        .timestamptz(tx, "oxleaf_role_assignments")
        .await
}
