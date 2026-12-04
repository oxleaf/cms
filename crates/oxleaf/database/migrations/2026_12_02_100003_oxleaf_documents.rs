//! `oxleaf_documents` and `oxleaf_revisions` (docs/spec/storage.md 3.4, 3.5), with the logical
//! types of 2.2 for each database.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_documents (
        leaf_id uuid NOT NULL REFERENCES oxleaf_leaves (id),
        site text COLLATE "C" NOT NULL,
        variant text COLLATE "C" NOT NULL,
        body jsonb NOT NULL,
        hash text COLLATE "C" NOT NULL,
        bytes integer NOT NULL,
        written_at timestamptz NOT NULL,
        revision integer NULL,
        PRIMARY KEY (leaf_id, site, variant)
    )"#,
    r#"CREATE TABLE oxleaf_revisions (
        id uuid NOT NULL,
        leaf_id uuid NOT NULL REFERENCES oxleaf_leaves (id),
        site text COLLATE "C" NOT NULL,
        number integer NOT NULL,
        event text COLLATE "C" NOT NULL,
        actor_kind text COLLATE "C" NOT NULL,
        actor_id uuid NULL,
        source text COLLATE "C" NOT NULL,
        created_at timestamptz NOT NULL,
        body jsonb NOT NULL,
        hash text COLLATE "C" NOT NULL,
        bytes integer NOT NULL,
        title text COLLATE "C" NOT NULL,
        details jsonb NULL,
        autosave_run uuid NULL,
        actor_user_id uuid NULL,
        actor_name text COLLATE "C" NULL,
        actor_token_name text COLLATE "C" NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_revisions_number ON oxleaf_revisions (leaf_id, site, number)",
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_documents (
        leaf_id TEXT NOT NULL REFERENCES oxleaf_leaves (id),
        site TEXT NOT NULL,
        variant TEXT NOT NULL,
        body TEXT NOT NULL,
        hash TEXT NOT NULL,
        bytes INTEGER NOT NULL,
        written_at TEXT NOT NULL,
        revision INTEGER NULL,
        PRIMARY KEY (leaf_id, site, variant)
    )",
    "CREATE TABLE oxleaf_revisions (
        id TEXT NOT NULL,
        leaf_id TEXT NOT NULL REFERENCES oxleaf_leaves (id),
        site TEXT NOT NULL,
        number INTEGER NOT NULL,
        event TEXT NOT NULL,
        actor_kind TEXT NOT NULL,
        actor_id TEXT NULL,
        source TEXT NOT NULL,
        created_at TEXT NOT NULL,
        body TEXT NOT NULL,
        hash TEXT NOT NULL,
        bytes INTEGER NOT NULL,
        title TEXT NOT NULL,
        details TEXT NULL,
        autosave_run TEXT NULL,
        actor_user_id TEXT NULL,
        actor_name TEXT NULL,
        actor_token_name TEXT NULL,
        PRIMARY KEY (id)
    )",
    "CREATE UNIQUE INDEX oxleaf_revisions_number ON oxleaf_revisions (leaf_id, site, number)",
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        Driver::Sqlite => SQLITE,
        driver => {
            return Err(laravel::Error::msg(format!(
                "oxleaf: the content tables need Postgres or SQLite, not {driver}"
            )));
        }
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
