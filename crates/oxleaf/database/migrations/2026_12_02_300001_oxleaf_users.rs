//! `oxleaf_users` and `oxleaf_role_assignments` (docs/spec/editorial-access.md 11.1), with the
//! logical types of docs/spec/storage.md 2.2 for each database. `updated_by_*` are the five
//! `ActorRef` columns of editorial-access.md 6.1: the actor of the user's last versioned change.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_users (
        id uuid NOT NULL,
        name text COLLATE "C" NOT NULL,
        email text COLLATE "C" NOT NULL,
        email_key text COLLATE "C" NOT NULL,
        password_hash text COLLATE "C" NULL,
        admin_language text COLLATE "C" NOT NULL,
        theme text COLLATE "C" NOT NULL,
        status text COLLATE "C" NOT NULL,
        last_sign_in_at timestamptz NULL,
        version bigint NOT NULL,
        created_at timestamptz NOT NULL,
        updated_at timestamptz NOT NULL,
        updated_by_kind text COLLATE "C" NOT NULL,
        updated_by_user_id uuid NULL,
        updated_by_token_id uuid NULL,
        updated_by_name text COLLATE "C" NULL,
        updated_by_token_name text COLLATE "C" NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_users_email_key ON oxleaf_users (email_key)",
    r#"CREATE TABLE oxleaf_role_assignments (
        id uuid NOT NULL,
        user_id uuid NOT NULL REFERENCES oxleaf_users (id),
        role text COLLATE "C" NOT NULL,
        site_group text COLLATE "C" NOT NULL,
        site text COLLATE "C" NULL,
        panels jsonb NULL,
        created_at timestamptz NOT NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE INDEX oxleaf_role_assignments_user ON oxleaf_role_assignments (user_id)",
    "CREATE INDEX oxleaf_role_assignments_role ON oxleaf_role_assignments (role)",
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_users (
        id TEXT NOT NULL,
        name TEXT NOT NULL,
        email TEXT NOT NULL,
        email_key TEXT NOT NULL,
        password_hash TEXT NULL,
        admin_language TEXT NOT NULL,
        theme TEXT NOT NULL,
        status TEXT NOT NULL,
        last_sign_in_at TEXT NULL,
        version INTEGER NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        updated_by_kind TEXT NOT NULL,
        updated_by_user_id TEXT NULL,
        updated_by_token_id TEXT NULL,
        updated_by_name TEXT NULL,
        updated_by_token_name TEXT NULL,
        PRIMARY KEY (id)
    )",
    "CREATE UNIQUE INDEX oxleaf_users_email_key ON oxleaf_users (email_key)",
    "CREATE TABLE oxleaf_role_assignments (
        id TEXT NOT NULL,
        user_id TEXT NOT NULL REFERENCES oxleaf_users (id),
        role TEXT NOT NULL,
        site_group TEXT NOT NULL,
        site TEXT NULL,
        panels TEXT NULL,
        created_at TEXT NOT NULL,
        PRIMARY KEY (id)
    )",
    "CREATE INDEX oxleaf_role_assignments_user ON oxleaf_role_assignments (user_id)",
    "CREATE INDEX oxleaf_role_assignments_role ON oxleaf_role_assignments (role)",
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        Driver::Sqlite => SQLITE,
        driver => {
            return Err(laravel::Error::msg(format!(
                "oxleaf: the user tables need Postgres or SQLite, not {driver}"
            )));
        }
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
