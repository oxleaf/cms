//! INDEX: typed indexes, their maintenance, fingerprints and staleness, and the search documents
//! the same writes maintain.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use std::collections::BTreeSet;

use oxleaf::editorial::Status;
use oxleaf::id::{AssetId, LeafId};
use oxleaf::query::{
    Filter, Load, OrderBy, OrderKey, QueryError, QuerySpec, ReadScope, ScopeRule, SystemKey,
    TreeSet,
};
use oxleaf::schema::SchemaDescription;
use oxleaf::search::{
    AssetHit, AssetProfile, AssetSearch, AssetSearchDoc, LeafHit, LeafSearch, MatchTier, SearchPage,
};
use oxleaf::storage::{
    DraftWrite, INDEX_PLAN_VERSION, IndexKind, IndexPlan, IndexValue, IndexedField, LeafSummary,
    LocalizationState, ParentRef, PublishFrom, RebuildOptions, RebuiltType, Stamp, StampActor,
    StampNames, StampSource, StorageError, StorageRead, Tx, Variant, rebuild,
};
use oxleaf::testing::{Db, Fixture, TestApp, fixture_id};
use serde_json::{Map, Value, json};

use crate::schemas::lab::{self, document, id};

/// An app with the schema `Lab` and no content.
async fn lab_app() -> TestApp {
    TestApp::builder().configure(lab::configure).build().await
}

/// The four typed index tables.
const INDEX_TABLES: [&str; 4] = [
    "oxleaf_index_text",
    "oxleaf_index_number",
    "oxleaf_index_datetime",
    "oxleaf_index_bool",
];

/// The rows of one index table for a leaf on a site and a variant, ordered by field and `ord`.
async fn index_rows(
    app: &TestApp,
    table: &str,
    leaf: &str,
    site: &str,
    variant: &str,
) -> Vec<Map<String, Value>> {
    let columns = match table {
        "oxleaf_index_text" => "field, ord, value, sort_key",
        _ => "field, ord, value",
    };
    app.database()
        .query(
            &format!(
                "SELECT {columns} FROM {table} WHERE leaf_id = $1 AND site = $2 AND variant = $3 \
                 ORDER BY field, ord"
            ),
            &[json!(id(leaf).to_string()), json!(site), json!(variant)],
        )
        .await
}

/// A stored boolean: `true`/`false` on Postgres, `1`/`0` on SQLite.
fn boolean(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_i64() == Some(1),
        other => panic!("not a stored boolean: {other}"),
    }
}

/// `(field, value)` of the rows of a table other than the text table, the value as JSON.
fn pairs(rows: &[Map<String, Value>]) -> Vec<(String, Value)> {
    rows.iter()
        .map(|row| {
            let field = row["field"].as_str().expect("a field").to_owned();
            let value = match &row["value"] {
                Value::Number(number) => json!(number.as_f64().expect("a number")),
                other => other.clone(),
            };
            (field, value)
        })
        .collect()
}

/// An unchecked write of a working draft with the stamp of `Lab/base`.
fn unchecked(slug: &str, fields: Value) -> DraftWrite {
    DraftWrite {
        expected: None,
        document: document(slug, fields),
        stamp: lab::stamp(),
    }
}

/// A stamp of the system actor at `at`.
fn stamp_at(at: &str) -> Stamp {
    Stamp {
        actor: StampActor::System,
        source: StampSource::Cli,
        at: at.parse().expect("a time"),
        names: StampNames::default(),
    }
}

/// Every row of the four index tables for a leaf, as text, ordered.
async fn all_index_rows(app: &TestApp, leaf: &str) -> Vec<String> {
    let mut rows = Vec::new();
    for table in INDEX_TABLES {
        for row in app
            .database()
            .query(
                &format!(
                    "SELECT site, variant, field, ord, value FROM {table} WHERE leaf_id = $1 \
                     ORDER BY site, variant, field, ord"
                ),
                &[json!(id(leaf).to_string())],
            )
            .await
        {
            rows.push(format!("{table} {}", Value::Object(row)));
        }
    }
    rows
}

#[laravel::test]
async fn ac_index_01_the_plan_lists_the_indexed_fields_in_schema_order() {
    let app = lab_app().await;

    let plan = IndexPlan::from_schema(&app.resolve::<SchemaDescription>());

    let field = |key: &str, kind: Option<IndexKind>, multi: bool, searchable: bool| IndexedField {
        key: key.to_owned(),
        kind,
        multi,
        searchable,
    };
    assert_eq!(
        plan.fields("item"),
        [
            field("code", Some(IndexKind::Text), false, true),
            field("rank", Some(IndexKind::Number), false, false),
            field("flag", Some(IndexKind::Bool), false, false),
            field("seen_at", Some(IndexKind::DateTime), false, false),
            field("kind", Some(IndexKind::Text), false, false),
            field("tags", Some(IndexKind::Text), true, false),
            field("mail", Some(IndexKind::Text), false, true),
            field("body", None, false, true),
            field("meta.score", Some(IndexKind::Number), false, false),
        ]
    );
    assert!(plan.fields("folder").is_empty());
}

#[laravel::test]
async fn ac_index_02_text_rows_hold_the_value_and_its_sort_key() {
    let app = lab::base_app().await;

    let rows = index_rows(&app, "oxleaf_index_text", "lab.a", "lab-en", "draft").await;

    let rows: BTreeSet<(String, i64, String, String)> = rows
        .iter()
        .map(|row| {
            (
                row["field"].as_str().expect("field").to_owned(),
                row["ord"].as_i64().expect("ord"),
                row["value"].as_str().expect("value").to_owned(),
                row["sort_key"].as_str().expect("sort key").to_owned(),
            )
        })
        .collect();
    let expected: BTreeSet<(String, i64, String, String)> = [
        ("code", 0, "A-1", "a 1"),
        ("kind", 0, "a", "a"),
        ("tags", 0, "x", "x"),
        ("tags", 1, "y", "y"),
        ("mail", 0, "alpha@lab.test", "alpha lab test"),
    ]
    .into_iter()
    .map(|(field, ord, value, key)| (field.to_owned(), ord, value.to_owned(), key.to_owned()))
    .collect();
    assert_eq!(rows, expected);
}

#[laravel::test]
async fn ac_index_03_numbers_booleans_and_times_have_their_own_tables() {
    let app = lab::base_app().await;

    let number = index_rows(&app, "oxleaf_index_number", "lab.a", "lab-en", "draft").await;
    let flags = index_rows(&app, "oxleaf_index_bool", "lab.a", "lab-en", "draft").await;
    let times = index_rows(&app, "oxleaf_index_datetime", "lab.a", "lab-en", "draft").await;

    let mut number = pairs(&number);
    number.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        number,
        [
            ("meta.score".to_owned(), json!(10.0)),
            ("rank".to_owned(), json!(3.0))
        ]
    );
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0]["field"], "flag");
    assert!(boolean(&flags[0]["value"]));
    assert_eq!(
        pairs(&times),
        [("seen_at".to_owned(), json!("2026-11-03T10:00:00.000Z"))]
    );
}

#[laravel::test]
async fn ac_index_04_a_missing_field_is_indexed_with_its_default() {
    let app = lab::base_app().await;

    let flags = index_rows(&app, "oxleaf_index_bool", "lab.c", "lab-en", "draft").await;
    let mut fields = BTreeSet::new();
    for table in INDEX_TABLES {
        for row in index_rows(&app, table, "lab.c", "lab-en", "draft").await {
            fields.insert(row["field"].as_str().expect("field").to_owned());
        }
    }

    assert_eq!(flags.len(), 1, "{flags:?}");
    assert_eq!(flags[0]["field"], "flag");
    assert!(!boolean(&flags[0]["value"]));
    for absent in ["seen_at", "kind", "tags", "mail"] {
        assert!(!fields.contains(absent), "{absent} has a row: {fields:?}");
    }
    // What lab.c has: its code, its rank and the default flag.
    assert_eq!(
        fields,
        ["code", "flag", "rank"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    );
}

#[laravel::test]
async fn ac_index_05_draft_rows_follow_the_working_draft_and_live_rows_the_live_version() {
    let app = lab::base_app().await;

    let draft = index_rows(&app, "oxleaf_index_number", "lab.d", "lab-en", "draft").await;
    let live = index_rows(&app, "oxleaf_index_number", "lab.d", "lab-en", "live").await;

    assert_eq!(pairs(&draft), [("rank".to_owned(), json!(5.0))]);
    assert_eq!(pairs(&live), [("rank".to_owned(), json!(2.0))]);
}

#[laravel::test]
async fn ac_index_06_publish_replaces_the_live_rows() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let mut tx = storage.begin().await.expect("a transaction");
    tx.publish(id("lab.d"), "lab-en", PublishFrom::Draft, lab::stamp())
        .await
        .expect("published");
    tx.commit().await.expect("committed");

    let live = index_rows(&app, "oxleaf_index_number", "lab.d", "lab-en", "live").await;
    assert_eq!(pairs(&live), [("rank".to_owned(), json!(5.0))]);
    let draft = index_rows(&app, "oxleaf_index_number", "lab.d", "lab-en", "draft").await;
    assert_eq!(pairs(&draft), [("rank".to_owned(), json!(5.0))]);
}

#[laravel::test]
async fn ac_index_07_unpublish_deletes_the_live_rows_and_keeps_the_draft_rows() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut draft_before = Vec::new();
    for table in INDEX_TABLES {
        draft_before.push(index_rows(&app, table, "lab.b", "lab-en", "draft").await);
    }
    let live_before = index_rows(&app, "oxleaf_index_text", "lab.b", "lab-en", "live").await;
    assert!(!live_before.is_empty(), "lab.b has live rows before");

    let mut tx = storage.begin().await.expect("a transaction");
    tx.unpublish(id("lab.b"), "lab-en", lab::stamp())
        .await
        .expect("unpublished");
    tx.commit().await.expect("committed");

    let mut draft_after = Vec::new();
    for table in INDEX_TABLES {
        let live = app
            .database()
            .query(
                &format!("SELECT field FROM {table} WHERE leaf_id = $1 AND variant = 'live'"),
                &[json!(id("lab.b").to_string())],
            )
            .await;
        assert!(live.is_empty(), "{table} still has live rows: {live:?}");
        draft_after.push(index_rows(&app, table, "lab.b", "lab-en", "draft").await);
    }
    assert_eq!(draft_after, draft_before);
}

#[laravel::test]
async fn ac_index_09_a_value_of_another_type_or_an_empty_string_gives_no_row() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        id("lab.c"),
        "lab-en",
        unchecked(
            "charlie",
            json!({ "title": "Charlie", "code": "", "rank": "abc", "seen_at": "not a date" }),
        ),
    )
    .await
    .expect("the write succeeds");
    tx.commit().await.expect("committed");

    for table in INDEX_TABLES {
        let rows = app
            .database()
            .query(
                &format!(
                    "SELECT field FROM {table} WHERE leaf_id = $1 AND variant = 'draft' \
                     AND field IN ('rank', 'seen_at', 'code')"
                ),
                &[json!(id("lab.c").to_string())],
            )
            .await;
        assert!(rows.is_empty(), "{table}: {rows:?}");
    }
    // The flag still has its default row: the write did go through extraction.
    let flags = index_rows(&app, "oxleaf_index_bool", "lab.c", "lab-en", "draft").await;
    assert_eq!(flags.len(), 1);
}

