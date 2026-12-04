//! `oxleaf_localizations` (docs/spec/storage.md 3.3), with the logical types of 2.2 for each
//! database. A row with `state = 'absent'` is a placeholder.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_localizations (
        leaf_id uuid NOT NULL REFERENCES oxleaf_leaves (id),
        site text COLLATE "C" NOT NULL,
        site_group text COLLATE "C" NOT NULL,
        content_type text COLLATE "C" NOT NULL,
        state text COLLATE "C" NOT NULL,
        reachable boolean NOT NULL,
        trashed boolean NOT NULL,
        slug text COLLATE "C" NULL,
        path text COLLATE "C" NULL,
        status text COLLATE "C" NOT NULL,
        version bigint NOT NULL,
        title text COLLATE "C" NOT NULL,
        title_key text COLLATE "C" NOT NULL,
        title_site text COLLATE "C" NOT NULL,
        live_title text COLLATE "C" NULL,
        live_title_key text COLLATE "C" NULL,
        draft_hash text COLLATE "C" NULL,
        live_hash text COLLATE "C" NULL,
        scheduled_hash text COLLATE "C" NULL,
        draft_derived text COLLATE "C" NULL,
        live_derived text COLLATE "C" NULL,
        draft_updated_at timestamptz NULL,
        draft_actor_kind text COLLATE "C" NULL,
        draft_actor_id uuid NULL,
        draft_actor_user_id uuid NULL,
        draft_actor_name text COLLATE "C" NULL,
        draft_actor_token_name text COLLATE "C" NULL,
        published_at timestamptz NULL,
        last_revision integer NOT NULL,
        created_at timestamptz NULL,
        PRIMARY KEY (leaf_id, site)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_localizations_path ON oxleaf_localizations (site, path) \
        WHERE NOT trashed",
    "CREATE INDEX oxleaf_localizations_title ON oxleaf_localizations (site, content_type, title_key)",
    "CREATE INDEX oxleaf_localizations_status ON oxleaf_localizations (site, status)",
    "CREATE INDEX oxleaf_localizations_updated ON oxleaf_localizations (site, draft_updated_at)",
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_localizations (
        leaf_id TEXT NOT NULL REFERENCES oxleaf_leaves (id),
        site TEXT NOT NULL,
        site_group TEXT NOT NULL,
        content_type TEXT NOT NULL,
        state TEXT NOT NULL,
        reachable INTEGER NOT NULL,
        trashed INTEGER NOT NULL,
        slug TEXT NULL,
        path TEXT NULL,
        status TEXT NOT NULL,
        version INTEGER NOT NULL,
        title TEXT NOT NULL,
        title_key TEXT NOT NULL,
        title_site TEXT NOT NULL,
        live_title TEXT NULL,
        live_title_key TEXT NULL,
        draft_hash TEXT NULL,
        live_hash TEXT NULL,
        scheduled_hash TEXT NULL,
        draft_derived TEXT NULL,
        live_derived TEXT NULL,
        draft_updated_at TEXT NULL,
        draft_actor_kind TEXT NULL,
        draft_actor_id TEXT NULL,
        draft_actor_user_id TEXT NULL,
        draft_actor_name TEXT NULL,
        draft_actor_token_name TEXT NULL,
        published_at TEXT NULL,
        last_revision INTEGER NOT NULL,
        created_at TEXT NULL,
        PRIMARY KEY (leaf_id, site)
    )",
    "CREATE UNIQUE INDEX oxleaf_localizations_path ON oxleaf_localizations (site, path) \
        WHERE trashed = 0",
    "CREATE INDEX oxleaf_localizations_title ON oxleaf_localizations (site, content_type, title_key)",
    "CREATE INDEX oxleaf_localizations_status ON oxleaf_localizations (site, status)",
    "CREATE INDEX oxleaf_localizations_updated ON oxleaf_localizations (site, draft_updated_at)",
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
