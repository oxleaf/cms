//! `oxleaf_sessions` and `oxleaf_throttles` (docs/spec/editorial-access.md 11.1, 11.3, 11.4), with
//! the logical types of docs/spec/storage.md 2.2 for each database. A session's secret is stored
//! only as its hash; a throttle row is keyed by its text, for example `sign_in:ada@oxleaf.test`.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_sessions (
        id uuid NOT NULL,
        user_id uuid NOT NULL REFERENCES oxleaf_users (id),
        secret_hash text COLLATE "C" NOT NULL,
        created_at timestamptz NOT NULL,
        last_active_at timestamptz NOT NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_sessions_secret_hash ON oxleaf_sessions (secret_hash)",
    "CREATE INDEX oxleaf_sessions_user ON oxleaf_sessions (user_id)",
    r#"CREATE TABLE oxleaf_throttles (
        "key" text COLLATE "C" NOT NULL,
        window_started_at timestamptz NOT NULL,
        count integer NOT NULL,
        PRIMARY KEY ("key")
    )"#,
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_sessions (
        id TEXT NOT NULL,
        user_id TEXT NOT NULL REFERENCES oxleaf_users (id),
        secret_hash TEXT NOT NULL,
        created_at TEXT NOT NULL,
        last_active_at TEXT NOT NULL,
        PRIMARY KEY (id)
    )",
    "CREATE UNIQUE INDEX oxleaf_sessions_secret_hash ON oxleaf_sessions (secret_hash)",
    "CREATE INDEX oxleaf_sessions_user ON oxleaf_sessions (user_id)",
    r#"CREATE TABLE oxleaf_throttles (
        "key" TEXT NOT NULL,
        window_started_at TEXT NOT NULL,
        count INTEGER NOT NULL,
        PRIMARY KEY ("key")
    )"#,
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        Driver::Sqlite => SQLITE,
        driver => {
            return Err(laravel::Error::msg(format!(
                "oxleaf: the session tables need Postgres or SQLite, not {driver}"
            )));
        }
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