#[laravel::test]
async fn ac_index_11_fields_without_indexed_have_no_rows() {
    let app = lab::base_app().await;

    let mut fields = BTreeSet::new();
    for table in INDEX_TABLES {
        for row in app
            .database()
            .query(&format!("SELECT DISTINCT field FROM {table}"), &[])
            .await
        {
            fields.insert(row["field"].as_str().expect("field").to_owned());
        }
    }

    for field in ["note", "body", "title", "owner", "picture"] {
        assert!(!fields.contains(field), "{field} has rows: {fields:?}");
    }
    // The tables are not empty: every indexed key of Lab/base is there.
    assert_eq!(
        fields,
        [
            "code",
            "flag",
            "kind",
            "mail",
            "meta.score",
            "rank",
            "seen_at",
            "tags",
            "value"
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    );
}

#[laravel::test]
async fn ac_index_12_an_empty_database_has_every_scope_current() {
    let app = lab_app().await;
    let storage = app.storage();

    let status = storage.index_status().await.expect("the status");

    assert!(status.stale_content_types.is_empty(), "{status:?}");
    assert!(!status.site_layout_stale);
    let scopes: Vec<String> = app
        .database()
        .query("SELECT scope FROM oxleaf_index_state ORDER BY scope", &[])
        .await
        .iter()
        .map(|row| row["scope"].as_str().expect("scope").to_owned())
        .collect();
    assert_eq!(scopes, ["*", "datum", "folder", "item"]);
}

#[laravel::test]
async fn lab_base_and_the_ux_seed_load_with_nothing_stale() {
    let lab = lab::base_app().await;
    let ux = TestApp::fixture(Fixture::Ux).await;

    for app in [&lab, &ux] {
        let status = app.storage().index_status().await.expect("the status");
        assert!(status.stale_content_types.is_empty(), "{status:?}");
        assert!(!status.site_layout_stale);
    }
    // Every scope got its row before its first leaf existed.
    assert_eq!(lab.database().count("oxleaf_index_state").await, 4);
    let schema = ux.resolve::<SchemaDescription>();
    assert_eq!(
        ux.database().count("oxleaf_index_state").await,
        u64::try_from(schema.content_types().len() + 1).expect("a count")
    );
}

#[laravel::test]
async fn another_schema_over_the_same_content_finds_its_changed_scopes_stale() {
    let base = lab::base_app().await;
    let store = base.store();
    let leaves = base.database().count("oxleaf_leaves").await;

    let v2 = TestApp::builder()
        .configure(lab::configure_v2)
        .reuse(&store)
        .build()
        .await;
    let status = v2.storage().index_status().await.expect("the status");
    assert_eq!(status.stale_content_types, ["item"]);
    assert!(!status.site_layout_stale);
    // The same content: reuse copied nothing and loaded no seed.
    assert_eq!(v2.database().count("oxleaf_leaves").await, leaves);
    let head = v2
        .storage()
        .head(id("lab.a"), "lab-en")
        .await
        .expect("head")
        .expect("lab.a");
    assert_eq!(head.title, "Alpha");

    let sites4 = TestApp::builder()
        .configure(lab::configure_sites4)
        .reuse(&store)
        .build()
        .await;
    let status = sites4.storage().index_status().await.expect("the status");
    assert!(status.stale_content_types.is_empty(), "{status:?}");
    assert!(status.site_layout_stale);

    // The first app still reads the content and finds nothing stale.
    let status = base.storage().index_status().await.expect("the status");
    assert!(status.stale_content_types.is_empty() && !status.site_layout_stale);
}

#[laravel::test]
async fn a_fingerprint_changes_with_the_indexed_fields_and_nothing_else() {
    let lab = TestApp::builder().configure(lab::configure).build().await;
    let v2 = TestApp::builder()
        .configure(lab::configure_v2)
        .build()
        .await;

    let lab = IndexPlan::from_schema(&lab.resolve::<SchemaDescription>());
    let v2 = IndexPlan::from_schema(&v2.resolve::<SchemaDescription>());

    assert_eq!(INDEX_PLAN_VERSION, 1);
    assert_ne!(lab.fingerprint("item"), v2.fingerprint("item"));
    assert_eq!(lab.fingerprint("folder"), v2.fingerprint("folder"));
    assert_eq!(lab.fingerprint("datum"), v2.fingerprint("datum"));
    assert_ne!(lab.fingerprint("folder"), lab.fingerprint("datum"));
    assert_eq!(lab.fingerprint("item").len(), 64);
    let note = v2
        .fields("item")
        .iter()
        .find(|field| field.key == "note")
        .expect("note is indexed in LabV2");
    assert_eq!(note.kind, Some(IndexKind::Text));
    assert!(note.searchable);
}

/// The search documents of a leaf as (site, title key, updated at), ordered by site.
async fn leaf_documents(app: &TestApp, leaf: &str) -> Vec<(String, String, String)> {
    app.database()
        .query(
            "SELECT site, title_key, updated_at FROM oxleaf_search_docs \
             WHERE kind = 'leaf' AND leaf_id = $1 ORDER BY site",
            &[json!(id(leaf).to_string())],
        )
        .await
        .iter()
        .map(|row| {
            (
                row["site"].as_str().expect("site").to_owned(),
                row["title_key"].as_str().expect("title key").to_owned(),
                row["updated_at"].as_str().expect("time").to_owned(),
            )
        })
        .collect()
}

/// The token strings of a search document: (title, text, extra) on SQLite; the lexemes of the
/// three `tsvector`s on Postgres, which hold each token once in code point order.
async fn document_tokens(app: &TestApp, doc_key: &str) -> (String, String, String) {
    let sql = match app.db() {
        Db::Sqlite => {
            "SELECT s.c_title AS title, s.c_text AS text, s.c_extra AS extra FROM oxleaf_search s \
             JOIN oxleaf_search_docs d ON d.id = s.rowid WHERE d.doc_key = $1"
        }
        Db::Postgres => {
            "SELECT array_to_string(tsvector_to_array(s.title_tsv), ' ') AS title, \
             array_to_string(tsvector_to_array(s.text_tsv), ' ') AS text, \
             array_to_string(tsvector_to_array(s.extra_tsv), ' ') AS extra FROM oxleaf_search s \
             JOIN oxleaf_search_docs d ON d.id = s.doc_id WHERE d.doc_key = $1"
        }
    };
    let rows = app.database().query(sql, &[json!(doc_key)]).await;
    assert_eq!(rows.len(), 1, "one full-text row for {doc_key}");
    let column = |name: &str| rows[0][name].as_str().expect("tokens").to_owned();
    (column("title"), column("text"), column("extra"))
}

/// Tokens as a set, for a comparison that holds on both databases.
fn token_set(tokens: &str) -> BTreeSet<String> {
    tokens
        .split(' ')
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

#[laravel::test]
async fn every_localization_and_placeholder_has_a_search_document() {
    let app = lab::base_app().await;

    assert_eq!(app.database().count("oxleaf_search_docs").await, 22);
    assert_eq!(app.database().count("oxleaf_search").await, 22);
    let key = |site: &str, leaf: &str| format!("leaf:{}:{site}", id(leaf));

    // lab.a: its title in the title column, the searchable indexed values (code, mail, body) in
    // schema field order in the text column; the placeholder on lab-de carries the display title.
    let a = leaf_documents(&app, "lab.a").await;
    let at = "2026-12-01T12:00:00.000Z".to_owned();
    assert_eq!(
        a,
        [
            ("lab-de".to_owned(), "alpha".to_owned(), at.clone()),
            ("lab-en".to_owned(), "alpha".to_owned(), at.clone()),
            ("lab-nl".to_owned(), "alfa".to_owned(), at.clone()),
        ]
    );
    let (title, text, extra) = document_tokens(&app, &key("lab-en", "lab.a")).await;
    assert_eq!(token_set(&title), token_set("alpha"));
    assert_eq!(
        token_set(&text),
        token_set("a 1 alpha lab test quick brown fox")
    );
    assert_eq!(extra, "");
    if app.db() == Db::Sqlite {
        assert_eq!(text, "a 1 alpha lab test quick brown fox");
    }
    let (title, text, _) = document_tokens(&app, &key("lab-de", "lab.a")).await;
    assert_eq!((title.as_str(), text.as_str()), ("alpha", ""));
    // lab.d: the working draft's title, not the live version's.
    let (title, _, _) = document_tokens(&app, &key("lab-en", "lab.d")).await;
    assert_eq!(token_set(&title), token_set("echo two"));
    assert_eq!(leaf_documents(&app, "lab.d").await[1].1, "echo two");
    // The datum's indexed `value` is text: searchable.
    let (title, text, _) = document_tokens(&app, &key("lab-en", "lab.conf")).await;
    assert_eq!((title.as_str(), text.as_str()), ("config", "v1"));
}

#[laravel::test]
async fn an_unchanged_save_keeps_the_rows_and_moves_only_the_documents_time() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let rows_before = all_index_rows(&app, "lab.a").await;
    let relations = "SELECT count(*) AS n FROM oxleaf_relations WHERE source_leaf_id = $1";
    let relations_before = app
        .database()
        .query(relations, &[json!(id("lab.a").to_string())])
        .await;

    let mut fields = lab::fields("lab.a", "lab-en");
    fields["note"] = json!("only the note changes");
    let mut tx = storage.begin().await.expect("a transaction");
    let before = storage.statements_executed();
    tx.write_draft(
        id("lab.a"),
        "lab-en",
        DraftWrite {
            expected: None,
            document: document("alpha", fields),
            stamp: stamp_at("2026-12-01T12:30:00Z"),
        },
    )
    .await
    .expect("written");
    let statements = storage.statements_executed() - before;
    tx.commit().await.expect("committed");

    assert_eq!(
        statements, 3,
        "the update, the copy and the documents' time"
    );
    assert_eq!(all_index_rows(&app, "lab.a").await, rows_before);
    assert_eq!(
        app.database()
            .query(relations, &[json!(id("lab.a").to_string())])
            .await,
        relations_before
    );
    // The localization's own document and the placeholder whose fallback it is follow the
    // working draft's time; lab-nl has its own localization and keeps its time.
    let later = "2026-12-01T12:30:00.000Z".to_owned();
    let at = "2026-12-01T12:00:00.000Z".to_owned();
    assert_eq!(
        leaf_documents(&app, "lab.a").await,
        [
            ("lab-de".to_owned(), "alpha".to_owned(), later.clone()),
            ("lab-en".to_owned(), "alpha".to_owned(), later),
            ("lab-nl".to_owned(), "alfa".to_owned(), at),
        ]
    );
}

#[laravel::test]
async fn a_changed_title_rewrites_the_rows_and_the_placeholders_documents() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let mut fields = lab::fields("lab.b", "lab-en");
    fields["title"] = json!("Bravo Zulu");
    fields["code"] = json!("Z-9");
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        id("lab.b"),
        "lab-en",
        DraftWrite {
            expected: None,
            document: document("bravo", fields),
            stamp: stamp_at("2026-12-01T12:05:00Z"),
        },
    )
    .await
    .expect("written");
    tx.commit().await.expect("committed");

    let at = "2026-12-01T12:05:00.000Z".to_owned();
    assert_eq!(
        leaf_documents(&app, "lab.b").await,
        [
            ("lab-de".to_owned(), "bravo zulu".to_owned(), at.clone()),
            ("lab-en".to_owned(), "bravo zulu".to_owned(), at.clone()),
            ("lab-nl".to_owned(), "bravo zulu".to_owned(), at),
        ]
    );
    let key = |site: &str| format!("leaf:{}:{site}", id("lab.b"));
    let (title, text, _) = document_tokens(&app, &key("lab-en")).await;
    assert_eq!(token_set(&title), token_set("bravo zulu"));
    assert_eq!(token_set(&text), token_set("z 9"));
    let (title, text, _) = document_tokens(&app, &key("lab-nl")).await;
    assert_eq!(
        (token_set(&title), text),
        (token_set("bravo zulu"), String::new())
    );
    let code = index_rows(&app, "oxleaf_index_text", "lab.b", "lab-en", "draft").await;
    assert!(
        code.iter()
            .any(|row| row["field"] == "code" && row["value"] == "Z-9" && row["sort_key"] == "z 9")
    );
    // The live version keeps its rows.
    let live = index_rows(&app, "oxleaf_index_text", "lab.b", "lab-en", "live").await;
    assert!(
        live.iter()
            .any(|row| row["field"] == "code" && row["value"] == "B-2")
    );
}

#[laravel::test]
async fn asset_documents_are_put_replaced_and_removed() {
    let app = lab_app().await;
    let storage = app.storage();
    let asset = AssetId::from_uuid(fixture_id("lab.asset1")).expect("never nil");
    let key = format!("asset:{asset}");

    let mut tx = storage.begin().await.expect("a transaction");
    tx.put_asset_doc(AssetSearchDoc {
        asset,
        filename: "hero-mountains.jpg".to_owned(),
        folder: "images/heroes".to_owned(),
        texts: vec![
            "Mountains at dawn".to_owned(),
            String::new(),
            "Bergen bij dageraad".to_owned(),
        ],
        updated_at: "2026-12-01T12:00:00.123456Z".parse().expect("a time"),
    })
    .await
    .expect("put");
    tx.commit().await.expect("committed");

    let docs = app
        .database()
        .query(
            "SELECT kind, leaf_id, site, asset_id, title_key, updated_at FROM oxleaf_search_docs \
             WHERE doc_key = $1",
            &[json!(key)],
        )
        .await;
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0]["kind"], "asset");
    assert_eq!(docs[0]["leaf_id"], Value::Null);
    assert_eq!(docs[0]["site"], Value::Null);
    assert_eq!(docs[0]["asset_id"], json!(asset.to_string()));
    assert_eq!(docs[0]["title_key"], "hero mountains jpg");
    assert_eq!(docs[0]["updated_at"], "2026-12-01T12:00:00.123Z");
    let (title, text, extra) = document_tokens(&app, &key).await;
    assert_eq!(token_set(&title), token_set("hero mountains jpg"));
    assert_eq!(
        token_set(&text),
        token_set("mountains at dawn bergen bij dageraad")
    );
    assert_eq!(token_set(&extra), token_set("images heroes"));

    // Put again: replaced in place; then removed, twice.
    let mut tx = storage.begin().await.expect("a transaction");
    tx.put_asset_doc(AssetSearchDoc {
        asset,
        filename: "desk.png".to_owned(),
        folder: String::new(),
        texts: Vec::new(),
        updated_at: "2026-12-01T13:00:00Z".parse().expect("a time"),
    })
    .await
    .expect("put again");
    tx.commit().await.expect("committed");
    let (title, text, extra) = document_tokens(&app, &key).await;
    assert_eq!(
        (title.as_str(), text.as_str(), extra.as_str()),
        ("desk png", "", "")
    );
    assert_eq!(app.database().count("oxleaf_search_docs").await, 1);

    let mut tx = storage.begin().await.expect("a transaction");
    tx.remove_asset_doc(asset).await.expect("removed");
    tx.remove_asset_doc(asset)
        .await
        .expect("no error when absent");
    tx.commit().await.expect("committed");
    assert_eq!(app.database().count("oxleaf_search_docs").await, 0);
    assert_eq!(app.database().count("oxleaf_search").await, 0);
}

