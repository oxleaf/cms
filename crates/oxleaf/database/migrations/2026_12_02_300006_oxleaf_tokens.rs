//! `oxleaf_tokens` (docs/spec/editorial-access.md 13.1), with the logical types of
//! docs/spec/storage.md 2.2 for each database. A token belongs to one user, its owner
//! (`user_id`, never null); its name is unique per owner; its secret is stored only as the
//! lowercase hex SHA-256 (`secret_hash`, unique); `scopes` maps a site handle to leaf actions.
//! `expires_at` is always set and `last_used_at` is null until the first use. No time column has
//! a default: the module passes the app clock's time (docs/spec/architecture.md 4.1).
//!
//! `seq` is the insertion order, the tiebreak of the newest-first order of `token_list` when two
//! tokens share `created_at` (architecture.md 4.1: the test clock stands still). It is not a
//! column of 13.1. On Postgres the database assigns it (an identity); on SQLite, where only the
//! primary key can be assigned so and the primary key is `id`, the insert takes the highest value
//! plus 1 inside its transaction, which holds SQLite's write lock ("Framework assumptions to
//! verify" #7, fallback).

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_tokens (
        id uuid NOT NULL,
        seq bigint GENERATED ALWAYS AS IDENTITY,
        user_id uuid NOT NULL REFERENCES oxleaf_users (id),
        name text COLLATE "C" NOT NULL,
        secret_hash text COLLATE "C" NOT NULL,
        scopes jsonb NOT NULL,
        created_at timestamptz NOT NULL,
        expires_at timestamptz NOT NULL,
        last_used_at timestamptz NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_tokens_secret_hash ON oxleaf_tokens (secret_hash)",
    "CREATE UNIQUE INDEX oxleaf_tokens_user_name ON oxleaf_tokens (user_id, name)",
    "CREATE UNIQUE INDEX oxleaf_tokens_seq ON oxleaf_tokens (seq)",
    "CREATE INDEX oxleaf_tokens_user ON oxleaf_tokens (user_id)",
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_tokens (
        id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        user_id TEXT NOT NULL REFERENCES oxleaf_users (id),
        name TEXT NOT NULL,
        secret_hash TEXT NOT NULL,
        scopes TEXT NOT NULL,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL,
        last_used_at TEXT NULL,
        PRIMARY KEY (id)
    )",
    "CREATE UNIQUE INDEX oxleaf_tokens_secret_hash ON oxleaf_tokens (secret_hash)",
    "CREATE UNIQUE INDEX oxleaf_tokens_user_name ON oxleaf_tokens (user_id, name)",
    "CREATE UNIQUE INDEX oxleaf_tokens_seq ON oxleaf_tokens (seq)",
    "CREATE INDEX oxleaf_tokens_user ON oxleaf_tokens (user_id)",
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        Driver::Sqlite => SQLITE,
        driver => {
            return Err(laravel::Error::msg(format!(
                "oxleaf: the agent tokens need Postgres or SQLite, not {driver}"
            )));
        }
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
