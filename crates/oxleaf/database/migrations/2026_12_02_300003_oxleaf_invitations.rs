//! `oxleaf_invitations` and `oxleaf_password_resets` (docs/spec/editorial-access.md 11.1, 11.5,
//! 11.6), with the logical types of docs/spec/storage.md 2.2 for each database. A token is stored
//! only as its hash; a user has at most one pending invitation.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_invitations (
        id uuid NOT NULL,
        user_id uuid NOT NULL REFERENCES oxleaf_users (id),
        token_hash text COLLATE "C" NOT NULL,
        created_at timestamptz NOT NULL,
        expires_at timestamptz NOT NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_invitations_user ON oxleaf_invitations (user_id)",
    "CREATE UNIQUE INDEX oxleaf_invitations_token_hash ON oxleaf_invitations (token_hash)",
    r#"CREATE TABLE oxleaf_password_resets (
        id uuid NOT NULL,
        user_id uuid NOT NULL REFERENCES oxleaf_users (id),
        token_hash text COLLATE "C" NOT NULL,
        created_at timestamptz NOT NULL,
        expires_at timestamptz NOT NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_password_resets_token_hash ON oxleaf_password_resets (token_hash)",
    "CREATE INDEX oxleaf_password_resets_user ON oxleaf_password_resets (user_id)",
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_invitations (
        id TEXT NOT NULL,
        user_id TEXT NOT NULL REFERENCES oxleaf_users (id),
        token_hash TEXT NOT NULL,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL,
        PRIMARY KEY (id)
    )",
    "CREATE UNIQUE INDEX oxleaf_invitations_user ON oxleaf_invitations (user_id)",
    "CREATE UNIQUE INDEX oxleaf_invitations_token_hash ON oxleaf_invitations (token_hash)",
    "CREATE TABLE oxleaf_password_resets (
        id TEXT NOT NULL,
        user_id TEXT NOT NULL REFERENCES oxleaf_users (id),
        token_hash TEXT NOT NULL,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL,
        PRIMARY KEY (id)
    )",
    "CREATE UNIQUE INDEX oxleaf_password_resets_token_hash ON oxleaf_password_resets (token_hash)",
    "CREATE INDEX oxleaf_password_resets_user ON oxleaf_password_resets (user_id)",
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        Driver::Sqlite => SQLITE,
        driver => {
            return Err(laravel::Error::msg(format!(
                "oxleaf: the invitation tables need Postgres or SQLite, not {driver}"
            )));
        }
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
