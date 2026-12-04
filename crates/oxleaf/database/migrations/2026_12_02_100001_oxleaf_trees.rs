//! `oxleaf_trees` and `oxleaf_leaves` (docs/spec/storage.md 3.1, 3.2), with the logical types
//! of 2.2 for each database.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_trees (
        site_group text COLLATE "C" NOT NULL,
        tree_version bigint NOT NULL,
        PRIMARY KEY (site_group)
    )"#,
    r#"CREATE TABLE oxleaf_leaves (
        id uuid NOT NULL,
        seq bigint GENERATED ALWAYS AS IDENTITY,
        site_group text COLLATE "C" NOT NULL,
        area text COLLATE "C" NOT NULL,
        content_type text COLLATE "C" NOT NULL,
        parent_id uuid NULL REFERENCES oxleaf_leaves (id),
        position integer NOT NULL,
        lineage text COLLATE "C" NOT NULL,
        depth integer NOT NULL,
        trashed_in uuid NULL,
        created_at timestamptz NOT NULL,
        updated_at timestamptz NOT NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_leaves_seq ON oxleaf_leaves (seq)",
    "CREATE UNIQUE INDEX oxleaf_leaves_root ON oxleaf_leaves (site_group) \
        WHERE parent_id IS NULL AND area = 'site' AND trashed_in IS NULL",
    "CREATE INDEX oxleaf_leaves_children ON oxleaf_leaves (site_group, area, parent_id, position)",
    "CREATE INDEX oxleaf_leaves_lineage ON oxleaf_leaves (lineage)",
    "CREATE INDEX oxleaf_leaves_content_type ON oxleaf_leaves (site_group, content_type)",
    "CREATE INDEX oxleaf_leaves_trashed_in ON oxleaf_leaves (trashed_in)",
];

// On SQLite `seq` is the `INTEGER PRIMARY KEY AUTOINCREMENT`, and the logical key `id` has a
// unique index (2.2).
const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_trees (
        site_group TEXT NOT NULL,
        tree_version INTEGER NOT NULL,
        PRIMARY KEY (site_group)
    )",
    "CREATE TABLE oxleaf_leaves (
        seq INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
        id TEXT NOT NULL,
        site_group TEXT NOT NULL,
        area TEXT NOT NULL,
        content_type TEXT NOT NULL,
        parent_id TEXT NULL REFERENCES oxleaf_leaves (id),
        position INTEGER NOT NULL,
        lineage TEXT NOT NULL,
        depth INTEGER NOT NULL,
        trashed_in TEXT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
    )",
    "CREATE UNIQUE INDEX oxleaf_leaves_id ON oxleaf_leaves (id)",
    "CREATE UNIQUE INDEX oxleaf_leaves_root ON oxleaf_leaves (site_group) \
        WHERE parent_id IS NULL AND area = 'site' AND trashed_in IS NULL",
    "CREATE INDEX oxleaf_leaves_children ON oxleaf_leaves (site_group, area, parent_id, position)",
    "CREATE INDEX oxleaf_leaves_lineage ON oxleaf_leaves (lineage)",
    "CREATE INDEX oxleaf_leaves_content_type ON oxleaf_leaves (site_group, content_type)",
    "CREATE INDEX oxleaf_leaves_trashed_in ON oxleaf_leaves (trashed_in)",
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
