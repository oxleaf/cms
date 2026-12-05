//! `oxleaf_audit_log` (docs/spec/editorial-access.md 14.2), with the logical types of
//! docs/spec/storage.md 2.2 for each database. `id` is the sequence number: a big integer the
//! database assigns in insertion order (an identity on Postgres, `INTEGER PRIMARY KEY
//! AUTOINCREMENT` on SQLite; "Framework assumptions to verify" #7). `actor_*` are the five
//! `ActorRef` columns of editorial-access.md 6.1. `at` has no default: the dispatcher passes the
//! app clock's time (docs/spec/architecture.md 4.1).

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_audit_log (
        id bigint GENERATED ALWAYS AS IDENTITY,
        at timestamptz NOT NULL,
        actor_kind text COLLATE "C" NOT NULL,
        actor_user_id uuid NULL,
        actor_token_id uuid NULL,
        actor_name text COLLATE "C" NULL,
        actor_token_name text COLLATE "C" NULL,
        source text COLLATE "C" NOT NULL,
        code text COLLATE "C" NOT NULL,
        action text COLLATE "C" NOT NULL,
        target_kind text COLLATE "C" NULL,
        target_id uuid NULL,
        target_label text COLLATE "C" NULL,
        site text COLLATE "C" NULL,
        site_group text COLLATE "C" NULL,
        details jsonb NOT NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE INDEX oxleaf_audit_log_at ON oxleaf_audit_log (at, id)",
    "CREATE INDEX oxleaf_audit_log_target ON oxleaf_audit_log (target_kind, target_id)",
    "CREATE INDEX oxleaf_audit_log_actor_user ON oxleaf_audit_log (actor_user_id)",
    "CREATE INDEX oxleaf_audit_log_actor_token ON oxleaf_audit_log (actor_token_id)",
    "CREATE INDEX oxleaf_audit_log_code ON oxleaf_audit_log (code)",
    "CREATE INDEX oxleaf_audit_log_site ON oxleaf_audit_log (site)",
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_audit_log (
        id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
        at TEXT NOT NULL,
        actor_kind TEXT NOT NULL,
        actor_user_id TEXT NULL,
        actor_token_id TEXT NULL,
        actor_name TEXT NULL,
        actor_token_name TEXT NULL,
        source TEXT NOT NULL,
        code TEXT NOT NULL,
        action TEXT NOT NULL,
        target_kind TEXT NULL,
        target_id TEXT NULL,
        target_label TEXT NULL,
        site TEXT NULL,
        site_group TEXT NULL,
        details TEXT NOT NULL
    )",
    "CREATE INDEX oxleaf_audit_log_at ON oxleaf_audit_log (at, id)",
    "CREATE INDEX oxleaf_audit_log_target ON oxleaf_audit_log (target_kind, target_id)",
    "CREATE INDEX oxleaf_audit_log_actor_user ON oxleaf_audit_log (actor_user_id)",
    "CREATE INDEX oxleaf_audit_log_actor_token ON oxleaf_audit_log (actor_token_id)",
    "CREATE INDEX oxleaf_audit_log_code ON oxleaf_audit_log (code)",
    "CREATE INDEX oxleaf_audit_log_site ON oxleaf_audit_log (site)",
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        Driver::Sqlite => SQLITE,
        driver => {
            return Err(laravel::Error::msg(format!(
                "oxleaf: the audit log needs Postgres or SQLite, not {driver}"
            )));
        }
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
