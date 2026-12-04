//! `oxleaf_ui_state` (docs/spec/editorial-access.md 11.1, 11.10), with the logical types of
//! docs/spec/storage.md 2.2 for each database: one row per user, `recent_leaves` a JSON array of
//! `{ leaf, site }`, newest first, at most 5.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[r#"CREATE TABLE oxleaf_ui_state (
        user_id uuid NOT NULL REFERENCES oxleaf_users (id),
        last_site text COLLATE "C" NULL,
        sidebar_collapsed boolean NOT NULL,
        recent_leaves jsonb NOT NULL,
        PRIMARY KEY (user_id)
    )"#];

const SQLITE: &[&str] = &["CREATE TABLE oxleaf_ui_state (
        user_id TEXT NOT NULL REFERENCES oxleaf_users (id),
        last_site TEXT NULL,
        sidebar_collapsed INTEGER NOT NULL,
        recent_leaves TEXT NOT NULL,
        PRIMARY KEY (user_id)
    )"];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        Driver::Sqlite => SQLITE,
        driver => {
            return Err(laravel::Error::msg(format!(
                "oxleaf: the UI state table needs Postgres or SQLite, not {driver}"
            )));
        }
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
