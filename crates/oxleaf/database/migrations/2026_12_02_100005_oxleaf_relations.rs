//! `oxleaf_relations`, the relation index (docs/spec/storage.md 3.7), with the logical types of
//! 2.2 for each database. `target_id` is not a foreign key: a target may be in the trash,
//! purged, or in another site group.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_relations (
        source_leaf_id uuid NOT NULL,
        site text COLLATE "C" NOT NULL,
        variant text COLLATE "C" NOT NULL,
        ord integer NOT NULL,
        field_key text COLLATE "C" NULL,
        field_path text COLLATE "C" NOT NULL,
        target_kind text COLLATE "C" NOT NULL,
        target_id uuid NOT NULL,
        PRIMARY KEY (source_leaf_id, site, variant, ord)
    )"#,
    "CREATE INDEX oxleaf_relations_target \
        ON oxleaf_relations (target_id, target_kind, field_key, site, variant)",
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_relations (
        source_leaf_id TEXT NOT NULL,
        site TEXT NOT NULL,
        variant TEXT NOT NULL,
        ord INTEGER NOT NULL,
        field_key TEXT NULL,
        field_path TEXT NOT NULL,
        target_kind TEXT NOT NULL,
        target_id TEXT NOT NULL,
        PRIMARY KEY (source_leaf_id, site, variant, ord)
    )",
    "CREATE INDEX oxleaf_relations_target \
        ON oxleaf_relations (target_id, target_kind, field_key, site, variant)",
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