/// Titles in the scripts the search engines must tokenize.
const SCRIPTS: [&str; 6] = [
    "Écho Straße Ærø",
    "Καλημέρα κόσμε",
    "Привет, мир!",
    "שָׁלוֹם עולם",
    "مَرْحَبًا بالعالم ١٢٣",
    "你好世界 東京 カタカナ 한국어",
];

/// The tokens the full-text engine holds for the title column of a document: through FTS5's
/// vocabulary on SQLite, the lexemes of `title_tsv` on Postgres.
async fn engine_title_tokens(app: &TestApp, doc_key: &str) -> BTreeSet<String> {
    let rows = match app.db() {
        Db::Sqlite => {
            app.database()
                .query(
                    "CREATE VIRTUAL TABLE IF NOT EXISTS probe_vocab \
                     USING fts5vocab(oxleaf_search, 'instance')",
                    &[],
                )
                .await;
            app.database()
                .query(
                    "SELECT v.term AS token FROM probe_vocab v \
                     JOIN oxleaf_search_docs d ON d.id = v.doc \
                     WHERE d.doc_key = $1 AND v.col = 'c_title'",
                    &[json!(doc_key)],
                )
                .await
        }
        Db::Postgres => {
            app.database()
                .query(
                    "SELECT unnest(tsvector_to_array(s.title_tsv)) AS token FROM oxleaf_search s \
                     JOIN oxleaf_search_docs d ON d.id = s.doc_id WHERE d.doc_key = $1",
                    &[json!(doc_key)],
                )
                .await
        }
    };
    rows.iter()
        .map(|row| row["token"].as_str().expect("token").to_owned())
        .collect()
}

/// Whether the engine finds the document by a prefix term on its title column.
async fn engine_finds(app: &TestApp, doc_key: &str, prefix: &str) -> bool {
    let rows = match app.db() {
        Db::Sqlite => {
            app.database()
                .query(
                    "SELECT d.doc_key FROM oxleaf_search s JOIN oxleaf_search_docs d \
                     ON d.id = s.rowid WHERE oxleaf_search MATCH $1 AND d.doc_key = $2",
                    &[
                        json!(format!("{{c_title}} : \"{prefix}\"*")),
                        json!(doc_key),
                    ],
                )
                .await
        }
        Db::Postgres => {
            app.database()
                .query(
                    "SELECT d.doc_key FROM oxleaf_search s JOIN oxleaf_search_docs d \
                     ON d.id = s.doc_id WHERE s.title_tsv @@ CAST($1 AS tsquery) \
                     AND d.doc_key = $2",
                    &[json!(format!("'{prefix}':*")), json!(doc_key)],
                )
                .await
        }
    };
    !rows.is_empty()
}

/// SQLite (FTS5's `unicode61` keeps every token of storage's tokenizer whole) and Postgres
/// (`array_to_tsvector`, `string_to_array` and a cast to `tsquery`): the engine holds exactly
/// storage's tokens and finds each by its first character as a prefix term.
#[laravel::test]
async fn the_engine_keeps_storages_tokens_whole_in_every_script() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let key = format!("leaf:{}:lab-en", id("lab.c"));

    for title in SCRIPTS {
        let mut tx: Tx = storage.begin().await.expect("a transaction");
        tx.write_draft(
            id("lab.c"),
            "lab-en",
            unchecked("charlie", json!({ "title": title })),
        )
        .await
        .expect("written");
        tx.commit().await.expect("committed");

        let tokens: BTreeSet<String> = oxleaf::search::tokens(title).into_iter().collect();
        assert!(tokens.len() >= 2, "{title}: {tokens:?}");
        assert_eq!(engine_title_tokens(&app, &key).await, tokens, "{title}");
        for token in &tokens {
            let first: String = token.chars().take(1).collect();
            assert!(engine_finds(&app, &key, token).await, "{title}: {token}");
            assert!(engine_finds(&app, &key, &first).await, "{title}: {first}");
        }
        assert!(!engine_finds(&app, &key, "zzz").await, "{title}");
    }
}

// These checks pin the results of a builder query on its data form, the `QuerySpec` it produces
// ("the working-draft query on `Item` for `lab-en`" restricts to `content_types: ["item"]`).

/// The data form of `leaves().site(site)`: published reads, no restriction, ordered by position.
fn leaves_query(site: &str, variant: Variant) -> QuerySpec {
    QuerySpec {
        site: Some(site.to_owned()),
        variant,
        include_absent: false,
        content_types: None,
        ids: None,
        tree: None,
        scope: ReadScope::all(),
        filters: Vec::new(),
        statuses: None,
        matching: None,
        order: Vec::new(),
        limit: None,
        offset: 0,
        load: Load::Summaries,
        child_count: false,
        values: Vec::new(),
    }
}

/// The data form of `Leaf::<Item>::query().site("lab-en")`, published or working draft.
fn items(variant: Variant) -> QuerySpec {
    QuerySpec {
        content_types: Some(vec!["item".to_owned()]),
        ..leaves_query("lab-en", variant)
    }
}

/// `items` with filters.
fn items_where(variant: Variant, filters: Vec<Filter>) -> QuerySpec {
    QuerySpec {
        filters,
        ..items(variant)
    }
}

/// `items` with order keys (`-key` descending).
fn items_by(variant: Variant, keys: &[&str]) -> QuerySpec {
    QuerySpec {
        order: keys.iter().map(|key| order(key)).collect(),
        ..items(variant)
    }
}

/// An order key in the string form of `order_by`: `key` ascending, `-key` descending.
fn order(key: &str) -> OrderKey {
    match key.strip_prefix('-') {
        Some(key) => OrderKey {
            by: OrderBy::Key(key.to_owned()),
            descending: true,
        },
        None => OrderKey {
            by: OrderBy::Key(key.to_owned()),
            descending: false,
        },
    }
}

fn eq(key: &str, value: impl Into<IndexValue>) -> Filter {
    Filter::Eq(key.to_owned(), value.into())
}

fn at(text: &str) -> laravel::time::Timestamp {
    text.parse().expect("a time")
}

/// The `Lab/base` names of summaries, in their order.
fn lab_names(summaries: &[LeafSummary]) -> Vec<&'static str> {
    summaries
        .iter()
        .map(|summary| {
            lab::LEAVES
                .into_iter()
                .find(|name| id(name) == summary.id)
                .unwrap_or("?")
        })
        .collect()
}

/// The names of what a query finds.
async fn found(read: &dyn StorageRead, spec: &QuerySpec) -> Vec<&'static str> {
    let found = read
        .find(spec)
        .await
        .unwrap_or_else(|error| panic!("{spec:?}: {error}"));
    lab_names(&found.summaries)
}

/// The error a query fails with.
async fn refused(read: &dyn StorageRead, spec: &QuerySpec) -> StorageError {
    match read.find(spec).await {
        Ok(found) => panic!("{spec:?} found {:?}", lab_names(&found.summaries)),
        Err(error) => error,
    }
}

/// Writes the working draft of a `Lab/base` leaf on `lab-en`: its stored working draft with the
/// fields `changes` set, unchecked, committed.
async fn change_draft(app: &TestApp, leaf: &str, changes: Value) {
    let storage = app.storage();
    let stored = storage
        .load(id(leaf), "lab-en", Variant::Draft)
        .await
        .expect("loaded")
        .expect("a working draft");
    let mut document = stored.document;
    let Value::Object(changes) = changes else {
        panic!("changes are an object")
    };
    document.fields.extend(changes);
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        id(leaf),
        "lab-en",
        DraftWrite {
            expected: None,
            document,
            stamp: lab::stamp(),
        },
    )
    .await
    .expect("written");
    tx.commit().await.expect("committed");
}

/// A leaf search with `ReadScope::all()`, no content types, no placeholders and `limit` 50.
fn search(q: &str, sites: &[&str]) -> LeafSearch {
    LeafSearch {
        q: q.to_owned(),
        sites: sites.iter().map(|site| (*site).to_owned()).collect(),
        scope: ReadScope::all(),
        content_types: None,
        include_absent: false,
        limit: 50,
        offset: 0,
    }
}

async fn hits(read: &dyn StorageRead, spec: &LeafSearch) -> SearchPage<LeafHit> {
    read.search_leaves(spec)
        .await
        .unwrap_or_else(|error| panic!("{spec:?}: {error}"))
}

/// The hits of a search on `Lab/base` as (name, site, tier).
async fn lab_hits(
    read: &dyn StorageRead,
    spec: &LeafSearch,
) -> Vec<(&'static str, String, MatchTier)> {
    let page = hits(read, spec).await;
    let names = lab_names(
        &page
            .items
            .iter()
            .map(|hit| hit.leaf.clone())
            .collect::<Vec<_>>(),
    );
    names
        .into_iter()
        .zip(page.items)
        .map(|(name, hit)| (name, hit.leaf.site, hit.tier))
        .collect()
}

fn ux_leaf(app: &TestApp, name: &str) -> LeafId {
    LeafId::from_uuid(app.id(name)).expect("a fixture id is never nil")
}

#[laravel::test]
async fn ac_index_08_a_query_through_the_tx_reads_its_own_working_draft() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let spec = items_where(Variant::Draft, vec![eq("rank", 42)]);
    assert!(found(&*storage, &spec).await.is_empty());

    let mut tx = storage.begin().await.expect("a transaction");
    let mut fields = lab::fields("lab.c", "lab-en");
    fields["rank"] = json!(42);
    tx.write_draft(id("lab.c"), "lab-en", unchecked("charlie", fields))
        .await
        .expect("written");

    assert_eq!(found(&tx, &spec).await, ["lab.c"]);
    // The handle sees only committed state.
    assert!(found(&*storage, &spec).await.is_empty());
    tx.rollback().await.expect("rolled back");
}

#[laravel::test]
async fn ac_index_10_a_long_text_value_is_cut_and_a_filter_value_the_same_way() {
    let app = lab::base_app().await;
    let long = "a".repeat(300);
    change_draft(&app, "lab.c", json!({ "code": long })).await;

    let rows = index_rows(&app, "oxleaf_index_text", "lab.c", "lab-en", "draft").await;
    let code = rows
        .iter()
        .find(|row| row["field"] == "code")
        .expect("a code row");
    let value = code["value"].as_str().expect("a value");
    assert_eq!(value.chars().count(), 255);
    assert_eq!(value, "a".repeat(255));

    let storage = app.storage();
    let spec = items_where(Variant::Draft, vec![eq("code", long.as_str())]);
    assert_eq!(found(&*storage, &spec).await, ["lab.c"]);
}

#[laravel::test]
async fn ac_index_13_a_stale_content_type_refuses_queries_on_its_index_keys() {
    let base = lab::base_app().await;
    let store = base.store();
    let app = TestApp::builder()
        .configure(lab::configure_v2)
        .reuse(&store)
        .build()
        .await;
    let storage = app.storage();

    let status = storage.index_status().await.expect("the status");
    assert_eq!(status.stale_content_types, ["item"]);

    let stale = StorageError::Query(QueryError::IndexStale {
        content_type: "item".to_owned(),
    });
    for filter in [eq("note", "hidden words"), eq("rank", 3)] {
        let spec = items_where(Variant::Draft, vec![filter]);
        assert_eq!(refused(&*storage, &spec).await, stale, "{spec:?}");
        assert_eq!(storage.count(&spec).await, Err(stale.clone()), "{spec:?}");
    }
}

/// The results of AC-QUERY-08: an order by a number, published and working draft.
#[laravel::test]
async fn an_order_by_a_number_reads_the_rows_of_the_variant() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let published = found(&*storage, &items_by(Variant::Live, &["rank"])).await;
    let draft = found(&*storage, &items_by(Variant::Draft, &["rank"])).await;

    assert_eq!(published, ["lab.b", "lab.d", "lab.a"]);
    assert_eq!(draft, ["lab.b", "lab.c", "lab.a", "lab.d"]);
}

/// The results of AC-QUERY-09: a missing value is last in both directions.
#[laravel::test]
async fn a_missing_value_is_last_in_both_directions() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let ascending = found(&*storage, &items_by(Variant::Draft, &["seen_at"])).await;
    let descending = found(&*storage, &items_by(Variant::Draft, &["-seen_at"])).await;

    assert_eq!(ascending, ["lab.b", "lab.d", "lab.a", "lab.c"]);
    assert_eq!(descending, ["lab.a", "lab.d", "lab.b", "lab.c"]);
}

/// The results of AC-QUERY-10: number filters, working draft and published.
#[laravel::test]
async fn number_filters_compare_the_rows_of_the_variant() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let gt = Filter::Gt("rank".to_owned(), 2.into());
    let between = Filter::Between("rank".to_owned(), 2.into(), 3.into());

    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![gt.clone()])).await,
        ["lab.a", "lab.d"]
    );
    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![between])).await,
        ["lab.a", "lab.c"]
    );
    assert_eq!(
        found(&*storage, &items_where(Variant::Live, vec![gt])).await,
        ["lab.a"]
    );
    let ranges = [
        (
            Filter::Gte("rank".to_owned(), 3.into()),
            vec!["lab.a", "lab.d"],
        ),
        (Filter::Lt("rank".to_owned(), 2.into()), vec!["lab.b"]),
        (
            Filter::Lte("rank".to_owned(), 2.into()),
            vec!["lab.b", "lab.c"],
        ),
        (
            Filter::In("rank".to_owned(), vec![1.into(), 5.into()]),
            vec!["lab.b", "lab.d"],
        ),
        (Filter::In("rank".to_owned(), Vec::new()), vec![]),
    ];
    for (filter, expected) in ranges {
        let spec = items_where(Variant::Draft, vec![filter]);
        assert_eq!(found(&*storage, &spec).await, expected, "{spec:?}");
    }
}

