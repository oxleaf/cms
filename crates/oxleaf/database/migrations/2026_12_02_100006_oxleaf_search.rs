//! `oxleaf_search_docs` and `oxleaf_search`, the search index (docs/spec/storage.md 3.8).
//! `oxleaf_search_docs` is built with the framework's schema builder in the logical types of 2.2;
//! `oxleaf_search` holds the full-text data, which the builder has no form for (3.10): four
//! `tsvector` columns with a GIN index on `all_tsv` on Postgres, an FTS5 table on SQLite. No
//! Postgres extension is used.

use laravel::db::{AnyTransaction, Driver};

use crate::storage::migration::Columns;

const POSTGRES: &[&str] = &[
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
    r#"CREATE VIRTUAL TABLE oxleaf_search USING fts5(c_title, c_text, c_extra, tokenize = "unicode61 remove_diacritics 0")"#,
];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let mut docs = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_search_docs", |table| {
            table.big_increments("id");
            docs.text(table, "doc_key");
            docs.text(table, "kind");
            table.uuid("leaf_id").nullable();
            docs.text(table, "site").nullable();
            table.uuid("asset_id").nullable();
            docs.text(table, "title_key");
            docs.time(table, "updated_at");

            table.unique("doc_key").name("oxleaf_search_docs_doc_key");
            table.index(["kind", "site"]).name("oxleaf_search_docs_kind");
        })
        .await?;
    docs.timestamptz(tx, "oxleaf_search_docs").await?;

    // `Columns::new` refused every other database.
    let statements = match tx.driver() {
        Driver::Postgres => POSTGRES,
        _ => SQLITE,
    };
    for statement in statements {
        tx.query(*statement).statement().await?;
    }
    Ok(())
}
