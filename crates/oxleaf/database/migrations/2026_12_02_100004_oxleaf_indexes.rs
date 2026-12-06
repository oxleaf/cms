//! The four typed index tables and `oxleaf_index_state` (docs/spec/storage.md 3.6, 3.9), built
//! with the framework's schema builder in the logical types of 2.2 (3.10).

use laravel::db::AnyTransaction;
use laravel::db::schema::Blueprint;

use crate::storage::migration::Columns;

/// The key columns every typed index table starts with (3.6).
fn key_columns(columns: &Columns, table: &mut Blueprint) {
    table.uuid("leaf_id");
    columns.text(table, "site");
    columns.text(table, "variant");
    columns.text(table, "field");
    table.integer("ord");
    columns.text(table, "content_type");
}

const PRIMARY_KEY: [&str; 5] = ["leaf_id", "site", "variant", "field", "ord"];
const VALUE_INDEX: [&str; 5] = ["site", "variant", "content_type", "field", "value"];

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    let text = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_index_text", |table| {
            key_columns(&text, table);
            text.text(table, "value");
            text.text(table, "sort_key");

            table.primary(PRIMARY_KEY);
            table.index(VALUE_INDEX).name("oxleaf_index_text_value");
            table
                .index(["site", "variant", "content_type", "field", "sort_key"])
                .name("oxleaf_index_text_sort_key");
        })
        .await?;
    text.timestamptz(tx, "oxleaf_index_text").await?;

    let number = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_index_number", |table| {
            key_columns(&number, table);
            table.double("value");

            table.primary(PRIMARY_KEY);
            table.index(VALUE_INDEX).name("oxleaf_index_number_value");
        })
        .await?;
    number.timestamptz(tx, "oxleaf_index_number").await?;

    let mut datetime = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_index_datetime", |table| {
            key_columns(&datetime, table);
            datetime.time(table, "value");

            table.primary(PRIMARY_KEY);
            table.index(VALUE_INDEX).name("oxleaf_index_datetime_value");
        })
        .await?;
    datetime.timestamptz(tx, "oxleaf_index_datetime").await?;

    let boolean = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_index_bool", |table| {
            key_columns(&boolean, table);
            table.boolean("value");

            table.primary(PRIMARY_KEY);
            table.index(VALUE_INDEX).name("oxleaf_index_bool_value");
        })
        .await?;
    boolean.timestamptz(tx, "oxleaf_index_bool").await?;

    let mut state = Columns::new(tx)?;
    tx.schema()
        .create("oxleaf_index_state", |table| {
            state.text(table, "scope").primary();
            state.text(table, "fingerprint");
            state.time(table, "rebuilt_at");
        })
        .await?;
    state.timestamptz(tx, "oxleaf_index_state").await
}