/// The results of AC-QUERY-11: a boolean filter sees the default.
#[laravel::test]
async fn a_boolean_filter_sees_the_default() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let off = found(
        &*storage,
        &items_where(Variant::Draft, vec![eq("flag", false)]),
    )
    .await;
    let on = found(
        &*storage,
        &items_where(Variant::Draft, vec![eq("flag", true)]),
    )
    .await;

    assert_eq!(off, ["lab.b", "lab.c", "lab.d"]);
    assert_eq!(on, ["lab.a"]);
}

/// The results of AC-QUERY-12: select and multi-select filters; a leaf appears once.
#[laravel::test]
async fn select_and_multi_select_filters_match_any_value_once() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let queries = [
        (eq("kind", "a"), vec!["lab.a", "lab.d"]),
        (
            Filter::In("kind".to_owned(), vec!["b".into(), "c".into()]),
            vec!["lab.b"],
        ),
        (eq("tags", "y"), vec!["lab.a"]),
        (
            Filter::In("tags".to_owned(), vec!["z".into(), "y".into()]),
            vec!["lab.a", "lab.b"],
        ),
        // lab.a holds both x and y: still one row.
        (
            Filter::In("tags".to_owned(), vec!["x".into(), "y".into()]),
            vec!["lab.a"],
        ),
    ];
    for (filter, expected) in queries {
        let spec = items_where(Variant::Draft, vec![filter]);
        assert_eq!(found(&*storage, &spec).await, expected, "{spec:?}");
    }
}

/// The results of AC-QUERY-13: text compares exactly and orders by its sort key.
#[laravel::test]
async fn text_compares_exactly_and_orders_by_its_sort_key() {
    let app = lab::base_app().await;
    let storage = app.storage();

    assert_eq!(
        found(
            &*storage,
            &items_where(Variant::Draft, vec![eq("code", "c-3")])
        )
        .await,
        ["lab.c"]
    );
    assert!(
        found(
            &*storage,
            &items_where(Variant::Draft, vec![eq("code", "C-3")])
        )
        .await
        .is_empty()
    );
    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["code"])).await,
        ["lab.a", "lab.b", "lab.c", "lab.d"]
    );
    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["-code"])).await,
        ["lab.d", "lab.c", "lab.b", "lab.a"]
    );
}

/// The results of AC-QUERY-14: a key inside an embedded struct.
#[laravel::test]
async fn a_key_inside_an_embedded_struct_filters_and_orders() {
    let app = lab::base_app().await;
    let storage = app.storage();

    assert_eq!(
        found(
            &*storage,
            &items_where(Variant::Draft, vec![eq("meta.score", 10)])
        )
        .await,
        ["lab.a"]
    );
    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["-meta.score"])).await,
        ["lab.b", "lab.a", "lab.c", "lab.d"]
    );
}

/// The results of AC-QUERY-15: null and not-null filters.
#[laravel::test]
async fn null_filters_ask_whether_the_document_has_the_value() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let null = Filter::Null("seen_at".to_owned());
    let not_null = Filter::NotNull("seen_at".to_owned());

    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![null])).await,
        ["lab.c"]
    );
    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![not_null])).await,
        ["lab.a", "lab.b", "lab.d"]
    );
}

/// The results of AC-QUERY-19: relation and asset filters read the relation index of the
/// variant, whether or not the field is indexed.
#[laravel::test]
async fn relation_filters_read_the_relation_index_of_the_variant() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let rel = |key: &str, target: &str| Filter::Rel {
        field: Some(key.to_owned()),
        targets: vec![id(target)],
    };

    assert_eq!(
        found(
            &*storage,
            &items_where(Variant::Live, vec![rel("owner", "lab.a")])
        )
        .await,
        ["lab.d"]
    );
    assert!(
        found(
            &*storage,
            &items_where(Variant::Draft, vec![rel("owner", "lab.a")])
        )
        .await
        .is_empty()
    );
    assert_eq!(
        found(
            &*storage,
            &items_where(Variant::Draft, vec![rel("friends", "lab.c")])
        )
        .await,
        ["lab.a"]
    );
    assert_eq!(
        found(
            &*storage,
            &items_where(Variant::Draft, vec![rel("more", "lab.c")])
        )
        .await,
        ["lab.a"]
    );
    let picture = Filter::Asset {
        field: Some("picture".to_owned()),
        asset: lab::asset("lab.asset1"),
    };
    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![picture])).await,
        ["lab.a"]
    );
    // Any of several targets, each leaf once.
    let any = Filter::Rel {
        field: Some("friends".to_owned()),
        targets: vec![id("lab.b"), id("lab.c"), id("lab.a")],
    };
    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![any])).await,
        ["lab.a", "lab.d"]
    );
}

/// The results of AC-QUERY-20: a reference anywhere includes blocks, list items and rich text.
#[laravel::test]
async fn a_reference_anywhere_includes_blocks_and_rich_text() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let anywhere = Filter::Rel {
        field: None,
        targets: vec![id("lab.d")],
    };
    let asset = Filter::Asset {
        field: None,
        asset: lab::asset("lab.asset2"),
    };
    let owner = Filter::Rel {
        field: Some("owner".to_owned()),
        targets: vec![id("lab.d")],
    };

    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![anywhere])).await,
        ["lab.a"]
    );
    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![asset])).await,
        ["lab.a"]
    );
    assert!(
        found(&*storage, &items_where(Variant::Draft, vec![owner]))
            .await
            .is_empty()
    );
}

/// Every refused query is refused before a statement runs.
#[laravel::test]
async fn a_query_is_checked_completely_before_any_statement() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let draft = |filters: Vec<Filter>| items_where(Variant::Draft, filters);
    let rel = |key: &str| Filter::Rel {
        field: Some(key.to_owned()),
        targets: vec![id("lab.a")],
    };
    let unknown = |field: &str, content_type: &str| {
        StorageError::Query(QueryError::UnknownField {
            field: field.to_owned(),
            content_type: content_type.to_owned(),
        })
    };
    let not_indexed = |field: &str| {
        StorageError::Query(QueryError::NotIndexed {
            field: field.to_owned(),
            content_type: "item".to_owned(),
        })
    };
    let not_sortable = |field: &str| {
        StorageError::Query(QueryError::NotSortable {
            field: field.to_owned(),
        })
    };
    let mismatch = |error: &StorageError| {
        matches!(error, StorageError::Query(QueryError::TypeMismatch { .. }))
    };
    let invalid = |error: &StorageError| {
        matches!(error, StorageError::Query(QueryError::InvalidQuery { .. }))
    };
    let before = storage.statements_executed();

    // Sites and content types.
    let mut spec = items(Variant::Draft);
    spec.site = None;
    assert_eq!(
        refused(&*storage, &spec).await,
        StorageError::Query(QueryError::SiteRequired)
    );
    spec.site = Some("nowhere".to_owned());
    assert_eq!(
        refused(&*storage, &spec).await,
        StorageError::UnknownSite {
            site: "nowhere".to_owned()
        }
    );
    let mut spec = items(Variant::Draft);
    spec.content_types = Some(vec!["item".to_owned(), "nope".to_owned()]);
    assert_eq!(
        refused(&*storage, &spec).await,
        StorageError::UnknownContentType {
            content_type: "nope".to_owned()
        }
    );

    // Filters (the cases of AC-QUERY-16 and AC-QUERY-17 and more).
    assert_eq!(
        refused(&*storage, &draft(vec![eq("note", "hidden words")])).await,
        not_indexed("note")
    );
    assert_eq!(
        refused(&*storage, &draft(vec![eq("nope", 1)])).await,
        unknown("nope", "item")
    );
    assert!(mismatch(
        &refused(&*storage, &draft(vec![eq("rank", "three")])).await
    ));
    let gt = Filter::Gt("code".to_owned(), "A".into());
    assert!(mismatch(&refused(&*storage, &draft(vec![gt])).await));
    let gt = Filter::Gt("flag".to_owned(), false.into());
    assert!(mismatch(&refused(&*storage, &draft(vec![gt])).await));
    let leaf = Filter::Eq("code".to_owned(), IndexValue::Leaf(id("lab.a")));
    assert!(mismatch(&refused(&*storage, &draft(vec![leaf])).await));
    assert!(mismatch(
        &refused(&*storage, &draft(vec![eq("body", "quick")])).await
    ));
    assert_eq!(
        refused(&*storage, &draft(vec![eq("owner", "x")])).await,
        not_indexed("owner")
    );
    assert_eq!(
        refused(&*storage, &draft(vec![eq("meta.label", "m")])).await,
        not_indexed("meta.label")
    );
    assert_eq!(
        refused(&*storage, &draft(vec![eq("rows.caption", "r1")])).await,
        unknown("rows.caption", "item")
    );
    assert!(mismatch(
        &refused(&*storage, &draft(vec![rel("code")])).await
    ));
    assert_eq!(
        refused(&*storage, &draft(vec![rel("nope")])).await,
        unknown("nope", "item")
    );

    // Order keys.
    assert_eq!(
        refused(&*storage, &items_by(Variant::Draft, &["note"])).await,
        not_indexed("note")
    );
    for key in ["tags", "friends", "picture", "body"] {
        assert_eq!(
            refused(&*storage, &items_by(Variant::Draft, &[key])).await,
            not_sortable(key),
            "{key}"
        );
    }
    assert_eq!(
        refused(&*storage, &items_by(Variant::Draft, &["nope"])).await,
        unknown("nope", "item")
    );
    let four = items_by(Variant::Draft, &["rank", "code", "title", "position"]);
    assert!(invalid(&refused(&*storage, &four).await));

    // Without content types only system keys resolve, and no filter names an index.
    let mut any = leaves_query("lab-en", Variant::Draft);
    any.filters = vec![eq("rank", 3)];
    assert_eq!(refused(&*storage, &any).await, unknown("rank", ""));
    let mut any = leaves_query("lab-en", Variant::Draft);
    any.order = vec![order("rank")];
    assert_eq!(refused(&*storage, &any).await, unknown("rank", ""));
    // Over several content types the key must be indexed in each.
    let mut both = leaves_query("lab-en", Variant::Draft);
    both.content_types = Some(vec!["item".to_owned(), "datum".to_owned()]);
    both.filters = vec![eq("code", "A-1")];
    assert_eq!(refused(&*storage, &both).await, unknown("code", "datum"));

    // Values.
    let mut values = items(Variant::Draft);
    values.values = vec!["note".to_owned()];
    assert_eq!(refused(&*storage, &values).await, not_indexed("note"));
    values.values = vec!["body".to_owned()];
    assert!(mismatch(&refused(&*storage, &values).await));

    // The limits and the rules of the variants.
    let mut ids = items(Variant::Draft);
    ids.ids = Some(vec![id("lab.a"); 1_001]);
    assert!(invalid(&refused(&*storage, &ids).await));
    let many = Filter::In("rank".to_owned(), (0..101).map(IndexValue::from).collect());
    assert!(invalid(&refused(&*storage, &draft(vec![many])).await));
    let mut long = items(Variant::Draft);
    long.matching = Some("a".repeat(201));
    assert!(invalid(&refused(&*storage, &long).await));
    let mut published = items(Variant::Live);
    published.statuses = Some(vec![Status::Draft]);
    assert!(invalid(&refused(&*storage, &published).await));
    let mut published = items(Variant::Live);
    published.matching = Some("alpha".to_owned());
    assert!(invalid(&refused(&*storage, &published).await));
    let mut published = items(Variant::Live);
    published.include_absent = true;
    assert!(invalid(&refused(&*storage, &published).await));
    let mut documents = items(Variant::Draft);
    documents.include_absent = true;
    documents.load = Load::Documents;
    assert!(invalid(&refused(&*storage, &documents).await));

    assert_eq!(storage.statements_executed(), before);
}

/// `count` ignores order, limit and offset, and the terminal.
#[laravel::test]
async fn count_ignores_order_limit_offset_and_the_terminal() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut spec = items_by(Variant::Draft, &["nope", "rank", "code", "title"]);
    spec.limit = Some(1);
    spec.offset = 2;
    spec.load = Load::Documents;
    spec.include_absent = true;
    spec.site = Some("lab-nl".to_owned());

    assert_eq!(storage.count(&spec).await, Ok(4));
    assert_eq!(storage.count(&items(Variant::Draft)).await, Ok(4));
    assert_eq!(storage.count(&items(Variant::Live)).await, Ok(3));
    assert_eq!(
        storage.count(&leaves_query("lab-de", Variant::Draft)).await,
        Ok(1)
    );
}

