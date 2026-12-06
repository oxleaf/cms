//! `oxleaf_tokens`, built with the framework's schema builder. A token belongs to one user, its
//! owner (`user_id`, never null); its name is unique per owner; its secret is stored only as the
//! lowercase hex SHA-256 (`secret_hash`, unique); `scopes` maps a site handle to leaf actions.
//! `expires_at` is always set and `last_used_at` is null until the first use. No time column has a
//! default: the module passes the app clock's time.
//!
//! `seq` is the insertion order, the tiebreak of the newest-first order of `token_list` when two
//! tokens share `created_at` (a test clock stands still). The database assigns it: it is of the
//! logical type `seq`, so it is the primary key and the token's `id` is unique.

use laravel::db::AnyTransaction;

use crate::storage::migration::Columns;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut tokens = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_tokens", |table| {
            table.uuid("id");
            table.big_increments("seq");
            table.uuid("user_id").references("oxleaf_users");
            tokens.text(table, "name");
            tokens.text(table, "secret_hash");
            table.jsonb("scopes");
            tokens.time(table, "created_at");
            tokens.time(table, "expires_at");
            tokens.time(table, "last_used_at").nullable();

            table.unique("id").name("oxleaf_tokens_id");
            table
                .unique("secret_hash")
                .name("oxleaf_tokens_secret_hash");
            table
                .unique(["user_id", "name"])
                .name("oxleaf_tokens_user_name");
            table.index("user_id").name("oxleaf_tokens_user");
        })
        .await?;
    tokens.timestamptz(tx, "oxleaf_tokens").await
}
