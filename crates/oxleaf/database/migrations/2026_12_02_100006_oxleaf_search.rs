//! `oxleaf_search_docs` and `oxleaf_search`, the search index (docs/spec/storage.md 3.8), with
//! the logical types of 2.2 for each database. `oxleaf_search` holds the full-text data: four
//! `tsvector` columns with a GIN index on `all_tsv` on Postgres, an FTS5 table on SQLite. No
//! Postgres extension is used.

use laravel::db::{AnyTransaction, Driver};

const POSTGRES: &[&str] = &[
    r#"CREATE TABLE oxleaf_search_docs (
        id bigint GENERATED ALWAYS AS IDENTITY,
        doc_key text COLLATE "C" NOT NULL,
        kind text COLLATE "C" NOT NULL,
        leaf_id uuid NULL,
        site text COLLATE "C" NULL,
        asset_id uuid NULL,
        title_key text COLLATE "C" NOT NULL,
        updated_at timestamptz NOT NULL,
        PRIMARY KEY (id)
    )"#,
    "CREATE UNIQUE INDEX oxleaf_search_docs_doc_key ON oxleaf_search_docs (doc_key)",
    "CREATE INDEX oxleaf_search_docs_kind ON oxleaf_search_docs (kind, site)",
    "CREATE TABLE oxleaf_search (
        doc_id bigint NOT NULL REFERENCES oxleaf_search_docs (id),
        title_tsv tsvector NOT NULL,
        text_tsv tsvector NOT NULL,
        extra_tsv tsvector NOT NULL,
        all_tsv tsvector NOT NULL,
        PRIMARY KEY (doc_id)
    )",
    "CREATE INDEX oxleaf_search_all ON oxleaf_search USING gin (all_tsv)",
];

// rowid of `oxleaf_search` = `oxleaf_search_docs.id`; each column holds a token string that
// storage produced (11.2).
const SQLITE: &[&str] = &[
    "CREATE TABLE oxleaf_search_docs (
        id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
        doc_key TEXT NOT NULL,
        kind TEXT NOT NULL,
        leaf_id TEXT NULL,
        site TEXT NULL,
        asset_id TEXT NULL,
        title_key TEXT NOT NULL,
        updated_at TEXT NOT NULL
    )",
    "CREATE UNIQUE INDEX oxleaf_search_docs_doc_key ON oxleaf_search_docs (doc_key)",
    "CREATE INDEX oxleaf_search_docs_kind ON oxleaf_search_docs (kind, site)",
    r#"CREATE VIRTUAL TABLE oxleaf_search USING fts5(c_title, c_text, c_extra, tokenize = "unicode61 remove_diacritics 0")"#,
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