/// The statement budgets of the reads.
#[laravel::test]
async fn reads_keep_their_statement_budgets() {
    // A fresh boot over `Lab/base`: this app has not read `oxleaf_index_state` yet. The read that
    // decides whether a query may use an index key is storage's bookkeeping and not counted, so
    // the first indexed read keeps its budget too.
    let base = lab::base_app().await;
    let store = base.store();
    let app = TestApp::builder()
        .configure(lab::configure)
        .reuse(&store)
        .build()
        .await;
    let storage = app.storage();
    let mut spend = storage.statements_executed();
    let mut grew = || {
        let now = storage.statements_executed();
        let grew = now - spend;
        spend = now;
        grew
    };

    let mut spec = items_where(Variant::Draft, vec![eq("flag", false)]);
    spec.order = vec![order("-rank"), order("owner")];
    spec.limit = Some(2);
    spec.child_count = true;
    storage.find(&spec).await.expect("summaries");
    assert_eq!(grew(), 1, "a summaries read");
    spec.load = Load::Documents;
    storage.find(&spec).await.expect("documents");
    assert_eq!(grew(), 2, "a document read");
    spec.values = ["tags", "owner", "rank"].map(str::to_owned).to_vec();
    spec.load = Load::Summaries;
    let found = storage.find(&spec).await.expect("summaries with values");
    assert!(found.summaries.iter().any(|leaf| !leaf.values.is_empty()));
    assert_eq!(grew(), 1, "a summaries read with values");
    spec.load = Load::Documents;
    storage.find(&spec).await.expect("documents with values");
    assert_eq!(grew(), 2, "a document read with values");
    storage.count(&spec).await.expect("a count");
    assert_eq!(grew(), 1, "a count");
    storage
        .find(&items_where(Variant::Draft, vec![eq("rank", 99)]))
        .await
        .expect("nothing");
    assert_eq!(grew(), 1, "an empty document read");
    let page = storage
        .search_leaves(&search("b", &["lab-en"]))
        .await
        .expect("hits");
    assert_eq!(page.total, 3);
    assert_eq!(grew(), 2, "search_leaves");
    storage
        .search_leaves(&search("zzz", &["lab-en"]))
        .await
        .expect("no hit");
    assert_eq!(grew(), 1, "search_leaves without a match");
    storage
        .search_leaves(&search("!!! --", &["lab-en"]))
        .await
        .expect("no token");
    let assets = AssetSearch {
        q: String::new(),
        profile: AssetProfile::Library,
        limit: None,
    };
    assert!(
        storage
            .search_assets(&assets)
            .await
            .expect("no token")
            .is_empty()
    );
    assert_eq!(grew(), 0, "token-less searches");
    // `index_status` is a read of its own and counts (every scope has its row here).
    storage.index_status().await.expect("the status");
    assert_eq!(grew(), 1, "index_status");
}

/// Placeholders come only with `include_absent`, match no field filter, and order by their
/// display title (the results of AC-QUERY-33).
#[laravel::test]
async fn placeholders_come_with_include_absent_and_match_no_field_filter() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut spec = leaves_query("lab-nl", Variant::Draft);
    spec.include_absent = true;
    spec.tree = Some(TreeSet::ChildrenOf(ParentRef::Leaf(id("lab.box"))));

    let all = storage.find(&spec).await.expect("summaries").summaries;
    assert_eq!(lab_names(&all), ["lab.a", "lab.b", "lab.c", "lab.d"]);
    assert_eq!(all[0].state, LocalizationState::Enabled);
    assert_eq!(all[0].title, "Alfa");
    for placeholder in &all[1..] {
        assert_eq!(placeholder.state, LocalizationState::Absent);
        assert_eq!(placeholder.status, Status::Disabled);
        assert_eq!(placeholder.path, None);
        assert_eq!(placeholder.version, None);
        assert_eq!(placeholder.title_site, "lab-en");
    }
    assert_eq!(all[3].title, "Echo two");

    let mut flag = spec.clone();
    flag.content_types = Some(vec!["item".to_owned()]);
    flag.filters = vec![eq("flag", false)];
    assert_eq!(found(&*storage, &flag).await, ["lab.a"]);
    flag.filters = vec![Filter::Null("seen_at".to_owned())];
    assert_eq!(found(&*storage, &flag).await, ["lab.a"]);

    let mut by_title = spec.clone();
    by_title.order = vec![order("-title")];
    assert_eq!(
        found(&*storage, &by_title).await,
        ["lab.d", "lab.c", "lab.b", "lab.a"]
    );
    by_title.order = vec![order("path")];
    assert_eq!(
        found(&*storage, &by_title).await,
        ["lab.a", "lab.b", "lab.c", "lab.d"]
    );

    let mut statuses = spec.clone();
    statuses.statuses = Some(vec![Status::Disabled]);
    assert_eq!(
        found(&*storage, &statuses).await,
        ["lab.b", "lab.c", "lab.d"]
    );

    let mut without = spec;
    without.include_absent = false;
    assert_eq!(found(&*storage, &without).await, ["lab.a"]);
}

/// Tree sets and scopes restrict inside the statement; an unknown leaf selects nothing.
#[laravel::test]
async fn tree_sets_and_scopes_restrict_the_read() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let tree = |set: TreeSet| QuerySpec {
        tree: Some(set),
        ..leaves_query("lab-en", Variant::Draft)
    };
    let nobody = LeafId::from_uuid(fixture_id("nobody")).expect("an id");
    let sets = [
        (
            TreeSet::All,
            vec![
                "lab.root", "lab.box", "lab.a", "lab.conf", "lab.b", "lab.c", "lab.d",
            ],
        ),
        (
            TreeSet::SiteTree,
            vec!["lab.root", "lab.box", "lab.a", "lab.b", "lab.c", "lab.d"],
        ),
        (TreeSet::DataTree, vec!["lab.conf"]),
        (TreeSet::Leaf(id("lab.c")), vec!["lab.c"]),
        (TreeSet::ChildrenOf(ParentRef::SiteRoot), vec!["lab.root"]),
        (TreeSet::ChildrenOf(ParentRef::DataRoot), vec!["lab.conf"]),
        (
            TreeSet::ChildrenOf(ParentRef::Leaf(id("lab.box"))),
            vec!["lab.a", "lab.b", "lab.c", "lab.d"],
        ),
        (
            TreeSet::DescendantsOf(id("lab.root")),
            vec!["lab.box", "lab.a", "lab.b", "lab.c", "lab.d"],
        ),
        (
            TreeSet::SubtreeOf(id("lab.box")),
            vec!["lab.box", "lab.a", "lab.b", "lab.c", "lab.d"],
        ),
        (TreeSet::DescendantsOf(id("lab.a")), vec![]),
        (TreeSet::SubtreeOf(nobody), vec![]),
        (TreeSet::ChildrenOf(ParentRef::Leaf(nobody)), vec![]),
        // Another site group's tree.
        (TreeSet::SubtreeOf(id("solo.root")), vec![]),
    ];
    for (set, expected) in sets {
        let spec = tree(set);
        assert_eq!(found(&*storage, &spec).await, expected, "{spec:?}");
        assert_eq!(
            storage.count(&spec).await,
            Ok(u64::try_from(expected.len()).expect("a count")),
            "{spec:?}"
        );
    }

    let rule = |include: TreeSet, exclude: Vec<TreeSet>, types: Option<Vec<&str>>| ScopeRule {
        site: "lab-en".to_owned(),
        include,
        exclude,
        content_types: types.map(|types| types.into_iter().map(str::to_owned).collect()),
    };
    let scoped = |scope: ReadScope| QuerySpec {
        scope,
        ..leaves_query("lab-en", Variant::Draft)
    };
    let scope = ReadScope::any_of(vec![rule(
        TreeSet::SubtreeOf(id("lab.box")),
        vec![TreeSet::Leaf(id("lab.c")), TreeSet::DescendantsOf(nobody)],
        Some(vec!["item"]),
    )]);
    assert_eq!(
        found(&*storage, &scoped(scope)).await,
        ["lab.a", "lab.b", "lab.d"]
    );
    let two = ReadScope::any_of(vec![
        rule(TreeSet::DataTree, vec![], None),
        rule(
            TreeSet::ChildrenOf(ParentRef::SiteRoot),
            vec![],
            Some(vec!["folder"]),
        ),
    ]);
    assert_eq!(
        found(&*storage, &scoped(two)).await,
        ["lab.root", "lab.conf"]
    );
    let other_site = ReadScope::any_of(vec![ScopeRule {
        site: "lab-nl".to_owned(),
        include: TreeSet::All,
        exclude: Vec::new(),
        content_types: None,
    }]);
    assert!(found(&*storage, &scoped(other_site)).await.is_empty());
    assert!(
        found(&*storage, &scoped(ReadScope::none()))
            .await
            .is_empty()
    );
    assert_eq!(storage.count(&scoped(ReadScope::none())).await, Ok(0));

    // A scope and a filter with ids, in one statement.
    let mut ids = scoped(ReadScope::any_of(vec![rule(
        TreeSet::ChildrenOf(ParentRef::Leaf(id("lab.box"))),
        vec![],
        None,
    )]));
    ids.ids = Some(vec![id("lab.root"), id("lab.b"), nobody]);
    assert_eq!(found(&*storage, &ids).await, ["lab.b"]);
    ids.ids = Some(Vec::new());
    assert!(found(&*storage, &ids).await.is_empty());
}

/// Documents in the order of the summaries, child counts and values.
#[laravel::test]
async fn a_read_loads_documents_child_counts_and_values() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let mut spec = items_by(Variant::Draft, &["rank"]);
    spec.load = Load::Documents;
    let result = storage.find(&spec).await.expect("documents");
    assert_eq!(
        lab_names(&result.summaries),
        ["lab.b", "lab.c", "lab.a", "lab.d"]
    );
    assert_eq!(result.documents.len(), 4);
    for (summary, stored) in result.summaries.iter().zip(&result.documents) {
        assert_eq!(stored.summary.id, summary.id);
        assert_eq!(stored.variant, Variant::Draft);
        assert_eq!(
            stored.document.fields["title"],
            Value::from(summary.title.clone())
        );
        assert_eq!(stored.written_at, lab::base_time());
        let head = storage
            .load(summary.id, "lab-en", Variant::Draft)
            .await
            .expect("load")
            .expect("a draft");
        assert_eq!(stored.hash, head.hash);
    }
    let mut live = items(Variant::Live);
    live.load = Load::Documents;
    live.ids = Some(vec![id("lab.d")]);
    let result = storage.find(&live).await.expect("documents");
    assert_eq!(result.documents[0].document.fields["title"], "Écho");
    assert_eq!(result.documents[0].variant, Variant::Live);

    let mut counts = leaves_query("lab-en", Variant::Draft);
    counts.tree = Some(TreeSet::SiteTree);
    counts.child_count = true;
    let summaries = storage.find(&counts).await.expect("summaries").summaries;
    let child_counts: Vec<Option<u32>> = summaries
        .iter()
        .map(|summary| summary.child_count)
        .collect();
    assert_eq!(
        lab_names(&summaries),
        ["lab.root", "lab.box", "lab.a", "lab.b", "lab.c", "lab.d"]
    );
    assert_eq!(
        child_counts,
        [Some(1), Some(4), Some(0), Some(0), Some(0), Some(0)]
    );
    assert_eq!(
        storage
            .find(&leaves_query("lab-en", Variant::Draft))
            .await
            .expect("summaries")
            .summaries[0]
            .child_count,
        None
    );

    let mut values = items(Variant::Draft);
    values.values = [
        "code",
        "tags",
        "owner",
        "friends",
        "picture",
        "meta.score",
        "flag",
        "seen_at",
    ]
    .map(str::to_owned)
    .to_vec();
    let summaries = storage.find(&values).await.expect("summaries").summaries;
    assert_eq!(lab_names(&summaries), ["lab.a", "lab.b", "lab.c", "lab.d"]);
    let a = &summaries[0].values;
    assert_eq!(a["code"], [IndexValue::Text("A-1".to_owned())]);
    assert_eq!(
        a["tags"],
        [
            IndexValue::Text("x".to_owned()),
            IndexValue::Text("y".to_owned())
        ]
    );
    assert_eq!(a["owner"], [IndexValue::Leaf(id("lab.b"))]);
    assert_eq!(
        a["friends"],
        [IndexValue::Leaf(id("lab.b")), IndexValue::Leaf(id("lab.c"))]
    );
    assert_eq!(a["picture"], [IndexValue::Asset(lab::asset("lab.asset1"))]);
    assert_eq!(a["meta.score"], [IndexValue::Number(10.0)]);
    assert_eq!(a["flag"], [IndexValue::Bool(true)]);
    assert_eq!(
        a["seen_at"],
        [IndexValue::DateTime(at("2026-11-03T10:00:00Z"))]
    );
    let c = &summaries[2].values;
    let keys: Vec<&str> = c.keys().map(String::as_str).collect();
    assert_eq!(keys, ["code", "flag"]);
    assert_eq!(c["flag"], [IndexValue::Bool(false)]);
}

