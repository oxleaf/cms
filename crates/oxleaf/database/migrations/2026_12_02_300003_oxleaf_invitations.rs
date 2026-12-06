//! `oxleaf_invitations` and `oxleaf_password_resets` (docs/spec/editorial-access.md 11.1, 11.5,
//! 11.6), built with the framework's schema builder in the logical types of
//! docs/spec/storage.md 2.2 (3.10). A token is stored only as its hash; a user has at most one
//! pending invitation.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut invitations = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_invitations", |table| {
            table.uuid("id").primary();
            table.uuid("user_id").references("oxleaf_users");
            invitations.text(table, "token_hash");
            invitations.time(table, "created_at");
            invitations.time(table, "expires_at");

            table.unique("user_id").name("oxleaf_invitations_user");
            table
                .unique("token_hash")
                .name("oxleaf_invitations_token_hash");
        })
        .await?;
    invitations.timestamptz(tx, "oxleaf_invitations").await?;

    let mut resets = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_password_resets", |table| {
            table.uuid("id").primary();
            table.uuid("user_id").references("oxleaf_users");
            resets.text(table, "token_hash");
            resets.time(table, "created_at");
            resets.time(table, "expires_at");

            table
                .unique("token_hash")
                .name("oxleaf_password_resets_token_hash");
            table.index("user_id").name("oxleaf_password_resets_user");
        })
        .await?;
    resets.timestamptz(tx, "oxleaf_password_resets").await
}
