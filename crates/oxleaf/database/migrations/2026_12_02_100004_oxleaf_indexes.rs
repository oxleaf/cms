//! The four typed index tables and `oxleaf_index_state` (docs/spec/storage.md 3.6, 3.9), with
//! the logical types of 2.2 for each database.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_index_text (
        leaf_id uuid NOT NULL,
        site text COLLATE "C" NOT NULL,
        variant text COLLATE "C" NOT NULL,
        field text COLLATE "C" NOT NULL,
        ord integer NOT NULL,
        content_type text COLLATE "C" NOT NULL,
        value text COLLATE "C" NOT NULL,
        sort_key text COLLATE "C" NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )"#,
    "CREATE INDEX oxleaf_index_text_value \
        ON oxleaf_index_text (site, variant, content_type, field, value)",
    "CREATE INDEX oxleaf_index_text_sort_key \
        ON oxleaf_index_text (site, variant, content_type, field, sort_key)",
    r#"CREATE TABLE oxleaf_index_number (
        leaf_id uuid NOT NULL,
        site text COLLATE "C" NOT NULL,
        variant text COLLATE "C" NOT NULL,
        field text COLLATE "C" NOT NULL,
        ord integer NOT NULL,
        content_type text COLLATE "C" NOT NULL,
        value double precision NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )"#,
    "CREATE INDEX oxleaf_index_number_value \
        ON oxleaf_index_number (site, variant, content_type, field, value)",
    r#"CREATE TABLE oxleaf_index_datetime (
        leaf_id uuid NOT NULL,
        site text COLLATE "C" NOT NULL,
        variant text COLLATE "C" NOT NULL,
        field text COLLATE "C" NOT NULL,
        ord integer NOT NULL,
        content_type text COLLATE "C" NOT NULL,
        value timestamptz NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )"#,
    "CREATE INDEX oxleaf_index_datetime_value \
        ON oxleaf_index_datetime (site, variant, content_type, field, value)",
    r#"CREATE TABLE oxleaf_index_bool (
        leaf_id uuid NOT NULL,
        site text COLLATE "C" NOT NULL,
        variant text COLLATE "C" NOT NULL,
        field text COLLATE "C" NOT NULL,
        ord integer NOT NULL,
        content_type text COLLATE "C" NOT NULL,
        value boolean NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )"#,
    "CREATE INDEX oxleaf_index_bool_value \
        ON oxleaf_index_bool (site, variant, content_type, field, value)",
    r#"CREATE TABLE oxleaf_index_state (
        scope text COLLATE "C" NOT NULL,
        fingerprint text COLLATE "C" NOT NULL,
        rebuilt_at timestamptz NOT NULL,
        PRIMARY KEY (scope)
    )"#,
];

const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_index_text (
        leaf_id TEXT NOT NULL,
        site TEXT NOT NULL,
        variant TEXT NOT NULL,
        field TEXT NOT NULL,
        ord INTEGER NOT NULL,
        content_type TEXT NOT NULL,
        value TEXT NOT NULL,
        sort_key TEXT NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )",
    "CREATE INDEX oxleaf_index_text_value \
        ON oxleaf_index_text (site, variant, content_type, field, value)",
    "CREATE INDEX oxleaf_index_text_sort_key \
        ON oxleaf_index_text (site, variant, content_type, field, sort_key)",
    "CREATE TABLE oxleaf_index_number (
        leaf_id TEXT NOT NULL,
        site TEXT NOT NULL,
        variant TEXT NOT NULL,
        field TEXT NOT NULL,
        ord INTEGER NOT NULL,
        content_type TEXT NOT NULL,
        value REAL NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )",
    "CREATE INDEX oxleaf_index_number_value \
        ON oxleaf_index_number (site, variant, content_type, field, value)",
    "CREATE TABLE oxleaf_index_datetime (
        leaf_id TEXT NOT NULL,
        site TEXT NOT NULL,
        variant TEXT NOT NULL,
        field TEXT NOT NULL,
        ord INTEGER NOT NULL,
        content_type TEXT NOT NULL,
        value TEXT NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )",
    "CREATE INDEX oxleaf_index_datetime_value \
        ON oxleaf_index_datetime (site, variant, content_type, field, value)",
    "CREATE TABLE oxleaf_index_bool (
        leaf_id TEXT NOT NULL,
        site TEXT NOT NULL,
        variant TEXT NOT NULL,
        field TEXT NOT NULL,
        ord INTEGER NOT NULL,
        content_type TEXT NOT NULL,
        value INTEGER NOT NULL,
        PRIMARY KEY (leaf_id, site, variant, field, ord)
    )",
    "CREATE INDEX oxleaf_index_bool_value \
        ON oxleaf_index_bool (site, variant, content_type, field, value)",
    "CREATE TABLE oxleaf_index_state (
        scope TEXT NOT NULL,
        fingerprint TEXT NOT NULL,
        rebuilt_at TEXT NOT NULL,
        PRIMARY KEY (scope)
    )",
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