/// Values come in the statement of the page: with an order, a cut, child counts, documents and
/// the rows of the variant read.
#[laravel::test]
async fn values_come_with_the_page_in_its_order() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let keys = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>();

    // Working-draft ranks: lab.b 1, lab.c 2, lab.a 3, lab.d 5.
    let mut spec = items_by(Variant::Draft, &["-rank"]);
    spec.values = keys(&["tags", "owner", "friends", "rank"]);
    spec.limit = Some(2);
    spec.offset = 1;
    spec.child_count = true;
    let summaries = storage.find(&spec).await.expect("summaries").summaries;
    assert_eq!(lab_names(&summaries), ["lab.a", "lab.c"]);
    assert_eq!(
        summaries
            .iter()
            .map(|leaf| leaf.child_count)
            .collect::<Vec<_>>(),
        [Some(0), Some(0)]
    );
    let a = &summaries[0].values;
    assert_eq!(
        a.keys().map(String::as_str).collect::<Vec<_>>(),
        ["friends", "owner", "rank", "tags"]
    );
    assert_eq!(
        a["friends"],
        [IndexValue::Leaf(id("lab.b")), IndexValue::Leaf(id("lab.c"))]
    );
    assert_eq!(a["owner"], [IndexValue::Leaf(id("lab.b"))]);
    assert_eq!(a["rank"], [IndexValue::Number(3.0)]);
    assert_eq!(
        a["tags"],
        [
            IndexValue::Text("x".to_owned()),
            IndexValue::Text("y".to_owned())
        ]
    );
    let c = &summaries[1].values;
    assert_eq!(c.keys().map(String::as_str).collect::<Vec<_>>(), ["rank"]);
    assert_eq!(c["rank"], [IndexValue::Number(2.0)]);

    // With documents: one per summary, in the same order, values kept.
    spec.load = Load::Documents;
    let result = storage.find(&spec).await.expect("documents");
    assert_eq!(lab_names(&result.summaries), ["lab.a", "lab.c"]);
    assert_eq!(result.documents.len(), 2);
    assert_eq!(result.documents[0].summary.id, id("lab.a"));
    assert_eq!(result.documents[1].document.fields["title"], "Charlie");
    assert_eq!(
        result.summaries[0].values["rank"],
        [IndexValue::Number(3.0)]
    );

    // A published read gives the live rows: lab.d's live rank is 2 and its owner lab.a.
    let mut live = items_by(Variant::Live, &["rank"]);
    live.values = keys(&["owner", "rank"]);
    let summaries = storage.find(&live).await.expect("summaries").summaries;
    assert_eq!(lab_names(&summaries), ["lab.b", "lab.d", "lab.a"]);
    assert_eq!(
        summaries[0]
            .values
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["rank"]
    );
    assert_eq!(summaries[1].values["rank"], [IndexValue::Number(2.0)]);
    assert_eq!(
        summaries[1].values["owner"],
        [IndexValue::Leaf(id("lab.a"))]
    );
    assert_eq!(
        summaries[2].values["owner"],
        [IndexValue::Leaf(id("lab.b"))]
    );

    // Values on an empty page, and placeholders, which have none.
    let mut empty = items_where(Variant::Draft, vec![eq("rank", 99)]);
    empty.values = keys(&["rank"]);
    assert!(
        storage
            .find(&empty)
            .await
            .expect("nothing")
            .summaries
            .is_empty()
    );
    let mut absent = QuerySpec {
        site: Some("lab-nl".to_owned()),
        include_absent: true,
        tree: Some(TreeSet::ChildrenOf(ParentRef::Leaf(id("lab.box")))),
        order: vec![order("-title")],
        ..items(Variant::Draft)
    };
    absent.values = keys(&["code"]);
    let summaries = storage.find(&absent).await.expect("summaries").summaries;
    assert_eq!(lab_names(&summaries), ["lab.d", "lab.c", "lab.b", "lab.a"]);
    assert!(summaries[..3].iter().all(|leaf| leaf.values.is_empty()));
    assert_eq!(
        summaries[3].values["code"],
        [IndexValue::Text("NL-1".to_owned())]
    );
}

/// A single relation orders by its target's title key on the same site and variant.
#[laravel::test]
async fn a_single_relation_orders_by_the_title_of_its_target() {
    let app = lab::base_app().await;
    let storage = app.storage();

    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["owner"])).await,
        ["lab.a", "lab.b", "lab.c", "lab.d"]
    );
    // Live: lab.d's owner lab.a ("alpha"), lab.a's owner lab.b ("bravo"), lab.b without one.
    assert_eq!(
        found(&*storage, &items_by(Variant::Live, &["owner"])).await,
        ["lab.d", "lab.a", "lab.b"]
    );
    assert_eq!(
        found(&*storage, &items_by(Variant::Live, &["-owner"])).await,
        ["lab.a", "lab.d", "lab.b"]
    );
    // A target in the trash counts as no value.
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.b"), lab::stamp()).await.expect("trashed");
    assert_eq!(
        found(&tx, &items_by(Variant::Draft, &["owner"])).await,
        ["lab.a", "lab.c", "lab.d"]
    );
    tx.rollback().await.expect("rolled back");
}

/// System keys, explicit system keys, several keys and the cut.
#[laravel::test]
async fn system_keys_order_and_limit_and_offset_cut() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let system = |key: SystemKey, descending: bool| OrderKey {
        by: OrderBy::System(key),
        descending,
    };

    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["-title"])).await,
        ["lab.d", "lab.c", "lab.b", "lab.a"]
    );
    assert_eq!(
        found(&*storage, &items_by(Variant::Live, &["-title"])).await,
        ["lab.d", "lab.b", "lab.a"]
    );
    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["-position"])).await,
        ["lab.d", "lab.c", "lab.b", "lab.a"]
    );
    for key in ["depth", "created_at", "updated_at", "published_at"] {
        assert_eq!(
            found(&*storage, &items_by(Variant::Live, &[key])).await,
            ["lab.a", "lab.b", "lab.d"],
            "{key}"
        );
    }
    // lab.c was never published: no `published_at`, last in both directions.
    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["-published_at"])).await,
        ["lab.a", "lab.b", "lab.d", "lab.c"]
    );
    let mut explicit = items(Variant::Draft);
    explicit.order = vec![system(SystemKey::Path, true)];
    assert_eq!(
        found(&*storage, &explicit).await,
        ["lab.d", "lab.c", "lab.b", "lab.a"]
    );
    let mut several = items_by(Variant::Draft, &["kind", "-rank"]);
    assert_eq!(
        found(&*storage, &several).await,
        ["lab.d", "lab.a", "lab.b", "lab.c"]
    );
    several.limit = Some(2);
    several.offset = 1;
    assert_eq!(found(&*storage, &several).await, ["lab.a", "lab.b"]);
    several.limit = None;
    several.offset = 3;
    assert_eq!(found(&*storage, &several).await, ["lab.c"]);
    several.limit = Some(0);
    several.offset = 0;
    assert!(found(&*storage, &several).await.is_empty());
}

/// `matching` and `statuses` restrict working-draft reads.
#[laravel::test]
async fn matching_and_statuses_restrict_working_draft_reads() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let matching = |q: &str| QuerySpec {
        matching: Some(q.to_owned()),
        ..items(Variant::Draft)
    };
    let statuses = |statuses: Vec<Status>| QuerySpec {
        statuses: Some(statuses),
        ..items(Variant::Draft)
    };

    assert_eq!(found(&*storage, &matching("quick")).await, ["lab.a"]);
    assert_eq!(found(&*storage, &matching("FOX br")).await, ["lab.a"]);
    assert_eq!(found(&*storage, &matching("ech two")).await, ["lab.d"]);
    assert!(found(&*storage, &matching("zzz")).await.is_empty());
    assert_eq!(found(&*storage, &matching("")).await.len(), 4);
    assert_eq!(found(&*storage, &matching("!!!")).await.len(), 4);
    assert_eq!(storage.count(&matching("b")).await, Ok(2));

    assert_eq!(
        found(&*storage, &statuses(vec![Status::Draft])).await,
        ["lab.c"]
    );
    assert_eq!(
        found(&*storage, &statuses(vec![Status::Changed])).await,
        ["lab.d"]
    );
    assert_eq!(
        found(
            &*storage,
            &statuses(vec![Status::Published, Status::Changed])
        )
        .await,
        ["lab.a", "lab.b", "lab.d"]
    );
    assert!(found(&*storage, &statuses(Vec::new())).await.is_empty());
}

/// On a stale content type only reads on its index keys are refused.
#[laravel::test]
async fn a_stale_content_type_still_answers_reads_without_index_keys() {
    let base = lab::base_app().await;
    let store = base.store();
    let app = TestApp::builder()
        .configure(lab::configure_v2)
        .reuse(&store)
        .build()
        .await;
    let storage = app.storage();
    let owner = Filter::Rel {
        field: Some("owner".to_owned()),
        targets: vec![id("lab.b")],
    };

    assert_eq!(found(&*storage, &items(Variant::Draft)).await.len(), 4);
    assert_eq!(
        found(&*storage, &items_where(Variant::Draft, vec![owner])).await,
        ["lab.a"]
    );
    assert_eq!(
        found(&*storage, &items_by(Variant::Draft, &["-title", "owner"]))
            .await
            .len(),
        4
    );
    let folders = QuerySpec {
        content_types: Some(vec!["folder".to_owned()]),
        ..leaves_query("lab-en", Variant::Draft)
    };
    assert_eq!(found(&*storage, &folders).await, ["lab.root", "lab.box"]);
    assert_eq!(
        hits(&*storage, &search("alpha", &["lab-en"])).await.total,
        1
    );
    // A refused query reads `oxleaf_index_state` again first, as storage's bookkeeping: the refusal
    // executes no counted statement, however often it is repeated.
    let before = storage.statements_executed();
    for _ in 0..2 {
        assert!(matches!(
            refused(&*storage, &items_by(Variant::Draft, &["code"])).await,
            StorageError::Query(QueryError::IndexStale { .. })
        ));
        assert!(matches!(
            storage
                .count(&items_where(Variant::Draft, vec![eq("rank", 3)]))
                .await,
            Err(StorageError::Query(QueryError::IndexStale { .. }))
        ));
    }
    assert_eq!(storage.statements_executed(), before);
}

/// The results of AC-FTS-02: a prefix of the title key.
#[laravel::test]
async fn a_prefix_of_the_title_finds_every_generated_article() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();

    let page = hits(&*storage, &search("gener", &["demo-en"])).await;

    assert_eq!(page.total, 22);
    let generated: Vec<LeafId> = (1..=22)
        .map(|n| ux_leaf(&app, &format!("leaf.generated{n:02}")))
        .collect();
    assert_eq!(page.items.len(), 22);
    for hit in &page.items {
        assert!(generated.contains(&hit.leaf.id), "{}", hit.leaf.title);
        assert_eq!(hit.tier, MatchTier::Prefix);
    }
}

/// The results of AC-FTS-03: every token in the title.
#[laravel::test]
async fn every_token_in_the_title_is_the_title_tier() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();

    let page = hits(&*storage, &search("generated 07", &["demo-en"])).await;

    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].leaf.id, ux_leaf(&app, "leaf.generated07"));
    assert_eq!(page.items[0].tier, MatchTier::Title);
}

/// The results of AC-FTS-04: the tiers `Exact`, `Prefix` and `Title`.
#[laravel::test]
async fn the_title_key_decides_exact_and_prefix() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let hello = ux_leaf(&app, "leaf.helloOxleaf");

    for (q, tier) in [
        ("hello oxleaf", MatchTier::Exact),
        ("hello", MatchTier::Prefix),
        ("oxleaf hello", MatchTier::Title),
    ] {
        let page = hits(&*storage, &search(q, &["demo-en"])).await;
        let found: Vec<(LeafId, MatchTier)> = page
            .items
            .iter()
            .map(|hit| (hit.leaf.id, hit.tier))
            .collect();
        assert_eq!(found, [(hello, tier)], "{q}");
        assert_eq!(page.total, 1, "{q}");
    }
}

/// The results of AC-FTS-05: several sites, the tier first; a site group's leaves only on its
/// sites.
#[laravel::test]
async fn a_search_over_several_sites_ranks_by_tier_first() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();

    let page = hits(
        &*storage,
        &search("brand", &["demo-en", "demo-nl", "brand-b-en"]),
    )
    .await;
    let found: Vec<(LeafId, String, MatchTier)> = page
        .items
        .iter()
        .map(|hit| (hit.leaf.id, hit.leaf.title.clone(), hit.tier))
        .collect();
    assert_eq!(
        found,
        [
            (
                ux_leaf(&app, "leaf.bHome"),
                "Brand B home".to_owned(),
                MatchTier::Prefix
            ),
            (
                ux_leaf(&app, "leaf.bAbout"),
                "About Brand B".to_owned(),
                MatchTier::Title
            ),
        ]
    );
    let page = hits(&*storage, &search("brand", &["demo-en"])).await;
    assert!(page.items.is_empty());
    assert_eq!(page.total, 0);
}

/// The results of AC-FTS-06: a hit is the working-draft summary.
#[laravel::test]
async fn a_hit_is_the_working_draft_summary() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();

    let page = hits(&*storage, &search("release", &["demo-en"])).await;

    assert_eq!(page.items.len(), 1);
    let hit = &page.items[0].leaf;
    assert_eq!(hit.id, ux_leaf(&app, "leaf.releaseNotes"));
    assert_eq!(hit.status, Status::Draft);
    assert_eq!(hit.path.as_deref(), Some("/news/release-notes-0-1"));
}

/// The results of AC-FTS-07: case and diacritics do not matter; the working draft's title.
#[laravel::test]
async fn case_and_diacritics_do_not_matter() {
    let app = lab::base_app().await;
    let storage = app.storage();

    for (q, tier) in [
        ("two", MatchTier::Title),
        ("écho", MatchTier::Prefix),
        ("ECHO", MatchTier::Prefix),
    ] {
        let found = lab_hits(&*storage, &search(q, &["lab-en"])).await;
        assert_eq!(found, [("lab.d", "lab-en".to_owned(), tier)], "{q}");
    }
}

/// The results of AC-FTS-21: a Cyrillic title, by prefix and by a token in other case.
#[laravel::test]
async fn a_cyrillic_title_is_found_by_prefix() {
    let app = lab::base_app().await;
    change_draft(&app, "lab.c", json!({ "title": "Привет мир" })).await;
    let storage = app.storage();

    for (q, tier) in [("прив", MatchTier::Prefix), ("МИР", MatchTier::Title)] {
        let found = lab_hits(&*storage, &search(q, &["lab-en"])).await;
        assert_eq!(found, [("lab.c", "lab-en".to_owned(), tier)], "{q}");
    }
}

/// The results of AC-FTS-23: a diaeresis matches exactly without it.
#[laravel::test]
async fn a_diaeresis_matches_the_same_as_without_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let categories = ux_leaf(&app, "leaf.categories");

    for q in ["categorieën", "categorieen"] {
        let page = hits(&*storage, &search(q, &["demo-nl"])).await;
        let found: Vec<(LeafId, String, MatchTier)> = page
            .items
            .iter()
            .map(|hit| (hit.leaf.id, hit.leaf.title.clone(), hit.tier))
            .collect();
        assert_eq!(
            found,
            [(categories, "Categorieën".to_owned(), MatchTier::Exact)],
            "{q}"
        );
    }
}

/// The text column, placeholders, scope, content types, the order of the sites and paging with a
/// total before the cut.
#[laravel::test]
async fn a_leaf_search_restricts_and_pages_in_the_statement() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let en = |name: &'static str, tier| (name, "lab-en".to_owned(), tier);

    // "b": the title of lab.box and lab.b, the text of lab.a ("brown").
    assert_eq!(
        lab_hits(&*storage, &search("b", &["lab-en"])).await,
        [
            en("lab.box", MatchTier::Prefix),
            en("lab.b", MatchTier::Prefix),
            en("lab.a", MatchTier::Text)
        ]
    );
    assert_eq!(
        lab_hits(&*storage, &search("alpha lab", &["lab-en"])).await,
        [en("lab.a", MatchTier::Text)]
    );
    assert!(
        lab_hits(&*storage, &search("hidden", &["lab-en"]))
            .await
            .is_empty()
    );

    let mut paged = search("b", &["lab-en"]);
    paged.limit = 1;
    paged.offset = 1;
    let page = hits(&*storage, &paged).await;
    assert_eq!(page.total, 3);
    assert_eq!(lab_names(&[page.items[0].leaf.clone()]), ["lab.b"]);
    paged.offset = 3;
    let page = hits(&*storage, &paged).await;
    assert_eq!((page.items.len(), page.total), (0, 3));

    let mut scoped = search("b", &["lab-en"]);
    scoped.scope = ReadScope::any_of(vec![ScopeRule {
        site: "lab-en".to_owned(),
        include: TreeSet::ChildrenOf(ParentRef::Leaf(id("lab.box"))),
        exclude: Vec::new(),
        content_types: None,
    }]);
    scoped.limit = 1;
    let page = hits(&*storage, &scoped).await;
    assert_eq!(page.total, 2);
    assert_eq!(lab_names(&[page.items[0].leaf.clone()]), ["lab.b"]);
    let mut folders = search("b", &["lab-en"]);
    folders.content_types = Some(vec!["folder".to_owned()]);
    assert_eq!(
        lab_hits(&*storage, &folders).await,
        [en("lab.box", MatchTier::Prefix)]
    );

    // Placeholders only with include_absent; the site order breaks ties.
    let mut absent = search("bravo", &["lab-nl"]);
    assert!(hits(&*storage, &absent).await.items.is_empty());
    absent.include_absent = true;
    let page = hits(&*storage, &absent).await;
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].leaf.state, LocalizationState::Absent);
    assert_eq!(page.items[0].leaf.title_site, "lab-en");
    let mut both = search("b", &["lab-nl", "lab-en"]);
    both.include_absent = true;
    let nl = |name: &'static str, tier| (name, "lab-nl".to_owned(), tier);
    assert_eq!(
        lab_hits(&*storage, &both).await,
        [
            nl("lab.b", MatchTier::Prefix),
            en("lab.box", MatchTier::Prefix),
            en("lab.b", MatchTier::Prefix),
            en("lab.a", MatchTier::Text)
        ]
    );

    // A newer working draft comes first within a tier (the result of AC-FTS-20).
    let mut tx = storage.begin().await.expect("a transaction");
    let mut fields = lab::fields("lab.b", "lab-en");
    fields["title"] = json!("Alp two");
    tx.write_draft(
        id("lab.b"),
        "lab-en",
        DraftWrite {
            expected: None,
            document: document("bravo", fields),
            stamp: stamp_at("2026-12-01T12:05:00Z"),
        },
    )
    .await
    .expect("written");
    assert_eq!(
        lab_hits(&tx, &search("al", &["lab-en"])).await,
        [
            en("lab.b", MatchTier::Prefix),
            en("lab.a", MatchTier::Prefix)
        ]
    );
    tx.rollback().await.expect("rolled back");
}

/// The refusals of a leaf search.
#[laravel::test]
async fn a_leaf_search_refuses_long_queries_bad_limits_and_unknown_sites() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let invalid = |result: Result<SearchPage<LeafHit>, StorageError>| {
        matches!(
            result,
            Err(StorageError::Query(QueryError::InvalidQuery { .. }))
        )
    };

    let page = hits(&*storage, &search(&"a".repeat(200), &["lab-en"])).await;
    assert_eq!((page.items.len(), page.total), (0, 0));
    assert!(invalid(
        storage
            .search_leaves(&search(&"a".repeat(201), &["lab-en"]))
            .await
    ));
    for limit in [0, 201] {
        let mut spec = search("alpha", &["lab-en"]);
        spec.limit = limit;
        assert!(invalid(storage.search_leaves(&spec).await), "{limit}");
    }
    assert!(matches!(
        storage.search_leaves(&search("alpha", &["lab-en", "nowhere"])).await,
        Err(StorageError::UnknownSite { site }) if site == "nowhere"
    ));
    let page = hits(&*storage, &search("alpha", &[])).await;
    assert_eq!((page.items.len(), page.total), (0, 0));
    // Operators are ordinary tokens.
    assert!(
        hits(&*storage, &search("alpha OR zzz", &["lab-en"]))
            .await
            .items
            .is_empty()
    );
    assert_eq!(
        hits(&*storage, &search("\"alpha\" -lab*", &["lab-en"]))
            .await
            .total,
        1
    );
}

/// Asset searches with their profiles, tiers and order.
#[laravel::test]
async fn an_asset_search_matches_its_profile_in_rank_order() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let asset = |name: &str| AssetId::from_uuid(fixture_id(name)).expect("an id");
    let docs = [
        (
            "asset.hero",
            "hero-mountains.jpg",
            "images",
            vec!["Mountains at dawn", "Bergen bij zonsopgang"],
            "2026-12-01T12:00:00Z",
        ),
        (
            "asset.team",
            "team-ada.png",
            "images/team",
            vec!["Ada portrait"],
            "2026-12-01T12:01:00Z",
        ),
        (
            "asset.map",
            "mountain-map.pdf",
            "docs",
            vec![],
            "2026-12-01T12:02:00Z",
        ),
    ];
    let mut tx = storage.begin().await.expect("a transaction");
    for (name, filename, folder, texts, updated_at) in docs {
        tx.put_asset_doc(AssetSearchDoc {
            asset: asset(name),
            filename: filename.to_owned(),
            folder: folder.to_owned(),
            texts: texts.into_iter().map(str::to_owned).collect(),
            updated_at: at(updated_at),
        })
        .await
        .expect("put");
    }
    tx.commit().await.expect("committed");
    let find = |q: &str, profile: AssetProfile, limit: Option<u32>| AssetSearch {
        q: q.to_owned(),
        profile,
        limit,
    };
    let hit = |name: &str, tier| AssetHit {
        asset: asset(name),
        tier,
    };

    let cases = [
        (
            find("mount", AssetProfile::Palette, None),
            vec![
                hit("asset.map", MatchTier::Prefix),
                hit("asset.hero", MatchTier::Title),
            ],
        ),
        (
            find("mountains", AssetProfile::Palette, None),
            vec![hit("asset.hero", MatchTier::Title)],
        ),
        (
            find("team", AssetProfile::Palette, None),
            vec![hit("asset.team", MatchTier::Prefix)],
        ),
        (
            find("images", AssetProfile::Palette, None),
            vec![
                hit("asset.team", MatchTier::Text),
                hit("asset.hero", MatchTier::Text),
            ],
        ),
        (find("bergen", AssetProfile::Palette, None), vec![]),
        (
            find("bergen", AssetProfile::Library, None),
            vec![hit("asset.hero", MatchTier::Text)],
        ),
        (find("images", AssetProfile::Library, None), vec![]),
        (
            find("portrait ada", AssetProfile::Library, None),
            vec![hit("asset.team", MatchTier::Text)],
        ),
        (
            find("hero mountains jpg", AssetProfile::Library, None),
            vec![hit("asset.hero", MatchTier::Exact)],
        ),
        (
            find("mount", AssetProfile::Palette, Some(1)),
            vec![hit("asset.map", MatchTier::Prefix)],
        ),
    ];
    for (spec, expected) in cases {
        assert_eq!(storage.search_assets(&spec).await, Ok(expected), "{spec:?}");
    }
    assert!(matches!(
        storage
            .search_assets(&find(&"m".repeat(201), AssetProfile::Library, None))
            .await,
        Err(StorageError::Query(QueryError::InvalidQuery { .. }))
    ));
    // Leaf searches never return assets, asset searches never leaves.
    assert!(
        hits(&*storage, &search("mount", &["lab-en"]))
            .await
            .items
            .is_empty()
    );
    assert!(
        storage
            .search_assets(&find("alpha", AssetProfile::Library, None))
            .await
            .expect("hits")
            .is_empty()
    );
}

/// An app with the schema `variant` over a database that holds `Lab/base`, and the app that wrote
/// it.
async fn lab_base_opened_with(variant: fn(&mut oxleaf::Oxleaf)) -> (TestApp, TestApp) {
    let base = lab::base_app().await;
    let store = base.store();
    let app = TestApp::builder()
        .configure(variant)
        .reuse(&store)
        .build()
        .await;
    (app, base)
}

fn rebuilt(content_type: &str, leaves: u64, documents: u64) -> RebuiltType {
    RebuiltType {
        content_type: content_type.to_owned(),
        leaves,
        documents,
    }
}

/// Every row of the tables a rebuild recomputes, ordered by their keys; `oxleaf_search_docs`
/// without its `id`.
async fn derived_dump(app: &TestApp) -> Vec<(String, Vec<Map<String, Value>>)> {
    let mut statements = Vec::new();
    for table in INDEX_TABLES {
        statements.push((
            table.to_owned(),
            format!("SELECT * FROM {table} ORDER BY leaf_id, site, variant, field, ord"),
        ));
    }
    statements.push((
        "oxleaf_relations".to_owned(),
        "SELECT * FROM oxleaf_relations ORDER BY source_leaf_id, site, variant, ord".to_owned(),
    ));
    statements.push((
        "oxleaf_search_docs".to_owned(),
        "SELECT doc_key, kind, leaf_id, site, asset_id, title_key, updated_at \
         FROM oxleaf_search_docs ORDER BY doc_key"
            .to_owned(),
    ));
    statements.push((
        "oxleaf_localizations".to_owned(),
        "SELECT * FROM oxleaf_localizations ORDER BY leaf_id, site".to_owned(),
    ));
    let mut dump = Vec::new();
    for (table, sql) in statements {
        dump.push((table, app.database().query(&sql, &[]).await));
    }
    dump
}

#[laravel::test]
async fn ac_index_15_a_rebuild_makes_a_stale_content_type_current() {
    let (app, _base) = lab_base_opened_with(lab::configure_v2).await;
    let storage = app.storage();
    let note = items_where(Variant::Draft, vec![eq("note", "hidden words")]);
    assert_eq!(
        refused(&*storage, &note).await,
        StorageError::Query(QueryError::IndexStale {
            content_type: "item".to_owned()
        })
    );

    let report = rebuild(&*storage, RebuildOptions::default())
        .await
        .expect("rebuilt");

    assert_eq!(report.rebuilt, [rebuilt("item", 4, 8)]);
    assert_eq!(report.stale_before.stale_content_types, ["item"]);
    assert!(!report.site_layout_rebuilt);
    assert_eq!(report.placeholders_added, 0);
    let status = storage.index_status().await.expect("the status");
    assert!(status.stale_content_types.is_empty(), "{status:?}");
    assert!(!status.site_layout_stale);
    assert_eq!(found(&*storage, &note).await, ["lab.a"]);
    // The scope's row holds the fingerprint of `LabV2`.
    let plan = IndexPlan::from_schema(&app.resolve::<SchemaDescription>());
    let rows = app
        .database()
        .query(
            "SELECT fingerprint FROM oxleaf_index_state WHERE scope = 'item'",
            &[],
        )
        .await;
    assert_eq!(rows[0]["fingerprint"], json!(plan.fingerprint("item")));
}

#[laravel::test]
async fn ac_index_14_reads_without_index_keys_answer_while_a_content_type_is_stale() {
    let (app, _base) = lab_base_opened_with(lab::configure_v2).await;
    let storage = app.storage();
    assert_eq!(
        storage
            .index_status()
            .await
            .expect("the status")
            .stale_content_types,
        ["item"]
    );

    let folders = oxleaf::Leaf::<lab::Folder>::query()
        .site("lab-en")
        .working_draft()
        .get(&storage)
        .await
        .expect("the folders");
    let alpha = oxleaf::query::by_path(&storage, "lab-en", "/box/alpha", Variant::Draft)
        .await
        .expect("the path lookup")
        .expect("a leaf at /box/alpha");

    let folders: Vec<LeafId> = folders.iter().map(|folder| folder.id).collect();
    assert_eq!(folders, [id("lab.root"), id("lab.box")]);
    assert_eq!(alpha.id, id("lab.a"));
    assert_eq!(alpha.title, "Alpha");
}

/// A scope found current inside a framework transaction is remembered only once the outermost
/// transaction commits, so a caller's rollback of a rebuild leaves it stale.
#[laravel::test]
async fn a_rebuild_that_a_callers_transaction_rolls_back_leaves_the_scope_stale() {
    let (app, _base) = lab_base_opened_with(lab::configure_v2).await;
    let storage = app.storage();
    let note = items_where(Variant::Draft, vec![eq("note", "hidden words")]);

    let rolled_back = app
        .app()
        .scope(async || {
            laravel::db::transaction(async |_| {
                rebuild(&*storage, RebuildOptions::default())
                    .await
                    .expect("rebuilt");
                assert_eq!(found(&*storage, &note).await, ["lab.a"]);
                Err::<(), _>(laravel::Error::msg("the caller rolls back"))
            })
            .await
        })
        .await;

    let error = rolled_back.expect_err("db::transaction returns the closure's error");
    assert_eq!(error.to_string(), "the caller rolls back");
    assert_eq!(
        refused(&*storage, &note).await,
        StorageError::Query(QueryError::IndexStale {
            content_type: "item".to_owned()
        })
    );
}

#[laravel::test]
async fn ac_index_16_a_check_only_rebuild_reports_and_changes_nothing() {
    let (app, _base) = lab_base_opened_with(lab::configure_v2).await;
    let storage = app.storage();
    let before = derived_dump(&app).await;

    let report = rebuild(
        &*storage,
        RebuildOptions {
            check_only: true,
            ..RebuildOptions::default()
        },
    )
    .await
    .expect("checked");

    assert_eq!(report.stale_before.stale_content_types, ["item"]);
    assert!(report.rebuilt.is_empty());
    assert!(!report.site_layout_rebuilt);
    let status = storage.index_status().await.expect("the status");
    assert_eq!(status.stale_content_types, ["item"]);
    assert_eq!(derived_dump(&app).await, before, "nothing changed");
}

#[laravel::test]
async fn ac_index_17_a_forced_rebuild_recomputes_the_same_rows() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let before = derived_dump(&app).await;

    let report = rebuild(
        &*storage,
        RebuildOptions {
            force: true,
            ..RebuildOptions::default()
        },
    )
    .await
    .expect("rebuilt");

    assert_eq!(
        report.rebuilt,
        [
            rebuilt("datum", 1, 2),
            rebuilt("folder", 3, 11),
            rebuilt("item", 4, 8)
        ]
    );
    assert!(report.site_layout_rebuilt);
    assert_eq!(report.placeholders_added, 0);
    let after = derived_dump(&app).await;
    for ((table, rows_before), (_, rows_after)) in before.iter().zip(&after) {
        assert_eq!(rows_after, rows_before, "{table}");
    }
    assert_eq!(after.len(), before.len());
}

#[laravel::test]
async fn ac_index_18_a_rebuild_adds_the_placeholders_of_a_new_site() {
    let (app, _base) = lab_base_opened_with(lab::configure_sites4).await;
    let storage = app.storage();
    let status = storage.index_status().await.expect("the status");
    assert!(status.site_layout_stale);

    let report = rebuild(&*storage, RebuildOptions::default())
        .await
        .expect("rebuilt");

    assert!(report.stale_before.site_layout_stale);
    assert!(report.site_layout_rebuilt);
    assert_eq!(report.placeholders_added, 7);
    assert!(report.rebuilt.is_empty());
    let localizations = storage
        .localizations(id("lab.a"))
        .await
        .expect("localizations");
    assert_eq!(localizations.len(), 4);
    let fr = localizations.last().expect("four entries");
    assert_eq!(fr.site, "lab-fr");
    assert_eq!(fr.state, LocalizationState::Absent);
    assert_eq!(fr.title, "Alpha");
    assert_eq!(fr.title_site, "lab-en");
    assert!(
        !storage
            .index_status()
            .await
            .expect("status")
            .site_layout_stale
    );
    // The new placeholder has its search document.
    let spec = LeafSearch {
        include_absent: true,
        ..search("alpha", &["lab-fr"])
    };
    assert_eq!(
        lab_hits(&*storage, &spec).await,
        [("lab.a", "lab-fr".to_owned(), MatchTier::Exact)]
    );
}

#[laravel::test]
async fn a_rebuild_is_idempotent_and_refuses_an_unknown_content_type() {
    let (app, _base) = lab_base_opened_with(lab::configure_v2).await;
    let storage = app.storage();
    let unknown = rebuild(
        &*storage,
        RebuildOptions {
            content_types: Some(vec!["item".to_owned(), "nope".to_owned()]),
            ..RebuildOptions::default()
        },
    )
    .await;
    assert_eq!(
        unknown,
        Err(StorageError::UnknownContentType {
            content_type: "nope".to_owned()
        })
    );
    assert_eq!(
        storage
            .index_status()
            .await
            .expect("status")
            .stale_content_types,
        ["item"],
        "the refused rebuild did nothing"
    );

    let only_folder = RebuildOptions {
        content_types: Some(vec!["folder".to_owned()]),
        ..RebuildOptions::default()
    };
    let report = rebuild(&*storage, only_folder.clone()).await.expect("ran");
    assert!(report.rebuilt.is_empty(), "folder is current");

    let first = rebuild(&*storage, RebuildOptions::default())
        .await
        .expect("rebuilt");
    assert_eq!(first.rebuilt, [rebuilt("item", 4, 8)]);
    let dump = derived_dump(&app).await;
    let second = rebuild(&*storage, RebuildOptions::default())
        .await
        .expect("ran again");
    assert!(second.rebuilt.is_empty() && !second.site_layout_rebuilt);
    assert_eq!(second.stale_before, oxleaf::storage::IndexStatus::default());
    let forced = rebuild(
        &*storage,
        RebuildOptions {
            force: true,
            ..only_folder
        },
    )
    .await
    .expect("forced");
    assert_eq!(forced.rebuilt, [rebuilt("folder", 3, 11)]);
    assert_eq!(derived_dump(&app).await, dump, "the same rows every time");
}

#[laravel::test]
async fn a_rebuild_walks_the_trash_and_follows_a_new_title_source() {
    let (app, _base) = lab_base_opened_with(lab::configure_v2).await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.d"), lab::stamp()).await.expect("trashed");
    tx.commit().await.expect("committed");

    let report = rebuild(&*storage, RebuildOptions::default())
        .await
        .expect("rebuilt");

    assert_eq!(
        report.rebuilt,
        [rebuilt("item", 4, 8)],
        "lab.d in the trash too"
    );
    let rows = index_rows(&app, "oxleaf_index_text", "lab.d", "lab-en", "draft").await;
    assert!(
        rows.iter().any(|row| row["field"] == "code"),
        "the trashed leaf keeps its rows"
    );
    let head = storage
        .head(id("lab.d"), "lab-en")
        .await
        .expect("head")
        .expect("lab.d");
    assert_eq!(head.status, Status::Changed);
}

#[laravel::test]
async fn a_rebuild_after_a_rename_recomputes_titles_from_the_new_title_source() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    // `lab.conf` (title source `name`) becomes an `item` (title source `title`).
    assert_eq!(tx.rename_content_type("datum", "item").await, Ok(1));
    tx.commit().await.expect("committed");
    let before = storage
        .head(id("lab.conf"), "lab-en")
        .await
        .expect("head")
        .expect("lab.conf");
    assert_eq!(before.title, "Config", "a rename recomputes nothing");

    let report = rebuild(&*storage, RebuildOptions::default())
        .await
        .expect("rebuilt");

    assert_eq!(
        report.rebuilt,
        [rebuilt("datum", 0, 0), rebuilt("item", 5, 10)]
    );
    let after = storage
        .head(id("lab.conf"), "lab-en")
        .await
        .expect("head")
        .expect("lab.conf");
    assert_eq!(after.title, "", "an item's title is its `title` field");
    assert_eq!(after.live_title.as_deref(), Some(""));
    assert_eq!(after.version, before.version);
    let status = storage.index_status().await.expect("the status");
    assert!(status.stale_content_types.is_empty(), "{status:?}");
    let value_rows = index_rows(&app, "oxleaf_index_text", "lab.conf", "lab-en", "draft").await;
    assert!(
        value_rows.iter().all(|row| row["field"] != "value"),
        "`value` is no index key of `item`"
    );
}

#[laravel::test]
async fn a_forced_rebuild_of_the_ux_fixture_changes_no_row() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let before = derived_dump(&app).await;
    let documents = app.database().count("oxleaf_documents").await;

    let report = rebuild(
        &*storage,
        RebuildOptions {
            force: true,
            ..RebuildOptions::default()
        },
    )
    .await
    .expect("rebuilt");

    let article = report
        .rebuilt
        .iter()
        .find(|rebuilt| rebuilt.content_type == "article")
        .expect("article rebuilt");
    assert_eq!(
        article.leaves, 26,
        "25 in the tree and leaf.oldPromo in the trash"
    );
    assert_eq!(report.placeholders_added, 0);
    let after = derived_dump(&app).await;
    for ((table, rows_before), (_, rows_after)) in before.iter().zip(&after) {
        assert_eq!(rows_after, rows_before, "{table}");
    }
    assert_eq!(app.database().count("oxleaf_documents").await, documents);
}

#[laravel::test]
async fn ac_index_19_rebuild_check_on_the_ux_seed_finds_the_indexes_current() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:index:rebuild", "--check"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(output.stdout, "indexes are current\n");
}

#[laravel::test]
async fn ac_index_21_rebuild_of_an_unknown_content_type_exits_2() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:index:rebuild", "--content-type=nope"])
        .run()
        .await;

    assert_eq!(output.exit_code, 2, "{output:?}");
    assert!(
        output.stderr.contains("unknown content type: nope"),
        "{output:?}"
    );
}

#[laravel::test]
async fn oxleaf_index_rebuild_reports_the_stale_types_and_rebuilds_them() {
    let (stale, _base) = lab_base_opened_with(lab::configure_v2).await;

    let check = stale.command(&["oxleaf:index:rebuild", "--check"]).await;
    assert_eq!(check.exit_code, 10, "{check:?}");
    assert_eq!(check.stdout, "stale: item\n");

    let json = stale
        .command(&["oxleaf:index:rebuild", "--check", "--json"])
        .await;
    assert_eq!(json.exit_code, 10, "{json:?}");
    let report: Value = serde_json::from_str(json.stdout.trim_end()).expect("JSON");
    assert_eq!(
        report["stale_before"]["stale_content_types"],
        json!(["item"])
    );
    assert_eq!(report["rebuilt"], json!([]));

    let rebuilt = stale.command(&["oxleaf:index:rebuild"]).await;
    assert_eq!(rebuilt.exit_code, 0, "{rebuilt:?}");
    assert_eq!(
        rebuilt.stdout,
        "rebuilt item: 4 leaves, 8 documents\nindex rebuild complete\n"
    );
    let current = stale.command(&["oxleaf:index:rebuild"]).await;
    assert_eq!(current.stdout, "indexes are current\n");

    let forced = stale
        .command(&[
            "oxleaf:index:rebuild",
            "--force",
            "--json",
            "--content-type=datum",
        ])
        .await;
    assert_eq!(forced.exit_code, 0, "{forced:?}");
    let report: Value = serde_json::from_str(forced.stdout.trim_end()).expect("JSON");
    assert_eq!(
        report["rebuilt"],
        json!([{ "content_type": "datum", "leaves": 1, "documents": 2 }])
    );
    assert_eq!(report["site_layout_rebuilt"], true);
}

#[laravel::test]
async fn ac_index_20_a_forced_rebuild_counts_the_leaves_in_the_trash_too() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let audits = app
        .as_user("ada")
        .read_json("audit_list", json!({}))
        .await
        .expect("the audit log")["total"]
        .clone();

    let output = app
        .bin("starter")
        .args(&["oxleaf:index:rebuild", "--force", "--json"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    let report: Value = serde_json::from_str(output.stdout.trim()).expect("JSON");
    for key in [
        "stale_before",
        "rebuilt",
        "site_layout_rebuilt",
        "placeholders_added",
    ] {
        assert!(report.get(key).is_some(), "{key}: {report:#}");
    }
    let article = report["rebuilt"]
        .as_array()
        .expect("rebuilt")
        .iter()
        .find(|entry| entry["content_type"] == "article")
        .unwrap_or_else(|| panic!("no article: {report:#}"))
        .clone();
    assert_eq!(article["leaves"], 26, "{report:#}");
    assert_eq!(report["placeholders_added"], 0, "{report:#}");
    assert_eq!(
        app.as_user("ada")
            .read_json("audit_list", json!({}))
            .await
            .expect("the audit log")["total"],
        audits
    );
}
