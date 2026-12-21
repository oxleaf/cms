//! STORE: the storage contract, its tables and its documents.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases, except the ACs tagged
//! `@sqlite` or `@postgres` and the test of the `timestamptz` columns, which skip the other one.

use std::str::FromStr as _;
use std::sync::Arc;

use laravel::time::Timestamp;
use oxleaf::editorial::Status;
use oxleaf::id::{AssetId, IdError, LeafId, RevisionId, TokenId, UserId};
use oxleaf::query::{Load, QueryError, QuerySpec, ReadScope, TreeSet};
use oxleaf::storage::{
    Backend, DocKind, Document, DraftWrite, LeafSummary, LocalizationState, NewLeaf,
    NewLocalization, NewRevision, ParentRef, PathChange, PublishFrom, Stamp, StampActor,
    StampNames, StampSource, Storage, StorageError, StorageRead, Tx, Variant, Version,
};
use oxleaf::testing::{Db, Fixture, TestApp, fixture_id, framework_execute, skip_unless_db};
use oxleaf::{Error, ErrorKind};
use serde_json::{Value, json};

use crate::schemas::lab::{self, document, id};

/// An app with the schema `Lab` and no content.
async fn lab_app() -> TestApp {
    TestApp::builder().configure(lab::configure).build().await
}

/// The names of the tables of the app's database.
async fn table_names(app: &TestApp) -> Vec<String> {
    let sql = match app.db() {
        Db::Sqlite => "SELECT name FROM sqlite_master WHERE type = 'table'",
        Db::Postgres => {
            "SELECT table_name::text AS name FROM information_schema.tables \
             WHERE table_schema = current_schema()"
        }
    };
    app.database()
        .query(sql, &[])
        .await
        .into_iter()
        .filter_map(|row| row.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

fn leaf(text: &str) -> LeafId {
    text.parse().expect("a leaf id")
}

/// The leaf of a symbolic name of the UX fixture.
fn ux_leaf(app: &TestApp, name: &str) -> LeafId {
    LeafId::from_uuid(app.id(name)).expect("a fixture id is never nil")
}

/// A user actor of the UX fixture.
fn ux_user(name: &str) -> StampActor {
    StampActor::User(UserId::from_uuid(fixture_id(name)).expect("never nil"))
}

#[laravel::test]
async fn ac_store_39_the_stored_status_follows_the_precedence() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let cases = [
        ("leaf.about", "demo-nl", Status::Changed),
        ("leaf.contact", "demo-en", Status::Draft),
        ("leaf.spring", "demo-en", Status::Scheduled),
        ("leaf.team", "demo-nl", Status::Disabled),
        ("leaf.winterSale", "demo-en", Status::Published),
        ("leaf.services", "demo-en", Status::Changed),
    ];

    for (name, site, status) in cases {
        let head = storage
            .head(ux_leaf(&app, name), site)
            .await
            .expect("head reads")
            .unwrap_or_else(|| panic!("{name} has no row on {site}"));
        assert_eq!(head.status, status, "{name} on {site}");
    }
}

#[laravel::test]
async fn ac_store_78_revisions_come_highest_number_first_with_their_metadata() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let revisions = app
        .storage()
        .revisions(ux_leaf(&app, "leaf.services"), "demo-en")
        .await
        .expect("revisions read");

    let found: Vec<_> = revisions
        .iter()
        .map(|meta| {
            (
                meta.number,
                meta.event.as_str(),
                meta.actor,
                meta.source,
                meta.created_at,
            )
        })
        .collect();
    let at = |text: &str| text.parse::<Timestamp>().expect("a time");
    assert_eq!(
        found,
        [
            (
                3,
                "updated",
                ux_user("user.eddie"),
                StampSource::Admin,
                at("2026-11-28T14:00:00Z")
            ),
            (
                2,
                "published",
                ux_user("user.paula"),
                StampSource::Admin,
                at("2026-11-20T09:30:00Z")
            ),
            (
                1,
                "created",
                ux_user("user.ada"),
                StampSource::Admin,
                at("2026-11-20T09:00:00Z")
            ),
        ]
    );
}

#[test]
fn ac_store_01_an_identifier_reads_any_case_and_writes_lowercase() {
    let id = LeafId::from_str("5D3F6A1E-0C4B-4D55-9B7E-0F6A2C1D9E10");

    let id = id.expect("parsing succeeds");
    assert_eq!(id.to_string(), "5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10");
    assert_eq!(
        serde_json::to_string(&id).expect("serializes"),
        r#""5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10""#
    );
}

#[test]
fn ac_store_02_only_the_hyphenated_form_and_never_nil_parses() {
    let results = [
        "00000000-0000-0000-0000-000000000000",
        "5d3f6a1e0c4b4d559b7e0f6a2c1d9e10",
        "{5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10}",
        " 5d3f6a1e-0c4b-4d55-9b7e-0f6a2c1d9e10",
    ]
    .map(AssetId::from_str);

    assert_eq!(
        results,
        [
            Err(IdError::Nil),
            Err(IdError::Malformed),
            Err(IdError::Malformed),
            Err(IdError::Malformed),
        ]
    );
}

#[test]
fn ac_store_03_the_driver_names_the_backend() {
    use laravel::db::Driver;

    assert_eq!(Backend::try_from(Driver::Postgres), Ok(Backend::Postgres));
    assert_eq!(Backend::try_from(Driver::Sqlite), Ok(Backend::Sqlite));
    assert_eq!(
        Backend::try_from(Driver::MySql),
        Err(StorageError::UnsupportedDatabase {
            driver: "MySQL".to_owned()
        })
    );
}

#[test]
fn ac_store_04_a_version_starts_at_1() {
    assert_eq!(Version::new(0), None);
    assert_eq!(Version::new(1), Some(Version::FIRST));
    assert_eq!(
        serde_json::to_string(&Version::FIRST).expect("serializes"),
        "1"
    );
}

#[laravel::test]
async fn ac_store_07_the_migrations_create_the_content_tables_empty() {
    let app = lab_app().await;

    let names = table_names(&app).await;

    for table in lab::TABLES {
        assert!(
            names.iter().any(|name| name == table),
            "{table} is missing from {names:?}"
        );
    }
    for table in lab::TABLES {
        if table == "oxleaf_index_state" {
            continue;
        }
        assert_eq!(app.database().count(table).await, 0, "{table} holds rows");
    }
}

#[laravel::test]
async fn ac_store_08_the_search_table_is_fts5_with_unicode61() {
    skip_unless_db!(Db::Sqlite);
    let app = lab_app().await;

    let rows = app
        .database()
        .query(
            "SELECT sql FROM sqlite_master WHERE name = $1",
            &[json!("oxleaf_search")],
        )
        .await;

    assert_eq!(rows.len(), 1, "{rows:?}");
    let sql = rows[0]["sql"].as_str().expect("the sql of oxleaf_search");
    assert!(sql.contains("fts5"), "{sql}");
    assert!(sql.contains("unicode61 remove_diacritics 0"), "{sql}");
}

#[laravel::test]
async fn ac_store_09_text_compares_by_code_point_and_search_is_tsvector_with_gin() {
    skip_unless_db!(Db::Postgres);
    let app = lab_app().await;
    let tables = lab::TABLES.map(|table| format!("'{table}'")).join(", ");

    let columns = app
        .database()
        .query(
            &format!(
                "SELECT table_name::text AS table_name, column_name::text AS column_name, \
                 data_type::text AS data_type, collation_name::text AS collation_name \
                 FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name IN ({tables})"
            ),
            &[],
        )
        .await;

    let text = |row: &serde_json::Map<String, Value>, key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    for table in lab::TABLES {
        assert!(
            columns.iter().any(|row| text(row, "table_name") == table),
            "no columns found for {table}"
        );
    }
    let text_columns: Vec<_> = columns
        .iter()
        .filter(|row| text(row, "data_type") == "text")
        .collect();
    assert!(
        text_columns.len() >= 40,
        "only {} text columns",
        text_columns.len()
    );
    for row in &text_columns {
        assert_eq!(
            row.get("collation_name"),
            Some(&json!("C")),
            "{}.{} has another collation",
            text(row, "table_name"),
            text(row, "column_name")
        );
    }
    for column in ["title_tsv", "text_tsv", "extra_tsv", "all_tsv"] {
        let row = columns
            .iter()
            .find(|row| {
                text(row, "table_name") == "oxleaf_search" && text(row, "column_name") == column
            })
            .unwrap_or_else(|| panic!("oxleaf_search has no column {column}"));
        assert_eq!(text(row, "data_type"), "tsvector", "{column}");
    }

    let indexes = app
        .database()
        .query(
            "SELECT indexdef FROM pg_indexes \
             WHERE schemaname = current_schema() AND tablename = 'oxleaf_search'",
            &[],
        )
        .await;
    assert!(
        indexes.iter().any(|row| {
            row.get("indexdef")
                .and_then(Value::as_str)
                .is_some_and(|definition| definition.contains("USING gin (all_tsv)"))
        }),
        "{indexes:?}"
    );
}

/// The schema builder writes a time column as `timestamp without time zone`; each migration's
/// statement changes it to `timestamptz`.
#[laravel::test]
async fn every_time_column_of_the_oxleaf_tables_is_timestamptz() {
    skip_unless_db!(Db::Postgres);
    let app = lab_app().await;

    let columns = app
        .database()
        .query(
            "SELECT table_name::text AS table_name, column_name::text AS column_name, \
             data_type::text AS data_type FROM information_schema.columns \
             WHERE table_schema = current_schema() AND table_name::text LIKE 'oxleaf\\_%' \
             AND data_type::text LIKE 'timestamp%'",
            &[],
        )
        .await;

    let without_zone: Vec<String> = columns
        .iter()
        .filter(|row| row["data_type"] != json!("timestamp with time zone"))
        .map(|row| format!("{}.{}", row["table_name"], row["column_name"]))
        .collect();
    assert_eq!(without_zone, Vec::<String>::new());
    assert!(columns.len() >= 25, "only {} time columns", columns.len());
}

/// The error kind of a storage error, and the reason code for `Conflict` and `NotAllowedHere`. The
/// match has no wildcard, so a new variant cannot be left out.
fn expected(error: &StorageError) -> (ErrorKind, Option<&'static str>) {
    match error {
        StorageError::Stale { .. } => (ErrorKind::StaleVersion, None),
        StorageError::NotFound { .. } => (ErrorKind::NotFound, None),
        StorageError::Trashed { .. } => (ErrorKind::Trashed, None),
        StorageError::PathTaken { .. } => (ErrorKind::Conflict, Some("slug_taken")),
        StorageError::ParentTrashed { .. } => (ErrorKind::Conflict, Some("parent_trashed")),
        StorageError::AlreadyLocalized { .. } => (ErrorKind::Conflict, Some("already_localized")),
        StorageError::NotLocalized { .. } => (ErrorKind::Conflict, Some("not_enabled")),
        StorageError::ParentNotLocalized { .. } => {
            (ErrorKind::Conflict, Some("parent_not_enabled"))
        }
        StorageError::NoScheduledSnapshot { .. } => {
            (ErrorKind::Conflict, Some("no_scheduled_snapshot"))
        }
        StorageError::PathTooLong { .. } => (ErrorKind::Conflict, Some("path_too_long")),
        StorageError::CycleMove { .. } => (ErrorKind::NotAllowedHere, Some("own_subtree")),
        StorageError::CrossGroup { .. } => (ErrorKind::NotAllowedHere, Some("other_site_group")),
        StorageError::AreaMismatch { .. } => (ErrorKind::NotAllowedHere, Some("data_boundary")),
        StorageError::TooDeep { .. } => (ErrorKind::NotAllowedHere, Some("too_deep")),
        StorageError::InvalidSlug { .. }
        | StorageError::InvalidDocument { .. }
        | StorageError::DocumentTooLarge { .. }
        | StorageError::UnknownSite { .. }
        | StorageError::UnknownContentType { .. } => (ErrorKind::InvalidInput, None),
        StorageError::Query(QueryError::IndexStale { .. }) => (ErrorKind::Unavailable, None),
        StorageError::Query(QueryError::Decode { .. }) => (ErrorKind::Internal, None),
        StorageError::Query(
            QueryError::SiteRequired
            | QueryError::UnknownField { .. }
            | QueryError::NotIndexed { .. }
            | QueryError::NotSortable { .. }
            | QueryError::TypeMismatch { .. }
            | QueryError::InvalidQuery { .. },
        ) => (ErrorKind::InvalidInput, None),
        StorageError::Busy => (ErrorKind::Unavailable, None),
        StorageError::UnsupportedDatabase { .. } | StorageError::Database { .. } => {
            (ErrorKind::Internal, None)
        }
    }
}

/// The reason code an error carries, for the two kinds that carry one.
fn reason(error: &Error) -> Option<&str> {
    match &error.data {
        oxleaf::action::ErrorData::Conflict { reason, .. }
        | oxleaf::action::ErrorData::NotAllowedHere { reason, .. } => Some(reason),
        _ => None,
    }
}

#[test]
fn ac_store_24_every_storage_error_has_its_kind_and_reason() {
    let a = leaf("aaaaaaaa-0000-4000-8000-000000000001");
    let b = leaf("bbbbbbbb-0000-4000-8000-000000000002");
    let user: UserId = "cccccccc-0000-4000-8000-000000000003"
        .parse()
        .expect("an id");
    let token: TokenId = "dddddddd-0000-4000-8000-000000000004"
        .parse()
        .expect("an id");
    let site = || "lab-en".to_owned();
    let field = || "rank".to_owned();
    let errors = vec![
        StorageError::UnsupportedDatabase {
            driver: "mysql".to_owned(),
        },
        StorageError::Stale {
            current: Version::new(2).expect("a version"),
            actor: StampActor::Token(token),
            names: StampNames {
                user: Some(user),
                name: Some("Paula Publisher".to_owned()),
                token_name: Some("Content agent".to_owned()),
            },
            at: "2026-12-01T12:00:05Z".parse().expect("a time"),
        },
        StorageError::NotFound {
            leaf: Some(a),
            site: Some(site()),
        },
        StorageError::Trashed { leaf: a, item: b },
        StorageError::NotLocalized {
            leaf: a,
            site: site(),
        },
        StorageError::AlreadyLocalized {
            leaf: a,
            site: site(),
        },
        StorageError::ParentNotLocalized {
            parent: b,
            site: site(),
        },
        StorageError::ParentTrashed { parent: b },
        StorageError::PathTaken {
            site: site(),
            path: "/box/alpha".to_owned(),
            by: b,
        },
        StorageError::NoScheduledSnapshot {
            leaf: a,
            site: site(),
        },
        StorageError::CycleMove { leaf: a, target: b },
        StorageError::CrossGroup {
            leaf: a,
            target_group: "solo".to_owned(),
        },
        StorageError::AreaMismatch { leaf: a },
        StorageError::TooDeep { depth: 33 },
        StorageError::PathTooLong {
            site: site(),
            bytes: 1025,
        },
        StorageError::InvalidSlug {
            slug: "a/b".to_owned(),
        },
        StorageError::InvalidDocument {
            reason: "U+0000".to_owned(),
        },
        StorageError::DocumentTooLarge {
            bytes: 1_048_577,
            max: 1_048_576,
        },
        StorageError::UnknownSite {
            site: "nowhere".to_owned(),
        },
        StorageError::UnknownContentType {
            content_type: "nope".to_owned(),
        },
        StorageError::Query(QueryError::SiteRequired),
        StorageError::Query(QueryError::UnknownField {
            field: "nope".to_owned(),
            content_type: "item".to_owned(),
        }),
        StorageError::Query(QueryError::NotIndexed {
            field: "note".to_owned(),
            content_type: "item".to_owned(),
        }),
        StorageError::Query(QueryError::NotSortable { field: field() }),
        StorageError::Query(QueryError::TypeMismatch {
            field: field(),
            expected: "number".to_owned(),
        }),
        StorageError::Query(QueryError::IndexStale {
            content_type: "item".to_owned(),
        }),
        StorageError::Query(QueryError::InvalidQuery {
            reason: "limit".to_owned(),
        }),
        StorageError::Query(QueryError::Decode {
            leaf: a,
            site: site(),
            message: "not JSON".to_owned(),
        }),
        StorageError::Busy,
        StorageError::Database {
            message: "connection refused".to_owned(),
        },
    ];

    for error in errors {
        let (kind, code) = expected(&error);
        let converted = Error::from(error.clone());
        assert_eq!(converted.kind, kind, "{error:?}");
        assert_eq!(reason(&converted), code, "{error:?}");
    }
}

fn at(text: &str) -> Timestamp {
    text.parse().expect("a time")
}

/// An unchecked write of a working draft with the stamp of `Lab/base`.
fn unchecked(slug: &str, fields: Value) -> DraftWrite {
    DraftWrite {
        expected: None,
        document: document(slug, fields),
        stamp: lab::stamp(),
    }
}

/// The summary of a leaf on a site through any read source.
async fn head(read: &dyn StorageRead, leaf: LeafId, site: &str) -> LeafSummary {
    read.head(leaf, site)
        .await
        .expect("head")
        .unwrap_or_else(|| panic!("no row for {leaf} on {site}"))
}

/// One column of the `oxleaf_localizations` row of a leaf on a site.
async fn localization_column(app: &TestApp, leaf: LeafId, site: &str, column: &str) -> Value {
    let rows = app
        .database()
        .query(
            &format!("SELECT {column} FROM oxleaf_localizations WHERE leaf_id = $1 AND site = $2"),
            &[json!(leaf), json!(site)],
        )
        .await;
    rows.first()
        .and_then(|row| row.get(column).cloned())
        .unwrap_or_else(|| panic!("no localization row for {leaf} on {site}"))
}

/// One column of a stored copy (`draft`, `live` or `scheduled`).
async fn document_column(
    app: &TestApp,
    leaf: LeafId,
    site: &str,
    variant: &str,
    column: &str,
) -> Value {
    let rows = app
        .database()
        .query(
            &format!(
                "SELECT {column} FROM oxleaf_documents \
                 WHERE leaf_id = $1 AND site = $2 AND variant = $3"
            ),
            &[json!(leaf), json!(site), json!(variant)],
        )
        .await;
    rows.first()
        .and_then(|row| row.get(column).cloned())
        .unwrap_or_else(|| panic!("no {variant} row for {leaf} on {site}"))
}

/// A new leaf `x` of content type `item` under `lab.box` (appended unless `index` says).
async fn new_item(tx: &mut Tx, index: Option<u32>) -> LeafId {
    let x = LeafId::new();
    tx.create_leaf(NewLeaf {
        id: x,
        site_group: "lab".to_owned(),
        content_type: "item".to_owned(),
        parent: ParentRef::Leaf(id("lab.box")),
        index,
        stamp: lab::stamp(),
    })
    .await
    .expect("x created");
    x
}

/// A new localization with the stamp of `Lab/base`.
fn localization(slug: &str, fields: Value) -> NewLocalization {
    NewLocalization {
        document: document(slug, fields),
        stamp: lab::stamp(),
    }
}

#[laravel::test]
async fn ac_store_06_a_stamp_time_is_stored_to_the_millisecond() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    let mut write = unchecked("charlie", lab::fields("lab.c", "lab-en"));
    write.stamp.at = at("2026-12-01T12:00:00.123456Z");
    tx.write_draft(id("lab.c"), "lab-en", write)
        .await
        .expect("written");
    tx.commit().await.expect("committed");

    let summary = head(&*storage, id("lab.c"), "lab-en").await;
    assert_eq!(
        summary.draft_updated_at,
        Some(at("2026-12-01T12:00:00.123Z"))
    );
}

#[laravel::test]
async fn ac_store_91_a_connection_that_keeps_less_than_milliseconds_is_refused() {
    let app = lab_app().await;
    let manager = app.resolve::<laravel::db::DatabaseManager>();
    let config = manager
        .configuration(&manager.default_connection_name())
        .expect("the default connection")
        .time_precision(0);
    let connection = manager.connect(config).expect("a connection handle");

    let opened = oxleaf::storage::open(
        connection,
        app.resolve::<oxleaf::schema::SchemaDescription>(),
        app.resolve::<oxleaf::site::SiteRegistry>(),
        app.resolve::<dyn oxleaf::clock::Clock>(),
    );

    let Err(error) = opened else {
        panic!("a connection with time_precision 0 opened a storage");
    };
    assert!(
        matches!(error, StorageError::UnsupportedDatabase { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("time_precision 0"), "{error}");
}

#[laravel::test]
async fn ac_store_92_times_order_and_compare_by_their_instant_around_a_whole_second() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    for (leaf, seen_at) in [
        ("lab.a", "2026-12-01T12:00:00.100Z"),
        ("lab.b", "2026-12-01T12:00:00.001Z"),
        ("lab.c", "2026-12-01T11:59:59.999Z"),
        ("lab.d", "2026-12-01T12:00:00Z"),
    ] {
        let mut document = tx
            .load(id(leaf), "lab-en", Variant::Draft)
            .await
            .expect("loaded")
            .expect("a working draft")
            .document;
        document.fields.insert("seen_at".to_owned(), json!(seen_at));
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
        .unwrap_or_else(|error| panic!("{leaf}: {error}"));
    }
    tx.commit().await.expect("committed");
    let names = async |spec: QuerySpec| -> Vec<&'static str> {
        storage
            .find(&spec)
            .await
            .unwrap_or_else(|error| panic!("{spec:?}: {error}"))
            .summaries
            .iter()
            .map(|summary| lab_name(summary.id))
            .collect()
    };
    let by_seen_at = |descending: bool| {
        let mut spec = draft_items_where(oxleaf::query::Filter::NotNull("seen_at".to_owned()));
        spec.filters.clear();
        spec.order = vec![oxleaf::query::OrderKey {
            by: oxleaf::query::OrderBy::Key("seen_at".to_owned()),
            descending,
        }];
        spec
    };

    let ascending = names(by_seen_at(false)).await;
    let descending = names(by_seen_at(true)).await;
    let equal = names(draft_items_where(oxleaf::query::Filter::Eq(
        "seen_at".to_owned(),
        oxleaf::storage::IndexValue::DateTime(at("2026-12-01T12:00:00.100Z")),
    )))
    .await;

    assert_eq!(ascending, ["lab.c", "lab.d", "lab.b", "lab.a"]);
    assert_eq!(descending, ["lab.a", "lab.b", "lab.d", "lab.c"]);
    assert_eq!(equal, ["lab.a"]);
}

#[laravel::test]
async fn ac_store_11_lab_base_has_two_trees_and_eight_leaves() {
    let app = lab::base_app().await;

    let trees: Vec<Value> = app
        .database()
        .query(
            "SELECT site_group FROM oxleaf_trees ORDER BY site_group",
            &[],
        )
        .await
        .into_iter()
        .filter_map(|row| row.get("site_group").cloned())
        .collect();
    let leaves = app
        .database()
        .query("SELECT content_type FROM oxleaf_leaves", &[])
        .await;
    let conf = app
        .database()
        .query(
            "SELECT area, parent_id, depth FROM oxleaf_leaves WHERE id = $1",
            &[json!(id("lab.conf"))],
        )
        .await;

    assert_eq!(trees, [json!("lab"), json!("solo")]);
    assert_eq!(leaves.len(), 8);
    for row in &leaves {
        let content_type = row.get("content_type").and_then(Value::as_str);
        assert!(
            matches!(content_type, Some("folder" | "item" | "datum")),
            "{row:?}"
        );
    }
    assert_eq!(conf.len(), 1);
    assert_eq!(conf[0].get("area"), Some(&json!("data")));
    assert_eq!(conf[0].get("parent_id"), Some(&Value::Null));
    assert_eq!(conf[0].get("depth"), Some(&json!(1)));
}

#[laravel::test]
async fn ac_store_12_a_document_is_stored_whole_in_its_envelope() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let fields = json!({
        "title": "Charlie",
        "code": "c-3",
        "rank": 2,
        "legacy_x": { "b": 1, "a": [true, null] }
    });
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(id("lab.c"), "lab-en", unchecked("charlie", fields.clone()))
        .await
        .expect("written");
    tx.commit().await.expect("committed");
    let loaded = storage
        .load(id("lab.c"), "lab-en", Variant::Draft)
        .await
        .expect("load")
        .expect("the working draft");
    let body = document_column(&app, id("lab.c"), "lab-en", "draft", "body").await;

    assert_eq!(loaded.document, document("charlie", fields.clone()));
    // SQLite holds the text, Postgres `jsonb`.
    let body = match body {
        Value::String(text) => serde_json::from_str::<Value>(&text).expect("JSON"),
        other => other,
    };
    let envelope = body.as_object().expect("an object");
    let mut members: Vec<&str> = envelope.keys().map(String::as_str).collect();
    members.sort_unstable();
    assert_eq!(members, ["fields", "format", "slug"]);
    assert_eq!(envelope.get("format"), Some(&json!(1)));
    assert_eq!(envelope.get("slug"), Some(&json!("charlie")));
    assert_eq!(envelope.get("fields"), Some(&fields));
}

#[laravel::test]
async fn ac_store_13_the_hash_and_size_are_those_of_the_canonical_form() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(
        id("lab.c"),
        "lab-en",
        unchecked("t", json!({ "title": "T" })),
    )
    .await
    .expect("written");
    tx.commit().await.expect("committed");

    assert_eq!(
        localization_column(&app, id("lab.c"), "lab-en", "draft_hash").await,
        json!("79a9a13a1ba10c196ee4713c3adbda01ee22de70e6dc1c7efbb9270cc6715268")
    );
    assert_eq!(
        document_column(&app, id("lab.c"), "lab-en", "draft", "bytes").await,
        json!(46)
    );
}

#[laravel::test]
async fn ac_store_15_u0000_is_rejected_and_nothing_changes() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let version = head(&*storage, id("lab.c"), "lab-en").await.version;
    let hash = localization_column(&app, id("lab.c"), "lab-en", "draft_hash").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .write_draft(
            id("lab.c"),
            "lab-en",
            unchecked("charlie", json!({ "title": "Charlie", "note": "a\u{0}b" })),
        )
        .await;

    assert!(
        matches!(result, Err(StorageError::InvalidDocument { .. })),
        "{result:?}"
    );
    // The transaction stays usable and committing it changes nothing.
    assert_eq!(head(&tx, id("lab.c"), "lab-en").await.version, version);
    tx.commit().await.expect("committed");
    assert_eq!(
        head(&*storage, id("lab.c"), "lab-en").await.version,
        version
    );
    assert_eq!(
        localization_column(&app, id("lab.c"), "lab-en", "draft_hash").await,
        hash
    );
}

/// The fields `{"note": "aaa…", "title": "Charlie"}` whose envelope with the slug `charlie` is
/// `bytes` long in canonical JSON.
fn charlie_of_size(bytes: usize) -> Value {
    let empty = r#"{"fields":{"note":"","title":"Charlie"},"format":1,"slug":"charlie"}"#.len();
    json!({ "title": "Charlie", "note": "a".repeat(bytes - empty) })
}

#[laravel::test]
async fn ac_store_16_an_envelope_of_exactly_1_mib_is_stored() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(
        id("lab.c"),
        "lab-en",
        unchecked("charlie", charlie_of_size(1_048_576)),
    )
    .await
    .expect("the write succeeds");
    tx.commit().await.expect("committed");

    assert_eq!(
        document_column(&app, id("lab.c"), "lab-en", "draft", "bytes").await,
        json!(1_048_576)
    );
}

#[laravel::test]
async fn ac_store_17_an_envelope_above_1_mib_is_rejected() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let version = head(&*storage, id("lab.c"), "lab-en").await.version;
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .write_draft(
            id("lab.c"),
            "lab-en",
            unchecked("charlie", charlie_of_size(1_048_577)),
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(
        result,
        Err(StorageError::DocumentTooLarge {
            bytes: 1_048_577,
            max: 1_048_576
        })
    );
    assert_eq!(
        head(&*storage, id("lab.c"), "lab-en").await.version,
        version
    );
}

#[laravel::test]
async fn ac_store_18_the_draft_and_live_titles_are_stored() {
    let app = lab::base_app().await;

    let summary = head(&*app.storage(), id("lab.d"), "lab-en").await;

    assert_eq!(summary.title, "Echo two");
    assert_eq!(summary.live_title.as_deref(), Some("Écho"));
    assert_eq!(summary.title_site, "lab-en");
}

#[laravel::test]
async fn ac_store_19_placeholders_follow_the_fallback_title() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut fields = lab::fields("lab.b", "lab-en");
    fields["title"] = json!("Bravo 2");
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(id("lab.b"), "lab-en", unchecked("bravo", fields))
        .await
        .expect("written");
    tx.commit().await.expect("committed");
    let entries = storage
        .localizations(id("lab.b"))
        .await
        .expect("localizations");

    let nl = entries
        .iter()
        .find(|entry| entry.site == "lab-nl")
        .expect("an entry for lab-nl");
    assert_eq!(nl.state, LocalizationState::Absent);
    assert_eq!(nl.title, "Bravo 2");
    assert_eq!(nl.title_site, "lab-en");
}

#[laravel::test]
async fn ac_store_20_localizations_come_in_site_order_with_placeholders() {
    let app = lab::base_app().await;

    let entries = app
        .storage()
        .localizations(id("lab.box"))
        .await
        .expect("localizations");

    let seen: Vec<(&str, LocalizationState, &str, &str)> = entries
        .iter()
        .map(|entry| {
            (
                entry.site.as_str(),
                entry.state,
                entry.title.as_str(),
                entry.title_site.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("lab-en", LocalizationState::Enabled, "Box", "lab-en"),
            ("lab-nl", LocalizationState::Enabled, "Doos", "lab-nl"),
            ("lab-de", LocalizationState::Absent, "Box", "lab-en"),
        ]
    );
}

#[laravel::test]
async fn ac_store_25_a_new_leaf_gets_a_localization_and_placeholders() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    let x = new_item(&mut tx, None).await;
    let version = tx
        .create_localization(
            x,
            "lab-en",
            localization("xray", json!({ "title": "Xray" })),
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(version, Ok(Version::FIRST));
    let summary = head(&*storage, x, "lab-en").await;
    assert_eq!(summary.state, LocalizationState::Enabled);
    assert_eq!(summary.path.as_deref(), Some("/box/xray"));
    assert_eq!(summary.status, Status::Draft);
    assert_eq!(summary.position, 4);
    assert_eq!(summary.depth, 3);
    let entries = storage.localizations(x).await.expect("localizations");
    let seen: Vec<(&str, LocalizationState, &str, &str)> = entries
        .iter()
        .map(|entry| {
            (
                entry.site.as_str(),
                entry.state,
                entry.title.as_str(),
                entry.title_site.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("lab-en", LocalizationState::Enabled, "Xray", "lab-en"),
            ("lab-nl", LocalizationState::Absent, "Xray", "lab-en"),
            ("lab-de", LocalizationState::Absent, "Xray", "lab-en"),
        ]
    );
}

#[laravel::test]
async fn ac_store_26_a_new_leaf_can_be_inserted_first() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    let x = new_item(&mut tx, Some(0)).await;
    tx.create_localization(
        x,
        "lab-en",
        localization("xray", json!({ "title": "Xray" })),
    )
    .await
    .expect("localized");
    tx.commit().await.expect("committed");

    let children = [x, id("lab.a"), id("lab.b"), id("lab.c"), id("lab.d")];
    let mut positions = Vec::new();
    for child in children {
        let summary = head(&*storage, child, "lab-en").await;
        assert_eq!(summary.parent, ParentRef::Leaf(id("lab.box")));
        positions.push((summary.position, child));
    }
    assert_eq!(
        positions
            .iter()
            .map(|(position, _)| *position)
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
    positions.sort_by_key(|(position, _)| *position);
    assert_eq!(
        positions
            .iter()
            .map(|(_, child)| *child)
            .collect::<Vec<_>>(),
        children
    );
}

#[laravel::test]
async fn ac_store_27_a_localization_needs_the_parent_localized() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let x = new_item(&mut tx, None).await;
    tx.create_localization(
        x,
        "lab-en",
        localization("xray", json!({ "title": "Xray" })),
    )
    .await
    .expect("localized on lab-en");

    let result = tx
        .create_localization(
            x,
            "lab-de",
            localization("xray", json!({ "title": "Xray" })),
        )
        .await;

    assert_eq!(
        result,
        Err(StorageError::ParentNotLocalized {
            parent: id("lab.box"),
            site: "lab-de".to_owned()
        })
    );
    assert_eq!(
        head(&tx, x, "lab-de").await.state,
        LocalizationState::Absent
    );
    tx.commit().await.expect("committed");
    assert_eq!(
        head(&*storage, x, "lab-de").await.state,
        LocalizationState::Absent
    );
}

#[laravel::test]
async fn ac_store_28_a_taken_path_is_refused() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let x = new_item(&mut tx, None).await;

    let result = tx
        .create_localization(x, "lab-en", localization("alpha", json!({ "title": "X" })))
        .await;

    assert_eq!(
        result,
        Err(StorageError::PathTaken {
            site: "lab-en".to_owned(),
            path: "/box/alpha".to_owned(),
            by: id("lab.a")
        })
    );
}

#[laravel::test]
async fn ac_store_29_a_path_is_taken_per_site() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let x = new_item(&mut tx, None).await;
    tx.create_localization(
        x,
        "lab-en",
        localization("xray", json!({ "title": "Xray" })),
    )
    .await
    .expect("localized on lab-en");

    let result = tx
        .create_localization(
            x,
            "lab-nl",
            localization("bravo", json!({ "title": "Bravo" })),
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(result, Ok(Version::FIRST));
    assert_eq!(
        head(&*storage, x, "lab-nl").await.path.as_deref(),
        Some("/doos/bravo")
    );
}

#[laravel::test]
async fn ac_store_30_a_tree_has_one_root_leaf() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .create_leaf(NewLeaf {
            id: LeafId::new(),
            site_group: "lab".to_owned(),
            content_type: "folder".to_owned(),
            parent: ParentRef::SiteRoot,
            index: None,
            stamp: lab::stamp(),
        })
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(
        result,
        Err(StorageError::PathTaken {
            site: "lab-en".to_owned(),
            path: "/".to_owned(),
            by: id("lab.root")
        })
    );
    assert_eq!(app.database().count("oxleaf_leaves").await, 8);
}

#[laravel::test]
async fn ac_store_31_a_localization_exists_once() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .create_localization(
            id("lab.a"),
            "lab-en",
            localization("alpha-2", json!({ "title": "Alpha" })),
        )
        .await;

    assert_eq!(
        result,
        Err(StorageError::AlreadyLocalized {
            leaf: id("lab.a"),
            site: "lab-en".to_owned()
        })
    );
}

#[laravel::test]
async fn ac_store_32_a_slug_has_no_slash_and_is_not_empty() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let x = new_item(&mut tx, None).await;

    let slashed = tx
        .create_localization(x, "lab-en", localization("a/b", json!({ "title": "X" })))
        .await;
    let empty = tx
        .create_localization(x, "lab-en", localization("", json!({ "title": "X" })))
        .await;

    assert!(
        matches!(slashed, Err(StorageError::InvalidSlug { .. })),
        "{slashed:?}"
    );
    assert!(
        matches!(empty, Err(StorageError::InvalidSlug { .. })),
        "{empty:?}"
    );
}

#[laravel::test]
async fn ac_store_33_a_data_leaf_lives_under_data() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let extra = LeafId::new();

    tx.create_leaf(NewLeaf {
        id: extra,
        site_group: "lab".to_owned(),
        content_type: "datum".to_owned(),
        parent: ParentRef::DataRoot,
        index: None,
        stamp: lab::stamp(),
    })
    .await
    .expect("created");
    tx.create_localization(
        extra,
        "lab-en",
        localization("extra", json!({ "name": "Extra", "value": "v2" })),
    )
    .await
    .expect("localized");
    tx.commit().await.expect("committed");

    let summary = head(&*storage, extra, "lab-en").await;
    assert_eq!(summary.path.as_deref(), Some("/_data/extra"));
    assert_eq!(summary.parent, ParentRef::DataRoot);
    assert_eq!(summary.depth, 1);
    assert_eq!(summary.position, 1);
    assert_eq!(
        head(&*storage, id("lab.conf"), "lab-en")
            .await
            .path
            .as_deref(),
        Some("/_data/conf")
    );
}

#[laravel::test]
async fn ac_store_60_a_leaf_deeper_than_32_is_refused() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let mut parent = id("lab.box");
    for n in 1..=30 {
        let folder = LeafId::new();
        tx.create_leaf(NewLeaf {
            id: folder,
            site_group: "lab".to_owned(),
            content_type: "folder".to_owned(),
            parent: ParentRef::Leaf(parent),
            index: None,
            stamp: lab::stamp(),
        })
        .await
        .unwrap_or_else(|error| panic!("folder {n}: {error}"));
        tx.create_localization(
            folder,
            "lab-en",
            localization(&format!("f{n}"), json!({ "title": format!("F{n}") })),
        )
        .await
        .unwrap_or_else(|error| panic!("folder {n} localized: {error}"));
        parent = folder;
    }
    assert_eq!(head(&tx, parent, "lab-en").await.depth, 32);

    let result = tx
        .create_leaf(NewLeaf {
            id: LeafId::new(),
            site_group: "lab".to_owned(),
            content_type: "folder".to_owned(),
            parent: ParentRef::Leaf(parent),
            index: None,
            stamp: lab::stamp(),
        })
        .await;

    assert_eq!(result, Err(StorageError::TooDeep { depth: 33 }));
}

#[laravel::test]
async fn the_app_has_one_storage_on_its_own_database() {
    let app = lab_app().await;

    let storage = app.storage();

    let backend = match app.db() {
        Db::Sqlite => Backend::Sqlite,
        Db::Postgres => Backend::Postgres,
    };
    assert_eq!(storage.backend(), backend);
    assert!(Arc::ptr_eq(&storage, &app.resolve::<dyn Storage>()));
    assert_eq!(storage.statements_executed(), 0);
}

#[laravel::test]
async fn a_transaction_begins_commits_and_rolls_back_without_counting() {
    let app = lab_app().await;
    let storage = app.storage();

    // The first `begin` also checks the database's version (Postgres 16, SQLite 3.35 with FTS5).
    let tx = storage.begin().await.expect("a transaction");
    tx.commit().await.expect("committed");
    let tx = storage.begin().await.expect("a transaction");
    tx.rollback().await.expect("rolled back");
    drop(storage.begin().await.expect("a transaction"));

    assert_eq!(storage.statements_executed(), 0);
}

/// One row of `oxleaf_index_state` through the framework handle; the time binds as a time.
async fn insert_scope(tx: &mut oxleaf::storage::Tx, scope: &str) -> u64 {
    framework_execute(
        tx,
        "INSERT INTO oxleaf_index_state (scope, fingerprint, rebuilt_at) VALUES ($1, $2, $3)",
        &[json!(scope), json!("f"), json!("2026-12-01T12:00:00.000Z")],
    )
    .await
}

#[laravel::test]
async fn a_row_written_through_the_framework_handle_follows_the_transaction() {
    let app = lab_app().await;
    let storage = app.storage();

    let mut dropped = storage.begin().await.expect("a transaction");
    assert_eq!(insert_scope(&mut dropped, "dropped").await, 1);
    drop(dropped);

    let mut committed = storage.begin().await.expect("a transaction");
    assert_eq!(insert_scope(&mut committed, "committed").await, 1);
    committed.commit().await.expect("committed");

    let scopes: Vec<_> = app
        .database()
        .query("SELECT scope FROM oxleaf_index_state", &[])
        .await
        .into_iter()
        .filter_map(|row| row.get("scope").and_then(Value::as_str).map(str::to_owned))
        .collect();
    assert_eq!(scopes, ["committed"]);
    // Rows other modules write are not storage's statements.
    assert_eq!(storage.statements_executed(), 0);
}

#[laravel::test]
async fn sqlite_connections_wait_at_least_5_seconds_for_a_lock() {
    let app = lab_app().await;
    if app.db() != Db::Sqlite {
        return;
    }

    let rows = app.database().query("PRAGMA busy_timeout", &[]).await;
    let timeout = rows
        .first()
        .and_then(|row| row.values().next())
        .and_then(Value::as_i64)
        .expect("a busy timeout");
    assert!(timeout >= 5000, "busy_timeout is {timeout} ms");
}

#[laravel::test]
async fn sqlite_connections_enforce_foreign_keys() {
    let app = lab_app().await;
    if app.db() != Db::Sqlite {
        return;
    }

    let rows = app.database().query("PRAGMA foreign_keys", &[]).await;
    assert_eq!(
        rows.first().and_then(|row| row.values().next()),
        Some(&json!(1))
    );
}

#[laravel::test]
async fn the_lab_schemas_declare_what_storage_md_lists() {
    let lab = lab_app().await;
    let description = lab.resolve::<oxleaf::schema::SchemaDescription>();
    let handles: Vec<&str> = description
        .content_types()
        .iter()
        .map(|content_type| content_type.handle.as_str())
        .collect();
    assert_eq!(handles, ["datum", "folder", "item"]);
    let item = description.content_type("item").expect("item");
    let indexed: Vec<&str> = item
        .fields
        .iter()
        .filter(|field| field.indexed)
        .map(|field| field.handle.as_str())
        .collect();
    assert_eq!(
        indexed,
        [
            "code", "rank", "flag", "seen_at", "kind", "tags", "mail", "body"
        ]
    );
    assert_eq!(
        description
            .content_type("datum")
            .map(|datum| datum.title.as_str()),
        Some("name")
    );
    let sites: Vec<String> = lab
        .resolve::<oxleaf::site::SiteRegistry>()
        .sites()
        .map(|site| site.handle().to_owned())
        .collect();
    assert_eq!(sites, ["lab-en", "lab-nl", "lab-de", "solo-en"]);

    let v2 = TestApp::builder()
        .configure(lab::configure_v2)
        .build()
        .await;
    let note = v2
        .resolve::<oxleaf::schema::SchemaDescription>()
        .content_type("item")
        .and_then(|item| item.field("note").map(|note| note.indexed));
    assert_eq!(note, Some(true));

    let sites4 = TestApp::builder()
        .configure(lab::configure_sites4)
        .build()
        .await;
    let lab_sites: Vec<String> = sites4
        .resolve::<oxleaf::site::SiteRegistry>()
        .group("lab")
        .expect("the group lab")
        .sites()
        .iter()
        .map(|site| site.handle().to_owned())
        .collect();
    assert_eq!(lab_sites, ["lab-en", "lab-nl", "lab-de", "lab-fr"]);
}

#[test]
fn a_parent_has_storages_own_json_form() {
    let leaf = leaf("aaaaaaaa-0000-4000-8000-000000000001");

    assert_eq!(
        serde_json::to_value(ParentRef::SiteRoot).expect("JSON"),
        Value::Null
    );
    assert_eq!(
        serde_json::to_value(ParentRef::DataRoot).expect("JSON"),
        json!("_data")
    );
    assert_eq!(
        serde_json::to_value(ParentRef::Leaf(leaf)).expect("JSON"),
        json!("aaaaaaaa-0000-4000-8000-000000000001")
    );
    for parent in [
        ParentRef::SiteRoot,
        ParentRef::DataRoot,
        ParentRef::Leaf(leaf),
    ] {
        let json = serde_json::to_string(&parent).expect("JSON");
        assert_eq!(
            serde_json::from_str::<ParentRef>(&json).expect("reads"),
            parent
        );
    }
    assert!(serde_json::from_str::<ParentRef>(r#""data""#).is_err());
}

#[test]
fn fixture_ids_are_version_5_uuids_of_their_names() {
    let a = fixture_id("lab.a");

    assert_eq!(a.to_string(), "724905c4-6232-53f9-bc58-f6f9f52c28d4");
    assert_eq!(a.get_version_num(), 5);
    assert_eq!(id("lab.a").to_string(), a.to_string());
    assert_ne!(fixture_id("lab.b"), a);
}

#[laravel::test]
async fn lab_base_holds_what_storage_md_lists() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let database = app.database();
    let count = |sql: &'static str| {
        let database = database.clone();
        async move {
            database.query(sql, &[]).await[0]
                .get("n")
                .and_then(Value::as_i64)
                .expect("a count")
        }
    };

    assert_eq!(
        count("SELECT count(*) AS n FROM oxleaf_localizations WHERE state <> 'absent'").await,
        12
    );
    assert_eq!(
        count("SELECT count(*) AS n FROM oxleaf_localizations WHERE state = 'absent'").await,
        10
    );
    assert_eq!(
        count("SELECT count(*) AS n FROM oxleaf_documents WHERE variant = 'draft'").await,
        12
    );
    assert_eq!(
        count("SELECT count(*) AS n FROM oxleaf_documents WHERE variant = 'live'").await,
        9
    );
    assert_eq!(
        count("SELECT count(*) AS n FROM oxleaf_documents WHERE variant = 'scheduled'").await,
        0
    );
    assert_eq!(
        count("SELECT count(*) AS n FROM oxleaf_revisions").await,
        22
    );

    // Every leaf in creation (`seq`) order.
    let seq: Vec<Value> = database
        .query("SELECT id FROM oxleaf_leaves ORDER BY seq", &[])
        .await
        .into_iter()
        .filter_map(|row| row.get("id").cloned())
        .collect();
    let leaves: Vec<Value> = lab::LEAVES.iter().map(|name| json!(id(name))).collect();
    assert_eq!(seq, leaves);

    // Paths, statuses and titles per localization.
    let expected = [
        ("lab.root", "lab-en", "/", Status::Published, "Root"),
        ("lab.root", "lab-nl", "/", Status::Published, "Wortel"),
        ("lab.root", "lab-de", "/", Status::Published, "Wurzel"),
        ("lab.box", "lab-en", "/box", Status::Published, "Box"),
        ("lab.box", "lab-nl", "/doos", Status::Draft, "Doos"),
        ("lab.a", "lab-en", "/box/alpha", Status::Published, "Alpha"),
        ("lab.a", "lab-nl", "/doos/alfa", Status::Draft, "Alfa"),
        ("lab.b", "lab-en", "/box/bravo", Status::Published, "Bravo"),
        ("lab.c", "lab-en", "/box/charlie", Status::Draft, "Charlie"),
        ("lab.d", "lab-en", "/box/echo", Status::Changed, "Echo two"),
        (
            "lab.conf",
            "lab-en",
            "/_data/conf",
            Status::Published,
            "Config",
        ),
        ("solo.root", "solo-en", "/", Status::Published, "Solo"),
    ];
    for (name, site, path, status, title) in expected {
        let summary = head(&*storage, id(name), site).await;
        assert_eq!(summary.path.as_deref(), Some(path), "{name} on {site}");
        assert_eq!(summary.status, status, "{name} on {site}");
        assert_eq!(summary.title, title, "{name} on {site}");
        assert_eq!(
            summary.state,
            LocalizationState::Enabled,
            "{name} on {site}"
        );
        assert!(summary.reachable, "{name} on {site}");
        assert_eq!(summary.draft_actor, Some(StampActor::System));
        assert_eq!(summary.draft_actor_names, StampNames::default());
        assert_eq!(summary.draft_updated_at, Some(lab::base_time()));
    }
    let positions = [
        ("lab.root", 0, 1, ParentRef::SiteRoot),
        ("lab.box", 0, 2, ParentRef::Leaf(id("lab.root"))),
        ("lab.a", 0, 3, ParentRef::Leaf(id("lab.box"))),
        ("lab.b", 1, 3, ParentRef::Leaf(id("lab.box"))),
        ("lab.c", 2, 3, ParentRef::Leaf(id("lab.box"))),
        ("lab.d", 3, 3, ParentRef::Leaf(id("lab.box"))),
        ("lab.conf", 0, 1, ParentRef::DataRoot),
    ];
    for (name, position, depth, parent) in positions {
        let summary = head(&*storage, id(name), "lab-en").await;
        assert_eq!(
            (summary.position, summary.depth, summary.parent),
            (position, depth, parent),
            "{name}"
        );
    }

    // `lab.d`: revisions 1 (created), 2 (published, the live version) and 3 (updated).
    let d = head(&*storage, id("lab.d"), "lab-en").await;
    assert_eq!(d.version, Version::new(2));
    assert_eq!(
        (d.last_revision, d.draft_revision, d.live_revision),
        (3, Some(3), Some(2))
    );
    assert_eq!(d.published_at, Some(lab::base_time()));
    let revisions = storage
        .revisions(id("lab.d"), "lab-en")
        .await
        .expect("revisions");
    let seen: Vec<(u32, &str, &str)> = revisions
        .iter()
        .map(|meta| (meta.number, meta.event.as_str(), meta.title.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            (3, "updated", "Echo two"),
            (2, "published", "Écho"),
            (1, "created", "Écho")
        ]
    );
    for meta in &revisions {
        assert_eq!(meta.actor, StampActor::System);
        assert_eq!(meta.source, StampSource::Cli);
        assert_eq!(meta.created_at, lab::base_time());
        assert_eq!(meta.id, lab::revision_id("lab.d", "lab-en", meta.number));
    }
    let live = storage
        .revision(id("lab.d"), "lab-en", 2)
        .await
        .expect("revision")
        .expect("revision 2");
    assert_eq!(
        live.document,
        document("echo", lab::fields("lab.d", "lab-en"))
    );

    // A placeholder: no slug, path or version; the display title of the first localized site.
    let de = head(&*storage, id("lab.a"), "lab-de").await;
    assert_eq!(de.state, LocalizationState::Absent);
    assert_eq!((de.slug, de.path, de.version), (None, None, None));
    assert_eq!(de.status, Status::Disabled);
    assert!(!de.reachable);
    assert_eq!(
        (de.title.as_str(), de.title_site.as_str()),
        ("Alpha", "lab-en")
    );
}

#[laravel::test]
async fn lab_base_documents_pass_the_save_tier() {
    struct KnowsNothing;
    impl oxleaf::schema::RefLookup for KnowsNothing {
        fn leaf(&self, _: LeafId) -> Option<oxleaf::schema::LeafFacts> {
            None
        }
        fn asset(&self, _: AssetId) -> Option<oxleaf::schema::AssetFacts> {
            None
        }
    }
    let app = lab::base_app().await;
    let description = app.resolve::<oxleaf::schema::SchemaDescription>();
    let storage = app.storage();

    for (name, site, _) in lab::LOCALIZATIONS {
        let summary = head(&*storage, id(name), site).await;
        let stored = storage
            .load(id(name), site, Variant::Draft)
            .await
            .expect("load")
            .expect("a working draft");
        let problems = description
            .problems(
                &summary.content_type,
                &stored.document.fields,
                &KnowsNothing,
            )
            .expect("a known content type");
        let save: Vec<_> = problems
            .iter()
            .filter(|problem| problem.tier == oxleaf::schema::Tier::Save)
            .collect();
        assert!(save.is_empty(), "{name} on {site}: {save:?}");
    }
}

#[laravel::test]
async fn reads_by_path_and_id_follow_the_published_and_working_draft_rules() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let path = |site: &'static str, path: &'static str, variant: Variant| {
        let storage = Arc::clone(&storage);
        async move {
            storage
                .resolve_path(site, path, variant)
                .await
                .expect("resolve_path")
                .map(|stored| {
                    let title = stored.document.fields.get("title").cloned();
                    (stored.summary.id, title.unwrap_or(Value::Null))
                })
        }
    };

    assert_eq!(
        path("lab-en", "/box/echo", Variant::Live).await,
        Some((id("lab.d"), json!("Écho")))
    );
    assert_eq!(
        path("lab-en", "/box/echo", Variant::Draft).await,
        Some((id("lab.d"), json!("Echo two")))
    );
    assert_eq!(path("lab-en", "/box/charlie", Variant::Live).await, None);
    assert_eq!(
        path("lab-en", "/box/charlie", Variant::Draft).await,
        Some((id("lab.c"), json!("Charlie")))
    );
    assert_eq!(path("lab-en", "/box/Echo", Variant::Live).await, None);
    assert_eq!(path("lab-en", "/box/echo/", Variant::Live).await, None);
    assert_eq!(
        path("lab-en", "/_data/conf", Variant::Live)
            .await
            .map(|(leaf, _)| leaf),
        Some(id("lab.conf"))
    );
    let live = storage
        .load(id("lab.a"), "lab-en", Variant::Live)
        .await
        .expect("load")
        .expect("the live version");
    let draft = storage
        .load(id("lab.a"), "lab-en", Variant::Draft)
        .await
        .expect("load")
        .expect("the working draft");
    assert_eq!(live.hash, draft.hash);
    assert_eq!(live.written_at, lab::base_time());
    assert!(
        storage
            .load(id("lab.a"), "lab-nl", Variant::Live)
            .await
            .expect("load")
            .is_none()
    );
    assert!(
        storage
            .load(id("lab.a"), "lab-de", Variant::Draft)
            .await
            .expect("load")
            .is_none()
    );

    let ancestors: Vec<LeafId> = storage
        .ancestors(id("lab.a"), "lab-en")
        .await
        .expect("ancestors")
        .iter()
        .map(|summary| summary.id)
        .collect();
    assert_eq!(ancestors, [id("lab.root"), id("lab.box")]);
    assert!(
        storage
            .ancestors(id("lab.conf"), "lab-en")
            .await
            .expect("ancestors")
            .is_empty()
    );
    assert!(
        storage
            .ancestors(id("lab.root"), "lab-en")
            .await
            .expect("ancestors")
            .is_empty()
    );
    assert_eq!(storage.descendant_count(id("lab.root"), false).await, Ok(5));
    assert_eq!(storage.descendant_count(id("lab.box"), true).await, Ok(4));
    assert_eq!(storage.descendant_count(id("lab.a"), false).await, Ok(0));
}

#[laravel::test]
async fn a_checked_write_is_stale_with_the_stamp_that_produced_the_version() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let v = head(&*storage, id("lab.c"), "lab-en")
        .await
        .version
        .expect("a version");
    let eddie = UserId::from_uuid(fixture_id("user.eddie")).expect("an id");
    let names = StampNames {
        user: Some(eddie),
        name: Some("Eddie Editor".to_owned()),
        token_name: None,
    };
    let stamp = Stamp {
        actor: StampActor::User(eddie),
        source: StampSource::Admin,
        at: at("2026-12-01T12:00:05Z"),
        names: names.clone(),
    };
    let mut tx = storage.begin().await.expect("a transaction");

    assert_eq!(tx.check_version(id("lab.c"), "lab-en", v).await, Ok(()));
    let first = tx
        .write_draft(
            id("lab.c"),
            "lab-en",
            DraftWrite {
                expected: Some(v),
                document: document("charlie", json!({ "title": "First" })),
                stamp,
            },
        )
        .await;
    let second = tx
        .write_draft(
            id("lab.c"),
            "lab-en",
            DraftWrite {
                expected: Some(v),
                document: document("charlie", json!({ "title": "Second" })),
                stamp: lab::stamp(),
            },
        )
        .await;
    let checked = tx.check_version(id("lab.c"), "lab-en", v).await;
    tx.commit().await.expect("committed");

    let next = Version::new(v.get() + 1).expect("a version");
    assert_eq!(first, Ok(next));
    let stale = StorageError::Stale {
        current: next,
        actor: StampActor::User(eddie),
        names: names.clone(),
        at: at("2026-12-01T12:00:05Z"),
    };
    assert_eq!(second, Err(stale.clone()));
    assert_eq!(checked, Err(stale));
    let summary = head(&*storage, id("lab.c"), "lab-en").await;
    assert_eq!(
        (summary.title.as_str(), summary.version),
        ("First", Some(next))
    );
    assert_eq!(summary.draft_actor, Some(StampActor::User(eddie)));
    assert_eq!(summary.draft_actor_names, names);
}

#[laravel::test]
async fn a_write_says_why_it_cannot_happen() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    let unknown = LeafId::new();

    let missing = tx
        .write_draft(unknown, "lab-en", unchecked("x", json!({})))
        .await;
    let other_group = tx
        .write_draft(id("lab.c"), "solo-en", unchecked("x", json!({})))
        .await;
    let placeholder = tx
        .write_draft(id("lab.c"), "lab-nl", unchecked("x", json!({})))
        .await;
    let check = tx
        .check_version(id("lab.c"), "lab-de", Version::FIRST)
        .await;

    assert_eq!(
        missing,
        Err(StorageError::NotFound {
            leaf: Some(unknown),
            site: Some("lab-en".to_owned())
        })
    );
    assert_eq!(
        other_group,
        Err(StorageError::NotFound {
            leaf: Some(id("lab.c")),
            site: Some("solo-en".to_owned())
        })
    );
    assert_eq!(
        placeholder,
        Err(StorageError::NotLocalized {
            leaf: id("lab.c"),
            site: "lab-nl".to_owned()
        })
    );
    assert_eq!(
        check,
        Err(StorageError::NotLocalized {
            leaf: id("lab.c"),
            site: "lab-de".to_owned()
        })
    );
    tx.commit().await.expect("the transaction is still usable");
}

#[laravel::test]
async fn several_sites_are_written_in_site_order_or_not_at_all() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let a = head(&*storage, id("lab.a"), "lab-en")
        .await
        .version
        .expect("en");
    let b = head(&*storage, id("lab.a"), "lab-nl")
        .await
        .version
        .expect("nl");
    let plus = |version: Version, n: u64| Version::new(version.get() + n).expect("a version");
    let write = |slug: &str, title: &str, expected: Option<Version>| DraftWrite {
        expected,
        document: document(slug, json!({ "title": title })),
        stamp: lab::stamp(),
    };
    let mut tx = storage.begin().await.expect("a transaction");

    let written = tx
        .write_drafts(
            id("lab.a"),
            vec![
                ("lab-nl".to_owned(), write("alfa", "Alfa 2", None)),
                ("lab-en".to_owned(), write("alpha", "Alpha 2", Some(a))),
            ],
        )
        .await;
    let refused = tx
        .write_drafts(
            id("lab.a"),
            vec![
                (
                    "lab-en".to_owned(),
                    write("alpha", "Alpha 3", Some(plus(a, 1))),
                ),
                ("lab-nl".to_owned(), write("alfa", "Alfa 3", Some(b))),
            ],
        )
        .await;
    tx.commit().await.expect("committed all the same");

    assert_eq!(
        written,
        Ok(vec![
            ("lab-en".to_owned(), plus(a, 1)),
            ("lab-nl".to_owned(), plus(b, 1))
        ])
    );
    assert!(
        matches!(refused, Err(StorageError::Stale { current, .. }) if current == plus(b, 1)),
        "{refused:?}"
    );
    let en = head(&*storage, id("lab.a"), "lab-en").await;
    let nl = head(&*storage, id("lab.a"), "lab-nl").await;
    assert_eq!(
        (en.version, en.title.as_str()),
        (Some(plus(a, 1)), "Alpha 2")
    );
    assert_eq!(
        (nl.version, nl.title.as_str()),
        (Some(plus(b, 1)), "Alfa 2")
    );
    // The placeholder on lab-de shows the title of lab-en, the first localized site.
    let de = head(&*storage, id("lab.a"), "lab-de").await;
    assert_eq!(
        (de.title.as_str(), de.title_site.as_str()),
        ("Alpha 2", "lab-en")
    );
}

#[laravel::test]
async fn the_live_version_and_the_scheduled_snapshot_are_copies() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let c = id("lab.c");
    let later = Stamp {
        at: at("2026-12-01T12:00:07Z"),
        ..lab::stamp()
    };
    let mut tx = storage.begin().await.expect("a transaction");
    let version = head(&tx, c, "lab-en").await.version;

    tx.snapshot_scheduled(c, "lab-en", lab::stamp())
        .await
        .expect("snapshot");
    let scheduled = head(&tx, c, "lab-en").await;
    let mut fields = lab::fields("lab.c", "lab-en");
    fields["title"] = json!("Charlie 2");
    tx.write_draft(c, "lab-en", unchecked("charlie", fields))
        .await
        .expect("written");
    let still = head(&tx, c, "lab-en").await;
    tx.publish(c, "lab-en", PublishFrom::Scheduled, later.clone())
        .await
        .expect("published from the snapshot");
    let published = head(&tx, c, "lab-en").await;
    let again = tx
        .publish(c, "lab-en", PublishFrom::Scheduled, later.clone())
        .await;
    let cleared = tx.clear_scheduled(c, "lab-en").await;
    tx.commit().await.expect("committed");

    assert_eq!(scheduled.status, Status::Scheduled);
    assert!(scheduled.has_scheduled);
    assert_eq!(still.status, Status::Scheduled);
    assert_eq!(published.live_title.as_deref(), Some("Charlie"));
    assert_eq!(published.title, "Charlie 2");
    assert_eq!(published.status, Status::Changed);
    assert!(!published.has_scheduled);
    assert_eq!(published.published_at, Some(at("2026-12-01T12:00:07Z")));
    assert_eq!(
        published.version,
        version.and_then(|v| Version::new(v.get() + 1))
    );
    assert_eq!(
        again,
        Err(StorageError::NoScheduledSnapshot {
            leaf: c,
            site: "lab-en".to_owned()
        })
    );
    assert_eq!(cleared, Ok(false));
    let live = storage
        .load(c, "lab-en", Variant::Live)
        .await
        .expect("load")
        .expect("a live version");
    assert_eq!(live.document.fields["title"], json!("Charlie"));

    // Publish the working draft, then take the live version back.
    let mut tx = storage.begin().await.expect("a transaction");
    tx.publish(c, "lab-en", PublishFrom::Draft, later.clone())
        .await
        .expect("published");
    let republished = head(&tx, c, "lab-en").await;
    tx.snapshot_scheduled(c, "lab-en", lab::stamp())
        .await
        .expect("snapshot");
    assert_eq!(tx.clear_scheduled(c, "lab-en").await, Ok(true));
    assert_eq!(tx.clear_scheduled(c, "lab-en").await, Ok(false));
    tx.unpublish(c, "lab-en", later.clone())
        .await
        .expect("unpublished");
    tx.unpublish(c, "lab-en", later)
        .await
        .expect("nothing to unpublish");
    let unpublished = head(&tx, c, "lab-en").await;
    tx.commit().await.expect("committed");

    assert_eq!(republished.status, Status::Published);
    assert_eq!(unpublished.status, Status::Draft);
    assert!(!unpublished.has_live);
    assert_eq!(unpublished.live_title, None);
    assert_eq!(unpublished.published_at, None);
    assert!(
        storage
            .load(c, "lab-en", Variant::Live)
            .await
            .expect("load")
            .is_none()
    );
    assert!(
        storage
            .resolve_path("lab-en", "/box/charlie", Variant::Live)
            .await
            .expect("resolve")
            .is_none()
    );
    assert_eq!(app.database().count("oxleaf_documents").await, 21);
}

#[laravel::test]
async fn revisions_are_numbered_copies_with_pointers() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let c = id("lab.c");
    let r = RevisionId::new();
    let new = |id: RevisionId, from: DocKind, at_text: &str| NewRevision {
        id,
        event: "updated".to_owned(),
        from,
        details: Some(json!({ "b": 1, "a": "x" })),
        autosave_run: Some(fixture_id("run.lab")),
        stamp: Stamp {
            at: at(at_text),
            ..lab::stamp()
        },
    };
    let mut tx = storage.begin().await.expect("a transaction");

    let appended = tx
        .append_revision(c, "lab-en", new(r, DocKind::Draft, "2026-12-01T12:00:01Z"))
        .await;
    let after_append = head(&tx, c, "lab-en").await;
    tx.publish(c, "lab-en", PublishFrom::Draft, lab::stamp())
        .await
        .expect("published");
    let after_publish = head(&tx, c, "lab-en").await;
    let hash = tx
        .revision(c, "lab-en", 2)
        .await
        .expect("revision")
        .expect("revision 2")
        .meta
        .hash;
    let mut fields = lab::fields("lab.c", "lab-en");
    fields["title"] = json!("Charlie 2");
    tx.write_draft(c, "lab-en", unchecked("charlie", fields))
        .await
        .expect("written");
    let after_write = head(&tx, c, "lab-en").await;
    let kept = tx
        .revision(c, "lab-en", 2)
        .await
        .expect("revision")
        .expect("revision 2");
    let no_snapshot = tx
        .set_revision_pointer(c, "lab-en", DocKind::Scheduled, Some(2))
        .await;
    let from_revision = tx
        .append_revision(
            c,
            "lab-en",
            new(RevisionId::new(), DocKind::Revision, "2026-12-01T12:00:02Z"),
        )
        .await;
    let no_live = tx
        .append_revision(
            id("lab.a"),
            "lab-nl",
            new(RevisionId::new(), DocKind::Live, "2026-12-01T12:00:02Z"),
        )
        .await;
    tx.replace_revision(
        r,
        DocKind::Draft,
        Stamp {
            at: at("2026-12-01T12:00:03Z"),
            ..lab::stamp()
        },
    )
    .await
    .expect("replaced");
    let unknown = tx
        .replace_revision(RevisionId::new(), DocKind::Draft, lab::stamp())
        .await;
    tx.set_revision_pointer(c, "lab-en", DocKind::Draft, Some(2))
        .await
        .expect("pointer set");
    let pointed = head(&tx, c, "lab-en").await;
    tx.commit().await.expect("committed");

    assert_eq!(appended, Ok(2));
    assert_eq!(
        (after_append.last_revision, after_append.draft_revision),
        (2, Some(2))
    );
    assert_eq!(
        (after_publish.draft_revision, after_publish.live_revision),
        (Some(2), Some(2))
    );
    assert_eq!(
        (after_write.draft_revision, after_write.live_revision),
        (None, Some(2))
    );
    assert_eq!(kept.document.fields["title"], json!("Charlie"));
    assert_eq!(kept.meta.hash, hash);
    assert!(
        matches!(no_snapshot, Err(StorageError::NotFound { .. })),
        "{no_snapshot:?}"
    );
    assert!(
        matches!(from_revision, Err(StorageError::InvalidDocument { .. })),
        "{from_revision:?}"
    );
    assert!(
        matches!(no_live, Err(StorageError::NotFound { .. })),
        "{no_live:?}"
    );
    assert_eq!(
        unknown,
        Err(StorageError::NotFound {
            leaf: None,
            site: None
        })
    );
    assert_eq!(pointed.draft_revision, Some(2));

    let revisions = storage.revisions(c, "lab-en").await.expect("revisions");
    assert_eq!(
        revisions.iter().map(|meta| meta.number).collect::<Vec<_>>(),
        [2, 1]
    );
    let replaced = &revisions[0];
    assert_eq!(replaced.id, r);
    assert_eq!(replaced.title, "Charlie 2");
    assert_eq!(replaced.created_at, at("2026-12-01T12:00:03Z"));
    assert_eq!(replaced.event, "updated");
    assert_eq!(replaced.actor, StampActor::System);
    assert_eq!(replaced.details, Some(json!({ "a": "x", "b": 1 })));
    assert_eq!(replaced.autosave_run, Some(fixture_id("run.lab")));
    assert_ne!(replaced.hash, hash);
    // `last_revision` of lab.a on lab-nl did not move when the copy was missing.
    assert_eq!(
        head(&*storage, id("lab.a"), "lab-nl").await.last_revision,
        1
    );
}

#[laravel::test]
async fn the_trash_keeps_everything_and_set_reads_leave_it_out() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.snapshot_scheduled(id("lab.c"), "lab-en", lab::stamp())
        .await
        .expect("snapshot");

    let b = tx.trash(id("lab.b"), lab::stamp()).await;
    let boxed = tx.trash(id("lab.box"), lab::stamp()).await;
    let twice = tx.trash(id("lab.a"), lab::stamp()).await;
    let write = tx
        .write_draft(id("lab.a"), "lab-en", unchecked("alpha", json!({})))
        .await;
    let localize = tx
        .create_localization(id("lab.c"), "lab-nl", localization("c", json!({})))
        .await;
    let child = tx
        .create_leaf(NewLeaf {
            id: LeafId::new(),
            site_group: "lab".to_owned(),
            content_type: "item".to_owned(),
            parent: ParentRef::Leaf(id("lab.box")),
            index: None,
            stamp: lab::stamp(),
        })
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(b, Ok(vec![id("lab.b")]));
    assert_eq!(
        boxed,
        Ok(vec![id("lab.box"), id("lab.a"), id("lab.c"), id("lab.d")])
    );
    let in_box = StorageError::Trashed {
        leaf: id("lab.a"),
        item: id("lab.box"),
    };
    assert_eq!(twice, Err(in_box.clone()));
    assert_eq!(write, Err(in_box));
    assert_eq!(
        localize,
        Err(StorageError::Trashed {
            leaf: id("lab.c"),
            item: id("lab.box")
        })
    );
    assert_eq!(
        child,
        Err(StorageError::Trashed {
            leaf: id("lab.box"),
            item: id("lab.box")
        })
    );
    // Point reads answer; set reads leave the trash out.
    let a = head(&*storage, id("lab.a"), "lab-en").await;
    assert_eq!(a.trashed_in, Some(id("lab.box")));
    assert_eq!(a.status, Status::Published);
    assert_eq!(
        head(&*storage, id("lab.b"), "lab-en").await.trashed_in,
        Some(id("lab.b"))
    );
    let c = head(&*storage, id("lab.c"), "lab-en").await;
    assert!(!c.has_scheduled);
    assert_eq!(c.status, Status::Draft);
    assert_eq!(
        head(&*storage, id("lab.d"), "lab-en").await.position,
        2,
        "the siblings after lab.b moved down"
    );
    assert_eq!(head(&*storage, id("lab.b"), "lab-en").await.position, 1);
    for (site, path) in [
        ("lab-en", "/box"),
        ("lab-en", "/box/alpha"),
        ("lab-nl", "/doos"),
    ] {
        for variant in [Variant::Draft, Variant::Live] {
            assert!(
                storage
                    .resolve_path(site, path, variant)
                    .await
                    .expect("resolve")
                    .is_none(),
                "{site} {path}"
            );
        }
    }
    assert!(
        storage
            .load(id("lab.a"), "lab-en", Variant::Draft)
            .await
            .expect("load")
            .is_none()
    );
    assert_eq!(
        storage
            .revisions(id("lab.a"), "lab-en")
            .await
            .expect("revisions")
            .len(),
        2
    );
    assert_eq!(storage.descendant_count(id("lab.root"), false).await, Ok(0));
    assert_eq!(storage.descendant_count(id("lab.root"), true).await, Ok(5));
    assert_eq!(app.database().count("oxleaf_documents").await, 21);
}

#[laravel::test]
async fn a_draft_write_and_its_revision_keep_to_the_statement_budgets() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut fields = lab::fields("lab.c", "lab-en");
    fields["note"] = json!("only the note changes");
    let mut tx = storage.begin().await.expect("a transaction");

    let before = storage.statements_executed();
    tx.write_draft(id("lab.c"), "lab-en", unchecked("charlie", fields))
        .await
        .expect("written");
    tx.append_revision(
        id("lab.c"),
        "lab-en",
        NewRevision {
            id: RevisionId::new(),
            event: "updated".to_owned(),
            from: DocKind::Draft,
            details: None,
            autosave_run: None,
            stamp: lab::stamp(),
        },
    )
    .await
    .expect("appended");
    let saved = storage.statements_executed() - before;
    let before = storage.statements_executed();
    tx.publish(id("lab.c"), "lab-en", PublishFrom::Draft, lab::stamp())
        .await
        .expect("published");
    let published = storage.statements_executed() - before;
    let before = storage.statements_executed();
    head(&tx, id("lab.c"), "lab-en").await;
    tx.load(id("lab.c"), "lab-en", Variant::Live)
        .await
        .expect("load");
    tx.resolve_path("lab-en", "/box/charlie", Variant::Draft)
        .await
        .expect("resolve");
    let reads = storage.statements_executed() - before;
    tx.commit().await.expect("committed");

    assert!(saved <= 6, "{saved} statements for a save");
    assert!(published <= 16, "{published} statements for a publish");
    assert_eq!(reads, 3, "one statement per point read");
}

/// The `StampNames` of a user of the UX fixture.
fn ux_names(user: &str, name: &str) -> StampNames {
    StampNames {
        user: Some(UserId::from_uuid(fixture_id(user)).expect("never nil")),
        name: Some(name.to_owned()),
        token_name: None,
    }
}

/// A stamp of `eddie` in the admin.
fn eddie_at(at_text: &str) -> Stamp {
    Stamp {
        actor: ux_user("user.eddie"),
        source: StampSource::Admin,
        at: at(at_text),
        names: ux_names("user.eddie", "Eddie Editor"),
    }
}

/// A stamp of `paula` in the admin.
fn paula_at(at_text: &str) -> Stamp {
    Stamp {
        actor: ux_user("user.paula"),
        source: StampSource::Admin,
        at: at(at_text),
        names: ux_names("user.paula", "Paula Publisher"),
    }
}

/// The stored working draft of a leaf on a site.
async fn draft_of(read: &dyn StorageRead, leaf: LeafId, site: &str) -> Document {
    read.load(leaf, site, Variant::Draft)
        .await
        .expect("load")
        .unwrap_or_else(|| panic!("no working draft for {leaf} on {site}"))
        .document
}

/// `document` with the field `title` set.
fn titled(document: &Document, title: &str) -> Document {
    let mut document = document.clone();
    document.fields.insert("title".to_owned(), json!(title));
    document
}

/// A write of a working draft by `eddie` at the fixture's time.
fn eddie_writes(document: Document, expected: Option<Version>) -> DraftWrite {
    DraftWrite {
        expected,
        document,
        stamp: eddie_at("2026-12-01T12:00:00Z"),
    }
}

/// The version of the working draft of a localization.
async fn version_of(read: &dyn StorageRead, leaf: LeafId, site: &str) -> Version {
    head(read, leaf, site)
        .await
        .version
        .expect("a localization has a version")
}

fn plus(version: Version, n: u64) -> Version {
    Version::new(version.get() + n).expect("a version")
}

/// A revision with the event `updated` copied from `from`.
fn updated_revision(id: RevisionId, from: DocKind, stamp: Stamp) -> NewRevision {
    NewRevision {
        id,
        event: "updated".to_owned(),
        from,
        details: Some(json!({})),
        autosave_run: None,
        stamp,
    }
}

/// The title of a stored copy, from its document.
fn stored_title(stored: Option<oxleaf::storage::StoredLeaf>) -> Value {
    stored.expect("a stored copy").document.fields["title"].clone()
}

/// Opens `n` connections of the app's pool before tasks race, so that tasks started at the same
/// time also run at the same time: a task that must first open a fresh connection starts late and
/// does not race at all. Only Postgres runs transactions side by side; on SQLite `begin` waits for
/// the one writer, so there is nothing to warm.
pub(crate) async fn warm_pool(app: &TestApp, n: usize) {
    if app.db() != Db::Postgres {
        return;
    }
    let storage = app.storage();
    let mut open = Vec::with_capacity(n);
    for _ in 0..n {
        open.push(storage.begin().await.expect("a transaction"));
    }
    for tx in open {
        tx.rollback().await.expect("rolled back");
    }
    // A connection goes back to the pool on a task of its own, after a ping; let those tasks
    // finish, so the racing tasks find idle connections instead of opening new ones.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
}

#[laravel::test]
async fn ac_store_14_published_and_changed_compare_the_content_hashes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    assert_eq!(
        head(&*storage, about, "demo-en").await.status,
        Status::Published
    );
    let original = draft_of(&*storage, about, "demo-en").await;
    let mut reversed = Document {
        slug: original.slug.clone(),
        fields: serde_json::Map::new(),
    };
    for (key, value) in original.fields.iter().rev() {
        reversed.fields.insert(key.clone(), value.clone());
    }
    assert!(
        original.fields.len() > 1 && original.fields.keys().ne(reversed.fields.keys()),
        "the members are written in another order"
    );
    let mut tx = storage.begin().await.expect("a transaction");

    let mut statuses = Vec::new();
    for document in [reversed, titled(&original, "About us!"), original.clone()] {
        tx.write_draft(about, "demo-en", eddie_writes(document, None))
            .await
            .expect("written");
        statuses.push(head(&tx, about, "demo-en").await.status);
    }
    tx.commit().await.expect("committed");

    assert_eq!(
        statuses,
        [Status::Published, Status::Changed, Status::Published]
    );
}

#[laravel::test]
async fn ac_store_21_a_transaction_sees_its_own_writes_and_others_only_committed_ones() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(
        about,
        "demo-en",
        eddie_writes(titled(&original, "In flight"), None),
    )
    .await
    .expect("written");
    let inside = tx
        .load(about, "demo-en", Variant::Draft)
        .await
        .expect("load");
    let outside = storage
        .load(about, "demo-en", Variant::Draft)
        .await
        .expect("load");
    let outside_head = head(&*storage, about, "demo-en").await;
    tx.commit().await.expect("committed");
    let after = storage
        .load(about, "demo-en", Variant::Draft)
        .await
        .expect("load");

    assert_eq!(stored_title(inside), json!("In flight"));
    assert_eq!(stored_title(outside), json!("About us"));
    assert_eq!(outside_head.title, "About us");
    assert_eq!(stored_title(after), json!("In flight"));
    assert_eq!(head(&*storage, about, "demo-en").await.title, "In flight");
}

/// What AC-STORE-22 compares before and after: the version, `draft_hash`, title and
/// `last_revision` of `leaf.about` (`demo-en`) and its revision list.
async fn about_state(
    app: &TestApp,
    about: LeafId,
) -> (Option<Version>, Value, String, u32, String) {
    let storage = app.storage();
    let summary = head(&*storage, about, "demo-en").await;
    let revisions = storage
        .revisions(about, "demo-en")
        .await
        .expect("revisions");
    (
        summary.version,
        localization_column(app, about, "demo-en", "draft_hash").await,
        summary.title,
        summary.last_revision,
        format!("{revisions:?}"),
    )
}

#[laravel::test]
async fn ac_store_22_a_transaction_dropped_without_commit_leaves_nothing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let before = about_state(&app, about).await;
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(
        about,
        "demo-en",
        eddie_writes(titled(&original, "Never committed"), None),
    )
    .await
    .expect("written");
    let number = tx
        .append_revision(
            about,
            "demo-en",
            updated_revision(
                RevisionId::new(),
                DocKind::Draft,
                eddie_at("2026-12-01T12:00:00Z"),
            ),
        )
        .await
        .expect("appended");
    assert_eq!(insert_scope(&mut tx, "probe").await, 1);
    let inside = head(&tx, about, "demo-en").await;
    drop(tx);

    // The writes were made inside the transaction ...
    assert_eq!(inside.title, "Never committed");
    assert_eq!(inside.version, before.0.map(|version| plus(version, 1)));
    assert_eq!((inside.last_revision, number), (before.3 + 1, before.3 + 1));
    // ... and none of them is left.
    assert_eq!(about_state(&app, about).await, before);
    let probes = app
        .database()
        .query(
            "SELECT scope FROM oxleaf_index_state WHERE scope = $1",
            &[json!("probe")],
        )
        .await;
    assert!(probes.is_empty(), "{probes:?}");
}

#[laravel::test]
async fn a_rolled_back_transaction_leaves_nothing_either() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let before = about_state(&app, about).await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        about,
        "demo-en",
        eddie_writes(titled(&original, "Rolled back"), None),
    )
    .await
    .expect("written");
    tx.append_revision(
        about,
        "demo-en",
        updated_revision(
            RevisionId::new(),
            DocKind::Draft,
            eddie_at("2026-12-01T12:00:00Z"),
        ),
    )
    .await
    .expect("appended");
    assert_eq!(insert_scope(&mut tx, "probe").await, 1);

    tx.rollback().await.expect("rolled back");

    assert_eq!(about_state(&app, about).await, before);
    let probes = app
        .database()
        .query(
            "SELECT scope FROM oxleaf_index_state WHERE scope = $1",
            &[json!("probe")],
        )
        .await;
    assert!(probes.is_empty(), "{probes:?}");
}

#[laravel::test]
async fn ac_store_23_two_checked_writes_of_one_version_end_as_one_success_and_one_stale() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let v = version_of(&*storage, about, "demo-en").await;
    warm_pool(&app, 2).await;
    let start = Arc::new(tokio::sync::Barrier::new(2));
    let task = |title: &'static str| {
        let (storage, start) = (Arc::clone(&storage), Arc::clone(&start));
        let write = eddie_writes(titled(&original, title), Some(v));
        tokio::spawn(async move {
            start.wait().await;
            let mut tx = storage.begin().await.expect("a transaction");
            let result = tx.write_draft(about, "demo-en", write).await;
            tx.commit().await.expect("committed");
            (title, result)
        })
    };

    let tasks = [task("Left"), task("Right")];
    let mut results = Vec::new();
    for task in tasks {
        results.push(task.await.expect("the task ran"));
    }

    let won: Vec<_> = results
        .iter()
        .filter(|(_, result)| result.is_ok())
        .collect();
    let stale = results
        .iter()
        .filter(|(_, result)| {
            matches!(result, Err(StorageError::Stale { current, .. }) if *current == plus(v, 1))
        })
        .count();
    assert_eq!((won.len(), stale), (1, 1), "{results:?}");
    let (title, written) = won[0];
    assert_eq!(written, &Ok(plus(v, 1)));
    let summary = head(&*storage, about, "demo-en").await;
    assert_eq!(
        (summary.version, summary.title.as_str()),
        (Some(plus(v, 1)), *title)
    );
    assert_eq!(
        draft_of(&*storage, about, "demo-en").await.fields["title"],
        json!(title)
    );
}

#[laravel::test]
async fn ac_store_61_a_checked_write_of_the_current_version_succeeds() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let v = version_of(&*storage, about, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let written = tx
        .write_draft(
            about,
            "demo-en",
            eddie_writes(titled(&original, "About us, again"), Some(v)),
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(written, Ok(plus(v, 1)));
    let summary = head(&*storage, about, "demo-en").await;
    assert_eq!(
        (summary.version, summary.title.as_str()),
        (Some(plus(v, 1)), "About us, again")
    );
}

#[laravel::test]
async fn ac_store_62_a_checked_write_of_an_old_version_is_stale_with_who_and_when() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let v = version_of(&*storage, about, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        about,
        "demo-en",
        DraftWrite {
            expected: Some(v),
            document: titled(&original, "First"),
            stamp: eddie_at("2026-12-01T12:00:05Z"),
        },
    )
    .await
    .expect("the first write");
    tx.commit().await.expect("committed");
    let mut tx = storage.begin().await.expect("a transaction");

    let second = tx
        .write_draft(
            about,
            "demo-en",
            DraftWrite {
                expected: Some(v),
                document: titled(&original, "Second"),
                stamp: paula_at("2026-12-01T12:00:09Z"),
            },
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(
        second,
        Err(StorageError::Stale {
            current: plus(v, 1),
            actor: ux_user("user.eddie"),
            names: ux_names("user.eddie", "Eddie Editor"),
            at: at("2026-12-01T12:00:05Z"),
        })
    );
    assert_eq!(
        draft_of(&*storage, about, "demo-en").await.fields["title"],
        json!("First")
    );
    let summary = head(&*storage, about, "demo-en").await;
    assert_eq!(
        (summary.version, summary.title.as_str()),
        (Some(plus(v, 1)), "First")
    );
}

#[laravel::test]
async fn ac_store_63_an_unchecked_write_always_increments_the_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-nl").await;
    let v = version_of(&*storage, about, "demo-nl").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let written = tx
        .write_draft(
            about,
            "demo-nl",
            eddie_writes(titled(&original, "Over ons!"), None),
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(written, Ok(plus(v, 1)));
    assert_eq!(version_of(&*storage, about, "demo-nl").await, plus(v, 1));
}

#[laravel::test]
async fn ac_store_64_check_version_compares_without_writing() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let v = version_of(&*storage, about, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let first = tx.check_version(about, "demo-en", v).await;
    let after_first = version_of(&tx, about, "demo-en").await;
    tx.write_draft(
        about,
        "demo-en",
        eddie_writes(titled(&original, "About"), Some(v)),
    )
    .await
    .expect("written");
    let second = tx.check_version(about, "demo-en", v).await;
    let after_second = version_of(&tx, about, "demo-en").await;
    tx.commit().await.expect("committed");

    assert_eq!(first, Ok(()));
    assert!(
        matches!(second, Err(StorageError::Stale { current, .. }) if current == plus(v, 1)),
        "{second:?}"
    );
    assert_eq!((after_first, after_second), (v, plus(v, 1)));
}

#[laravel::test]
async fn ac_store_65_a_placeholder_has_no_working_draft_to_write() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");

    let written = tx
        .write_draft(
            team,
            "demo-nl",
            eddie_writes(document("team", json!({ "title": "Team" })), None),
        )
        .await;
    tx.commit().await.expect("still usable");

    assert_eq!(
        written,
        Err(StorageError::NotLocalized {
            leaf: team,
            site: "demo-nl".to_owned()
        })
    );
    assert_eq!(
        head(&*storage, team, "demo-nl").await.state,
        LocalizationState::Absent
    );
}

#[laravel::test]
async fn ac_store_66_several_working_drafts_are_written_in_site_order() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let hello = ux_leaf(&app, "leaf.helloOxleaf");
    let (a, b) = (
        version_of(&*storage, hello, "demo-en").await,
        version_of(&*storage, hello, "demo-nl").await,
    );
    let en = draft_of(&*storage, hello, "demo-en").await;
    let nl = draft_of(&*storage, hello, "demo-nl").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let written = tx
        .write_drafts(
            hello,
            vec![
                (
                    "demo-nl".to_owned(),
                    eddie_writes(titled(&nl, "Hallo Oxleaf!"), None),
                ),
                (
                    "demo-en".to_owned(),
                    eddie_writes(titled(&en, "Hello Oxleaf!"), Some(a)),
                ),
            ],
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(
        written,
        Ok(vec![
            ("demo-en".to_owned(), plus(a, 1)),
            ("demo-nl".to_owned(), plus(b, 1))
        ])
    );
    assert_eq!(
        head(&*storage, hello, "demo-en").await.title,
        "Hello Oxleaf!"
    );
    assert_eq!(
        head(&*storage, hello, "demo-nl").await.title,
        "Hallo Oxleaf!"
    );
}

#[laravel::test]
async fn ac_store_67_a_stale_site_writes_no_site_and_the_transaction_still_commits() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let hello = ux_leaf(&app, "leaf.helloOxleaf");
    let (a, b) = (
        version_of(&*storage, hello, "demo-en").await,
        version_of(&*storage, hello, "demo-nl").await,
    );
    let en = draft_of(&*storage, hello, "demo-en").await;
    let nl = draft_of(&*storage, hello, "demo-nl").await;
    let en_title = head(&*storage, hello, "demo-en").await.title;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        hello,
        "demo-nl",
        eddie_writes(titled(&nl, "Hallo, nogmaals"), None),
    )
    .await
    .expect("demo-nl written once");
    tx.commit().await.expect("committed");
    let mut tx = storage.begin().await.expect("a transaction");

    let refused = tx
        .write_drafts(
            hello,
            vec![
                (
                    "demo-en".to_owned(),
                    eddie_writes(titled(&en, "Hello, never"), Some(a)),
                ),
                (
                    "demo-nl".to_owned(),
                    eddie_writes(titled(&nl, "Hallo, nooit"), Some(b)),
                ),
            ],
        )
        .await;
    tx.commit()
        .await
        .expect("the transaction commits all the same");

    assert!(
        matches!(refused, Err(StorageError::Stale { current, .. }) if current == plus(b, 1)),
        "{refused:?}"
    );
    let (en_after, nl_after) = (
        head(&*storage, hello, "demo-en").await,
        head(&*storage, hello, "demo-nl").await,
    );
    assert_eq!(
        (en_after.version, en_after.title),
        (Some(a), en_title),
        "demo-en comes first and passed its check, but is not written"
    );
    assert_eq!(
        (nl_after.version, nl_after.title.as_str()),
        (Some(plus(b, 1)), "Hallo, nogmaals")
    );
}

#[laravel::test]
async fn ac_store_68_publishing_the_working_draft_copies_it_to_the_live_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    let before = head(&*storage, services, "demo-en").await;
    assert_eq!(before.status, Status::Changed);
    let mut tx = storage.begin().await.expect("a transaction");

    tx.publish(
        services,
        "demo-en",
        PublishFrom::Draft,
        paula_at("2026-12-01T12:00:07Z"),
    )
    .await
    .expect("published");
    tx.commit().await.expect("committed");

    let after = head(&*storage, services, "demo-en").await;
    assert_eq!(after.status, Status::Published);
    assert_eq!(after.published_at, Some(at("2026-12-01T12:00:07Z")));
    assert_eq!(after.version, before.version);
    let live = storage
        .load(services, "demo-en", Variant::Live)
        .await
        .expect("load")
        .expect("a live version");
    let draft = storage
        .load(services, "demo-en", Variant::Draft)
        .await
        .expect("load")
        .expect("a working draft");
    assert_eq!(live.hash, draft.hash);
    assert_eq!(live.document, draft.document);
}

#[laravel::test]
async fn ac_store_70_unpublishing_deletes_the_live_version_only() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let sale = ux_leaf(&app, "leaf.winterSale");
    assert!(
        storage
            .resolve_path("demo-en", "/news/winter-sale", Variant::Live)
            .await
            .expect("resolve")
            .is_some()
    );
    let mut tx = storage.begin().await.expect("a transaction");

    tx.unpublish(sale, "demo-en", paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("unpublished");
    tx.commit().await.expect("committed");

    let summary = head(&*storage, sale, "demo-en").await;
    assert_eq!((summary.status, summary.has_live), (Status::Draft, false));
    assert!(
        storage
            .load(sale, "demo-en", Variant::Live)
            .await
            .expect("load")
            .is_none()
    );
    assert!(
        storage
            .resolve_path("demo-en", "/news/winter-sale", Variant::Live)
            .await
            .expect("resolve")
            .is_none()
    );
    assert_eq!(
        draft_of(&*storage, sale, "demo-en").await.fields["summary"],
        json!("Big discounts this winter.")
    );
}

#[laravel::test]
async fn ac_store_71_a_scheduled_snapshot_is_independent_of_later_draft_writes() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let contact = ux_leaf(&app, "leaf.contact");
    assert_eq!(
        head(&*storage, contact, "demo-en").await.status,
        Status::Draft
    );
    let original = draft_of(&*storage, contact, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");

    tx.snapshot_scheduled(contact, "demo-en", paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("snapshot");
    let snapshotted = head(&tx, contact, "demo-en").await;
    tx.write_draft(
        contact,
        "demo-en",
        eddie_writes(titled(&original, "Contact us"), None),
    )
    .await
    .expect("written");
    let written = head(&tx, contact, "demo-en").await;
    tx.publish(
        contact,
        "demo-en",
        PublishFrom::Scheduled,
        paula_at("2026-12-01T12:00:01Z"),
    )
    .await
    .expect("published from the snapshot");
    let published = head(&tx, contact, "demo-en").await;
    tx.commit().await.expect("committed");

    assert_eq!(snapshotted.status, Status::Scheduled);
    assert_eq!(written.status, Status::Scheduled);
    assert_eq!(published.live_title.as_deref(), Some("Contact"));
    assert_eq!(published.title, "Contact us");
    assert_eq!(published.status, Status::Changed);
    assert!(!published.has_scheduled);
    assert_eq!(
        stored_title(
            storage
                .load(contact, "demo-en", Variant::Live)
                .await
                .expect("load")
        ),
        json!("Contact")
    );
}

#[laravel::test]
async fn ac_store_72_publishing_a_missing_scheduled_snapshot_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let contact = ux_leaf(&app, "leaf.contact");
    let mut tx = storage.begin().await.expect("a transaction");

    let published = tx
        .publish(
            contact,
            "demo-en",
            PublishFrom::Scheduled,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await;
    tx.commit().await.expect("still usable");

    assert_eq!(
        published,
        Err(StorageError::NoScheduledSnapshot {
            leaf: contact,
            site: "demo-en".to_owned()
        })
    );
    assert!(!head(&*storage, contact, "demo-en").await.has_live);
}

#[laravel::test]
async fn ac_store_73_clearing_the_scheduled_snapshot_says_whether_there_was_one() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let spring = ux_leaf(&app, "leaf.spring");
    let mut tx = storage.begin().await.expect("a transaction");

    let first = tx.clear_scheduled(spring, "demo-en").await;
    let second = tx.clear_scheduled(spring, "demo-en").await;
    tx.commit().await.expect("committed");

    assert_eq!((first, second), (Ok(true), Ok(false)));
    let summary = head(&*storage, spring, "demo-en").await;
    assert_eq!(summary.status, Status::Draft);
    assert!(!summary.has_scheduled);
}

#[laravel::test]
async fn ac_store_74_a_revision_takes_the_next_number_and_the_drafts_pointer() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    let mut tx = storage.begin().await.expect("a transaction");

    let appended = tx
        .append_revision(
            services,
            "demo-en",
            updated_revision(
                RevisionId::new(),
                DocKind::Draft,
                eddie_at("2026-12-01T12:00:00Z"),
            ),
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(appended, Ok(4));
    let summary = head(&*storage, services, "demo-en").await;
    assert_eq!(
        (summary.last_revision, summary.draft_revision),
        (4, Some(4))
    );
    let numbers: Vec<u32> = storage
        .revisions(services, "demo-en")
        .await
        .expect("revisions")
        .iter()
        .map(|meta| meta.number)
        .collect();
    assert_eq!(numbers, [4, 3, 2, 1]);
}

#[laravel::test]
async fn ac_store_75_a_revision_is_a_copy_that_later_writes_leave_alone() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    let original = draft_of(&*storage, services, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.append_revision(
        services,
        "demo-en",
        updated_revision(
            RevisionId::new(),
            DocKind::Draft,
            eddie_at("2026-12-01T12:00:00Z"),
        ),
    )
    .await
    .expect("revision 4");
    tx.commit().await.expect("committed");
    let before = storage
        .revision(services, "demo-en", 4)
        .await
        .expect("revision")
        .expect("revision 4");
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(
        services,
        "demo-en",
        eddie_writes(titled(&original, "Services 2"), None),
    )
    .await
    .expect("written");
    tx.commit().await.expect("committed");

    let after = storage
        .revision(services, "demo-en", 4)
        .await
        .expect("revision")
        .expect("revision 4");
    assert_eq!(after.document.fields["title"], json!("Services"));
    assert_eq!(after.meta.title, "Services");
    assert_eq!(after.meta.hash, before.meta.hash);
    assert_eq!(after.document, before.document);
    assert_eq!(
        head(&*storage, services, "demo-en").await.title,
        "Services 2"
    );
}

#[laravel::test]
async fn ac_store_76_replacing_a_revision_keeps_its_number_event_and_actor() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    let original = draft_of(&*storage, services, "demo-en").await;
    let r = RevisionId::new();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.append_revision(
        services,
        "demo-en",
        updated_revision(r, DocKind::Draft, eddie_at("2026-12-01T12:00:01Z")),
    )
    .await
    .expect("revision 4");
    tx.write_draft(
        services,
        "demo-en",
        eddie_writes(titled(&original, "Services 2"), None),
    )
    .await
    .expect("written");
    tx.commit().await.expect("committed");
    let mut tx = storage.begin().await.expect("a transaction");

    let replaced = tx
        .replace_revision(r, DocKind::Draft, paula_at("2026-12-01T12:00:03Z"))
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(replaced, Ok(()));
    let revisions = storage
        .revisions(services, "demo-en")
        .await
        .expect("revisions");
    assert_eq!(revisions.len(), 4);
    let newest = &revisions[0];
    assert_eq!(
        (newest.id, newest.number, newest.title.as_str()),
        (r, 4, "Services 2")
    );
    assert_eq!(newest.created_at, at("2026-12-01T12:00:03Z"));
    assert_eq!(newest.event, "updated");
    assert_eq!(
        (newest.actor, &newest.actor_names, newest.source),
        (
            ux_user("user.eddie"),
            &ux_names("user.eddie", "Eddie Editor"),
            StampSource::Admin
        )
    );
    let stored = storage
        .revision(services, "demo-en", 4)
        .await
        .expect("revision")
        .expect("revision 4");
    assert_eq!(stored.document.fields["title"], json!("Services 2"));
    assert_eq!(
        Some(stored.meta.hash),
        storage
            .load(services, "demo-en", Variant::Draft)
            .await
            .expect("load")
            .map(|draft| draft.hash)
    );
}

#[laravel::test]
async fn ac_store_77_revision_numbers_count_per_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    let mut tx = storage.begin().await.expect("a transaction");

    let appended = tx
        .append_revision(
            services,
            "demo-nl",
            updated_revision(
                RevisionId::new(),
                DocKind::Draft,
                eddie_at("2026-12-01T12:00:00Z"),
            ),
        )
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(appended, Ok(3));
    assert_eq!(head(&*storage, services, "demo-nl").await.last_revision, 3);
    assert_eq!(head(&*storage, services, "demo-en").await.last_revision, 3);
}

#[laravel::test]
async fn ac_store_79_concurrent_revisions_get_numbers_without_gaps() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    warm_pool(&app, 2).await;
    let start = Arc::new(tokio::sync::Barrier::new(2));
    let tasks: Vec<_> = (0..2)
        .map(|_| {
            let (storage, start) = (Arc::clone(&storage), Arc::clone(&start));
            tokio::spawn(async move {
                start.wait().await;
                let mut tx = storage.begin().await.expect("a transaction");
                let number = tx
                    .append_revision(
                        services,
                        "demo-en",
                        updated_revision(
                            RevisionId::new(),
                            DocKind::Draft,
                            eddie_at("2026-12-01T12:00:00Z"),
                        ),
                    )
                    .await;
                tx.commit().await.expect("committed");
                number
            })
        })
        .collect();

    let mut numbers = Vec::new();
    for task in tasks {
        numbers.push(task.await.expect("the task ran").expect("appended"));
    }

    numbers.sort_unstable();
    assert_eq!(numbers, [4, 5]);
    let stored: Vec<u32> = storage
        .revisions(services, "demo-en")
        .await
        .expect("revisions")
        .iter()
        .map(|meta| meta.number)
        .collect();
    assert_eq!(stored, [5, 4, 3, 2, 1]);
    assert_eq!(head(&*storage, services, "demo-en").await.last_revision, 5);
}

#[laravel::test]
async fn ac_store_88_revision_pointers_follow_the_copies() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let contact = ux_leaf(&app, "leaf.contact");
    let original = draft_of(&*storage, contact, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let n = tx
        .append_revision(
            contact,
            "demo-en",
            updated_revision(
                RevisionId::new(),
                DocKind::Draft,
                eddie_at("2026-12-01T12:00:00Z"),
            ),
        )
        .await
        .expect("appended");
    let appended = head(&tx, contact, "demo-en").await;
    tx.publish(
        contact,
        "demo-en",
        PublishFrom::Draft,
        paula_at("2026-12-01T12:00:01Z"),
    )
    .await
    .expect("published");
    let published = head(&tx, contact, "demo-en").await;
    tx.write_draft(
        contact,
        "demo-en",
        eddie_writes(titled(&original, "Contact us"), None),
    )
    .await
    .expect("written");
    let written = head(&tx, contact, "demo-en").await;
    let pointer = tx
        .set_revision_pointer(contact, "demo-en", DocKind::Scheduled, Some(n))
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(appended.draft_revision, Some(n));
    assert_eq!(
        (published.live_revision, published.draft_revision),
        (Some(n), Some(n))
    );
    assert_eq!(
        (written.draft_revision, written.live_revision),
        (None, Some(n))
    );
    assert!(
        matches!(pointer, Err(StorageError::NotFound { .. })),
        "{pointer:?}"
    );
    assert_eq!(
        head(&*storage, contact, "demo-en").await.scheduled_revision,
        None
    );
}

#[laravel::test]
async fn ac_store_89_a_token_stamp_keeps_its_names_and_the_autosave_run() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let agent =
        StampActor::Token(TokenId::from_uuid(app.id("token.contentAgent")).expect("never nil"));
    let names = StampNames {
        user: Some(UserId::from_uuid(app.id("user.paula")).expect("never nil")),
        name: Some("Paula Publisher".to_owned()),
        token_name: Some("Content agent".to_owned()),
    };
    let stamp = Stamp {
        actor: agent,
        source: StampSource::Mcp,
        at: at("2026-12-01T12:00:00Z"),
        names: names.clone(),
    };
    let run = uuid_of("5e1a0000-0000-4000-8000-0000000000a9");
    let original = draft_of(&*storage, about, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(
        about,
        "demo-en",
        DraftWrite {
            expected: None,
            document: titled(&original, "About the agent"),
            stamp: stamp.clone(),
        },
    )
    .await
    .expect("written");
    tx.append_revision(
        about,
        "demo-en",
        NewRevision {
            autosave_run: Some(run),
            ..updated_revision(RevisionId::new(), DocKind::Draft, stamp)
        },
    )
    .await
    .expect("appended");
    tx.commit().await.expect("committed");

    let summary = head(&*storage, about, "demo-en").await;
    assert_eq!(summary.draft_actor, Some(agent));
    assert_eq!(summary.draft_actor_names, names);
    let revisions = storage
        .revisions(about, "demo-en")
        .await
        .expect("revisions");
    let newest = revisions.first().expect("a revision");
    assert_eq!(newest.actor, agent);
    assert_eq!(newest.actor_names, names);
    assert_eq!(newest.autosave_run, Some(run));
}

/// A UUID from its text.
fn uuid_of(text: &str) -> uuid::Uuid {
    text.parse().expect("a UUID")
}

#[laravel::test]
async fn begin_waits_for_the_one_writer_on_sqlite_only() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let mut first = storage.begin().await.expect("a transaction");
    first
        .write_draft(
            about,
            "demo-en",
            eddie_writes(titled(&original, "First writer"), None),
        )
        .await
        .expect("written");

    let second = {
        let storage = Arc::clone(&storage);
        tokio::spawn(async move {
            let tx = storage.begin().await.expect("a second transaction");
            tx.commit().await.expect("committed");
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let waiting = !second.is_finished();
    // Reads outside the transaction go on beside the writer and see committed state.
    let read = head(&*storage, about, "demo-en").await;
    first.commit().await.expect("committed");
    second
        .await
        .expect("the second transaction began after the first ended");

    assert_eq!(read.title, "About us");
    match app.db() {
        // One writer: `begin` waits for the process-wide write lock.
        Db::Sqlite => assert!(
            waiting,
            "the second begin did not wait for the first writer"
        ),
        // Postgres has no such lock: transactions run side by side.
        Db::Postgres => assert!(!waiting, "the second begin waited on Postgres"),
    }
}

#[laravel::test]
async fn a_checked_write_waits_for_the_row_and_then_sees_the_committed_version() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != Db::Postgres {
        // On SQLite two transactions never run at once (begin_waits_for_the_one_writer...).
        return;
    }
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-en").await;
    let v = version_of(&*storage, about, "demo-en").await;
    let mut first = storage.begin().await.expect("a transaction");
    let mut second = storage.begin().await.expect("a transaction");
    first
        .write_draft(
            about,
            "demo-en",
            DraftWrite {
                expected: Some(v),
                document: titled(&original, "First"),
                stamp: eddie_at("2026-12-01T12:00:05Z"),
            },
        )
        .await
        .expect("the first write");

    let later = {
        let write = eddie_writes(titled(&original, "Second"), Some(v));
        tokio::spawn(async move {
            // The second transaction read the version before the first committed: its conditional
            // update waits for the row and then matches nothing.
            let result = second.write_draft(about, "demo-en", write).await;
            second.commit().await.expect("still usable after Stale");
            result
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let waiting = !later.is_finished();
    first.commit().await.expect("committed");
    let result = later.await.expect("the task ran");

    assert!(waiting, "the second write did not wait for the row lock");
    assert_eq!(
        result,
        Err(StorageError::Stale {
            current: plus(v, 1),
            actor: ux_user("user.eddie"),
            names: ux_names("user.eddie", "Eddie Editor"),
            at: at("2026-12-01T12:00:05Z"),
        })
    );
    let summary = head(&*storage, about, "demo-en").await;
    assert_eq!(
        (summary.version, summary.title.as_str()),
        (Some(plus(v, 1)), "First")
    );
}

#[laravel::test]
async fn busy_is_reported_when_another_connection_holds_the_sqlite_write_lock() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != Db::Sqlite {
        return;
    }
    let storage = app.storage();
    // A CLI command beside the server takes SQLite's write lock at BEGIN IMMEDIATE, before
    // its first statement and independently of storage's process-wide lock.
    let connection = app.database().connection().await;
    let other = connection
        .begin()
        .await
        .expect("the other writer holds the lock");

    let started = std::time::Instant::now();
    let refused = storage.begin().await.map(drop);
    let waited = started.elapsed();
    other.rollback().await.expect("the other writer lets go");
    connection.close().await;

    // The database lock is waited for up to 5 seconds, then reported as Busy.
    assert_eq!(refused, Err(StorageError::Busy));
    assert!(
        waited >= std::time::Duration::from_millis(4500),
        "Busy after {waited:?}"
    );
    let tx = storage.begin().await.expect("the lock is free again");
    tx.commit().await.expect("committed");
}

#[laravel::test]
async fn busy_is_reported_for_a_deadlock() {
    let app = TestApp::fixture(Fixture::Ux).await;
    if app.db() != Db::Postgres {
        // On SQLite one writer at a time cannot deadlock (busy_is_reported_when_another...).
        return;
    }
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let contact = ux_leaf(&app, "leaf.contact");
    let about_draft = draft_of(&*storage, about, "demo-en").await;
    let contact_draft = draft_of(&*storage, contact, "demo-en").await;
    let locked = Arc::new(tokio::sync::Barrier::new(2));
    // Each task writes one working draft, waits until the other wrote its own, then writes the
    // other's: one of them closes the cycle.
    let task = |first: (LeafId, Document), second: (LeafId, Document)| {
        let (storage, locked) = (Arc::clone(&storage), Arc::clone(&locked));
        tokio::spawn(async move {
            let mut tx = storage.begin().await.expect("a transaction");
            tx.write_draft(first.0, "demo-en", eddie_writes(first.1, None))
                .await
                .expect("the first write");
            locked.wait().await;
            match tx
                .write_draft(second.0, "demo-en", eddie_writes(second.1, None))
                .await
            {
                Ok(_) => {
                    tx.commit().await.expect("committed");
                    Ok(())
                }
                Err(error) => {
                    tx.rollback().await.expect("rolled back");
                    Err(error)
                }
            }
        })
    };

    let tasks = [
        task(
            (about, titled(&about_draft, "About A")),
            (contact, titled(&contact_draft, "Contact A")),
        ),
        task(
            (contact, titled(&contact_draft, "Contact B")),
            (about, titled(&about_draft, "About B")),
        ),
    ];
    let mut results = Vec::new();
    for task in tasks {
        results.push(task.await.expect("the task ran"));
    }

    // A deadlock is reported as Busy; storage does not retry.
    let busy = results
        .iter()
        .filter(|result| **result == Err(StorageError::Busy))
        .count();
    let done = results.iter().filter(|result| result.is_ok()).count();
    assert_eq!((busy, done), (1, 1), "{results:?}");
}

/// A revision of a save, from the working draft, with the stamp of `Lab/base`.
fn saved_revision() -> NewRevision {
    NewRevision {
        id: RevisionId::new(),
        event: "updated".to_owned(),
        from: DocKind::Draft,
        details: Some(json!({})),
        autosave_run: None,
        stamp: lab::stamp(),
    }
}

#[laravel::test]
async fn ac_store_85_the_reads_of_the_query_api_keep_their_statement_budgets() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let product = ux_leaf(&app, "leaf.catProduct");
    let news = || {
        oxleaf::Leaf::<oxleaf::testing::ux::Article>::query()
            .site("demo-en")
            .where_rel("category", product)
            .order_by("-published_at")
            .limit(20)
    };
    let mut spent = storage.statements_executed();
    let mut grew = || {
        let now = storage.statements_executed();
        let grew = now - spent;
        spent = now;
        grew
    };

    let about = oxleaf::query::by_path(&storage, "demo-en", "/about", Variant::Live)
        .await
        .expect("the path lookup")
        .expect("a leaf at /about");
    let by_path = grew();
    let leaves = news().get(&storage).await.expect("the documents");
    let get = grew();
    let page = news()
        .paginate_summaries(&storage, 1, 20)
        .await
        .expect("a page of summaries");
    let paginate_summaries = grew();

    assert_eq!(about.id, ux_leaf(&app, "leaf.about"));
    assert_eq!(by_path, 1, "by_path");
    let found: Vec<LeafId> = leaves.iter().map(|leaf| leaf.id).collect();
    let expected = [
        ux_leaf(&app, "leaf.helloOxleaf"),
        ux_leaf(&app, "leaf.winterSale"),
    ];
    assert_eq!(found, expected);
    assert!(get <= 2, "{get} statements for get");
    let paged: Vec<LeafId> = page.items.iter().map(|leaf| leaf.id).collect();
    assert_eq!(paged, expected);
    assert_eq!(page.total, 2);
    assert!(
        paginate_summaries <= 2,
        "{paginate_summaries} statements for paginate_summaries"
    );
}

#[laravel::test]
async fn ac_store_86_a_save_that_changes_nothing_derived_costs_six_statements() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut fields = lab::fields("lab.a", "lab-en");
    fields["note"] = json!("a note that is not indexed");
    let mut tx = storage.begin().await.expect("a transaction");

    let before = storage.statements_executed();
    tx.write_draft(id("lab.a"), "lab-en", unchecked("alpha", fields))
        .await
        .expect("written");
    let number = tx
        .append_revision(id("lab.a"), "lab-en", saved_revision())
        .await
        .expect("appended");
    let statements = storage.statements_executed() - before;
    tx.commit().await.expect("committed");

    assert!(statements <= 6, "{statements} statements for the save");
    // The save happened: the new note is stored, in the working draft and in the revision.
    let stored = storage
        .load(id("lab.a"), "lab-en", Variant::Draft)
        .await
        .expect("load")
        .expect("lab.a");
    assert_eq!(stored.document.fields["note"], "a note that is not indexed");
    assert_eq!(number, 3);
    assert_eq!(
        head(&*storage, id("lab.a"), "lab-en").await.draft_revision,
        Some(3)
    );
}

#[laravel::test]
async fn ac_store_87_a_save_that_changes_everything_derived_and_its_publish_keep_their_budgets() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut fields = lab::fields("lab.a", "lab-en");
    fields["title"] = json!("Alpha prime");
    fields["code"] = json!("A-2");
    fields["rank"] = json!(4);
    fields["tags"] = json!(["z"]);
    fields["owner"] = json!(id("lab.c"));
    fields["body"] = json!({ "type": "doc", "content": [
        { "type": "paragraph", "content": [ { "type": "text", "text": "Slow red fox" } ] }
    ] });
    let mut tx = storage.begin().await.expect("a transaction");

    let before = storage.statements_executed();
    tx.write_draft(id("lab.a"), "lab-en", unchecked("alpha", fields))
        .await
        .expect("written");
    tx.append_revision(id("lab.a"), "lab-en", saved_revision())
        .await
        .expect("appended");
    let saved = storage.statements_executed() - before;
    let before = storage.statements_executed();
    tx.publish(id("lab.a"), "lab-en", PublishFrom::Draft, lab::stamp())
        .await
        .expect("published");
    let published = storage.statements_executed() - before;
    tx.commit().await.expect("committed");

    assert!(saved <= 30, "{saved} statements for the save");
    assert!(published <= 16, "{published} statements for the publish");
    // Every derived row followed: the index rows of both variants, the relation rows, the
    // title of the placeholder and the search document.
    for variant in ["draft", "live"] {
        let rows = app
            .database()
            .query(
                "SELECT field, value FROM oxleaf_index_number WHERE leaf_id = $1 \
                 AND site = 'lab-en' AND variant = $2 AND field = 'rank'",
                &[json!(id("lab.a").to_string()), json!(variant)],
            )
            .await;
        assert_eq!(rows.len(), 1, "{variant}");
        assert_eq!(rows[0]["value"].as_f64(), Some(4.0), "{variant}");
        let owner = app
            .database()
            .query(
                "SELECT target_id FROM oxleaf_relations WHERE source_leaf_id = $1 \
                 AND site = 'lab-en' AND variant = $2 AND field_key = 'owner'",
                &[json!(id("lab.a").to_string()), json!(variant)],
            )
            .await;
        assert_eq!(owner.len(), 1, "{variant}");
        assert_eq!(owner[0]["target_id"], json!(id("lab.c").to_string()));
    }
    let placeholder = head(&*storage, id("lab.a"), "lab-de").await;
    assert_eq!(placeholder.title, "Alpha prime");
    let docs = app
        .database()
        .query(
            "SELECT title_key FROM oxleaf_search_docs WHERE leaf_id = $1 ORDER BY site",
            &[json!(id("lab.a").to_string())],
        )
        .await;
    let keys: Vec<&str> = docs
        .iter()
        .map(|row| row["title_key"].as_str().expect("key"))
        .collect();
    assert_eq!(keys, ["alpha prime", "alpha prime", "alfa"]);
}

/// A `PathChange` of a leaf on a site.
fn path_change(leaf: LeafId, site: &str, old: &str, new: &str, had_live: bool) -> PathChange {
    PathChange {
        leaf,
        site: site.to_owned(),
        old_path: old.to_owned(),
        new_path: new.to_owned(),
        had_live,
    }
}

/// The working-draft summaries of the children of a leaf on a site, placeholders included, in
/// their order (`position`, then `seq`): the data form of the children read.
async fn children(read: &dyn StorageRead, parent: LeafId, site: &str) -> Vec<LeafSummary> {
    let spec = QuerySpec {
        site: Some(site.to_owned()),
        variant: Variant::Draft,
        include_absent: true,
        content_types: None,
        ids: None,
        tree: Some(TreeSet::ChildrenOf(ParentRef::Leaf(parent))),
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
    };
    read.find(&spec)
        .await
        .unwrap_or_else(|error| panic!("children of {parent} on {site}: {error}"))
        .summaries
}

/// The UX names of summaries of the UX fixture, in their order.
fn ux_names_of(app: &TestApp, summaries: &[LeafSummary], names: &[&'static str]) -> Vec<String> {
    summaries
        .iter()
        .map(|summary| {
            names
                .iter()
                .find(|name| ux_leaf(app, name) == summary.id)
                .map_or_else(|| summary.id.to_string(), |name| (*name).to_owned())
        })
        .collect()
}

/// The children of `leaf.home` in the UX fixture, in their seeded order.
const HOME_CHILDREN: [&str; 7] = [
    "leaf.about",
    "leaf.services",
    "leaf.contact",
    "leaf.spring",
    "leaf.longPage",
    "leaf.news",
    "leaf.categories",
];

/// A new leaf of content type `page` under `leaf.home` of the UX fixture, localized on `demo-en`.
async fn new_ux_page(app: &TestApp, tx: &mut Tx, slug: &str) -> LeafId {
    let z = LeafId::new();
    tx.create_leaf(NewLeaf {
        id: z,
        site_group: "demo".to_owned(),
        content_type: "page".to_owned(),
        parent: ParentRef::Leaf(ux_leaf(app, "leaf.home")),
        index: None,
        stamp: paula_at("2026-12-01T12:00:00Z"),
    })
    .await
    .expect("z created");
    tx.create_localization(
        z,
        "demo-en",
        NewLocalization {
            document: document(slug, json!({ "title": "Z" })),
            stamp: paula_at("2026-12-01T12:00:00Z"),
        },
    )
    .await
    .expect("z localized");
    z
}

/// Whether a path resolves to nothing on a site in both variants.
async fn resolves_nowhere(read: &dyn StorageRead, site: &str, path: &str) -> bool {
    for variant in [Variant::Draft, Variant::Live] {
        if read
            .resolve_path(site, path, variant)
            .await
            .expect("resolve")
            .is_some()
        {
            return false;
        }
    }
    true
}

/// The leaf a path resolves to on a site and variant.
async fn resolved(
    read: &dyn StorageRead,
    site: &str,
    path: &str,
    variant: Variant,
) -> Option<LeafId> {
    read.resolve_path(site, path, variant)
        .await
        .expect("resolve")
        .map(|stored| stored.summary.id)
}

#[laravel::test]
async fn ac_store_34_a_slug_change_rewrites_the_paths_below_it_on_its_site() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let version = version_of(&*storage, id("lab.box"), "lab-en").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let changes = tx
        .set_slug(id("lab.box"), "lab-en", "crate", lab::stamp())
        .await
        .expect("set_slug");
    tx.commit().await.expect("committed");

    assert_eq!(
        changes,
        vec![
            path_change(id("lab.box"), "lab-en", "/box", "/crate", true),
            path_change(id("lab.a"), "lab-en", "/box/alpha", "/crate/alpha", true),
            path_change(id("lab.b"), "lab-en", "/box/bravo", "/crate/bravo", true),
            path_change(
                id("lab.c"),
                "lab-en",
                "/box/charlie",
                "/crate/charlie",
                false
            ),
            path_change(id("lab.d"), "lab-en", "/box/echo", "/crate/echo", true),
        ]
    );
    assert_eq!(
        head(&*storage, id("lab.a"), "lab-nl").await.path.as_deref(),
        Some("/doos/alfa")
    );
    let boxed = head(&*storage, id("lab.box"), "lab-en").await;
    assert_eq!(boxed.version, Some(version));
    assert_eq!(boxed.slug.as_deref(), Some("crate"));
    assert_eq!(boxed.path.as_deref(), Some("/crate"));
    assert_eq!(
        draft_of(&*storage, id("lab.box"), "lab-en").await.slug,
        "box"
    );
    assert_eq!(
        resolved(&*storage, "lab-en", "/crate/alpha", Variant::Live).await,
        Some(id("lab.a"))
    );
    assert!(resolves_nowhere(&*storage, "lab-en", "/box/alpha").await);
}

#[laravel::test]
async fn ac_store_35_a_slug_whose_path_is_taken_is_refused() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .set_slug(id("lab.b"), "lab-en", "alpha", lab::stamp())
        .await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::PathTaken {
            site: "lab-en".to_owned(),
            path: "/box/alpha".to_owned(),
            by: id("lab.a"),
        })
    );
    let b = head(&*storage, id("lab.b"), "lab-en").await;
    assert_eq!(b.path.as_deref(), Some("/box/bravo"));
    assert_eq!(b.slug.as_deref(), Some("bravo"));
}

#[laravel::test]
async fn ac_store_36_disabling_a_leaf_makes_its_subtree_unreachable_on_that_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");

    tx.set_enabled(about, "demo-en", false, eddie_at("2026-12-01T12:00:00Z"))
        .await
        .expect("disabled");
    tx.commit().await.expect("committed");

    let team_en = head(&*storage, team, "demo-en").await;
    assert_eq!(team_en.state, LocalizationState::Enabled);
    assert!(!team_en.reachable);
    assert_eq!(team_en.status, Status::Disabled);
    assert_eq!(
        resolved(&*storage, "demo-en", "/about/team", Variant::Live).await,
        None
    );
    let about_en = head(&*storage, about, "demo-en").await;
    assert_eq!(about_en.state, LocalizationState::Disabled);
    assert_eq!(about_en.status, Status::Disabled);
    assert_eq!(
        head(&*storage, about, "demo-nl").await.status,
        Status::Changed
    );
}

#[laravel::test]
async fn ac_store_37_enabling_again_gives_the_subtree_its_status_back() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");
    tx.set_enabled(about, "demo-en", false, eddie_at("2026-12-01T12:00:00Z"))
        .await
        .expect("disabled");
    tx.commit().await.expect("committed");
    assert_eq!(
        head(&*storage, team, "demo-en").await.status,
        Status::Disabled
    );

    let mut tx = storage.begin().await.expect("a transaction");
    tx.set_enabled(about, "demo-en", true, eddie_at("2026-12-01T12:00:01Z"))
        .await
        .expect("enabled");
    tx.commit().await.expect("committed");

    for leaf in [about, team] {
        let summary = head(&*storage, leaf, "demo-en").await;
        assert_eq!(summary.status, Status::Published, "{leaf}");
        assert!(summary.reachable, "{leaf}");
        assert_eq!(summary.state, LocalizationState::Enabled, "{leaf}");
    }
    assert_eq!(
        resolved(&*storage, "demo-en", "/about/team", Variant::Live).await,
        Some(team)
    );
}

#[laravel::test]
async fn ac_store_38_a_placeholder_cannot_be_enabled() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .set_enabled(team, "demo-nl", true, eddie_at("2026-12-01T12:00:00Z"))
        .await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::NotLocalized {
            leaf: team,
            site: "demo-nl".to_owned()
        })
    );
    assert_eq!(
        head(&*storage, team, "demo-nl").await.state,
        LocalizationState::Absent
    );
}

#[laravel::test]
async fn ac_store_40_a_move_changes_the_paths_where_the_leaf_is_localized() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");

    let changes = tx
        .move_leaf(
            team,
            ParentRef::Leaf(ux_leaf(&app, "leaf.home")),
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await
        .expect("moved");
    tx.commit().await.expect("committed");

    assert_eq!(
        changes,
        vec![path_change(team, "demo-en", "/about/team", "/team", true)]
    );
    let team_en = head(&*storage, team, "demo-en").await;
    assert_eq!(team_en.position, 7);
    assert_eq!(team_en.depth, 2);
    assert_eq!(team_en.parent, ParentRef::Leaf(ux_leaf(&app, "leaf.home")));
    assert_eq!(
        head(&*storage, team, "demo-nl").await.state,
        LocalizationState::Absent
    );
    assert_eq!(
        resolved(&*storage, "demo-en", "/team", Variant::Live).await,
        Some(team)
    );
}

#[laravel::test]
async fn ac_store_41_a_move_rewrites_every_path_of_the_subtree_on_every_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let before_en = head(&*storage, about, "demo-en").await;
    let before_nl = head(&*storage, about, "demo-nl").await;
    let mut tx = storage.begin().await.expect("a transaction");

    let changes = tx
        .move_leaf(
            about,
            ParentRef::Leaf(ux_leaf(&app, "leaf.services")),
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await
        .expect("moved");
    tx.commit().await.expect("committed");

    assert_eq!(
        changes,
        vec![
            path_change(about, "demo-en", "/about", "/services/about", true),
            path_change(team, "demo-en", "/about/team", "/services/about/team", true),
            path_change(about, "demo-nl", "/over-ons", "/diensten/over-ons", true),
        ]
    );
    for before in [before_en, before_nl] {
        let after = head(&*storage, about, &before.site).await;
        assert_eq!(after.version, before.version, "{}", before.site);
        assert_eq!(after.last_revision, before.last_revision, "{}", before.site);
    }
    assert_eq!(head(&*storage, team, "demo-en").await.depth, 4);
    assert_eq!(head(&*storage, about, "demo-en").await.depth, 3);
    assert_eq!(
        resolved(&*storage, "demo-nl", "/diensten/over-ons", Variant::Draft).await,
        Some(about)
    );
}

#[laravel::test]
async fn ac_store_42_a_leaf_cannot_move_into_its_own_subtree() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .move_leaf(
            about,
            ParentRef::Leaf(team),
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await;
    let itself = tx
        .move_leaf(
            about,
            ParentRef::Leaf(about),
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::CycleMove {
            leaf: about,
            target: team
        })
    );
    assert_eq!(
        itself,
        Err(StorageError::CycleMove {
            leaf: about,
            target: about
        })
    );
    assert_eq!(
        head(&*storage, about, "demo-en").await.path.as_deref(),
        Some("/about")
    );
}

#[laravel::test]
async fn ac_store_43_a_leaf_cannot_move_to_another_site_group() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .move_leaf(
            about,
            ParentRef::Leaf(ux_leaf(&app, "leaf.bHome")),
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::CrossGroup {
            leaf: about,
            target_group: "brand-b".to_owned()
        })
    );
    assert_eq!(
        head(&*storage, about, "demo-en").await.path.as_deref(),
        Some("/about")
    );
}

#[laravel::test]
async fn ac_store_44_a_leaf_stays_in_its_area() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let menu = ux_leaf(&app, "leaf.mainMenu");
    let mut tx = storage.begin().await.expect("a transaction");

    let to_data = tx
        .move_leaf(
            about,
            ParentRef::DataRoot,
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await;
    let to_site = tx
        .move_leaf(
            menu,
            ParentRef::Leaf(ux_leaf(&app, "leaf.home")),
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(to_data, Err(StorageError::AreaMismatch { leaf: about }));
    assert_eq!(to_site, Err(StorageError::AreaMismatch { leaf: menu }));
    assert_eq!(
        head(&*storage, menu, "demo-en").await.path.as_deref(),
        Some("/_data/main-menu")
    );
}

#[laravel::test]
async fn ac_store_45_the_new_parent_needs_a_localization_wherever_the_leaf_has_one() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    let long_page = ux_leaf(&app, "leaf.longPage");
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .move_leaf(
            services,
            ParentRef::Leaf(long_page),
            None,
            paula_at("2026-12-01T12:00:00Z"),
        )
        .await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::ParentNotLocalized {
            parent: long_page,
            site: "demo-nl".to_owned()
        })
    );
    let services_en = head(&*storage, services, "demo-en").await;
    assert_eq!(services_en.path.as_deref(), Some("/services"));
    assert_eq!(services_en.position, 1);
}

#[laravel::test]
async fn ac_store_46_a_move_onto_a_taken_path_is_refused() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let y = LeafId::new();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.create_leaf(NewLeaf {
        id: y,
        site_group: "lab".to_owned(),
        content_type: "folder".to_owned(),
        parent: ParentRef::Leaf(id("lab.root")),
        index: None,
        stamp: lab::stamp(),
    })
    .await
    .expect("y created");
    tx.create_localization(y, "lab-en", localization("alpha", json!({ "title": "Y" })))
        .await
        .expect("y localized");
    tx.commit().await.expect("committed");
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx
        .move_leaf(
            id("lab.a"),
            ParentRef::Leaf(id("lab.root")),
            None,
            lab::stamp(),
        )
        .await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::PathTaken {
            site: "lab-en".to_owned(),
            path: "/alpha".to_owned(),
            by: y,
        })
    );
    let a = head(&*storage, id("lab.a"), "lab-en").await;
    assert_eq!(a.path.as_deref(), Some("/box/alpha"));
    assert_eq!(a.position, 0);
    assert_eq!(a.parent, ParentRef::Leaf(id("lab.box")));
}

#[laravel::test]
async fn ac_store_47_a_reorder_moves_the_leaf_among_its_siblings_on_every_site() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let home = ux_leaf(&app, "leaf.home");
    let mut tx = storage.begin().await.expect("a transaction");

    tx.reorder(
        ux_leaf(&app, "leaf.contact"),
        1,
        paula_at("2026-12-01T12:00:00Z"),
    )
    .await
    .expect("reordered");
    tx.commit().await.expect("committed");

    let expected = [
        "leaf.about",
        "leaf.contact",
        "leaf.services",
        "leaf.spring",
        "leaf.longPage",
        "leaf.news",
        "leaf.categories",
    ];
    for site in ["demo-nl", "demo-en"] {
        let summaries = children(&*storage, home, site).await;
        assert_eq!(
            ux_names_of(&app, &summaries, &HOME_CHILDREN),
            expected,
            "{site}"
        );
        assert_eq!(
            summaries
                .iter()
                .map(|summary| summary.position)
                .collect::<Vec<_>>(),
            (0..7).collect::<Vec<_>>(),
            "{site}"
        );
    }
    let nl = children(&*storage, home, "demo-nl").await;
    assert_eq!(
        nl[4].state,
        LocalizationState::Absent,
        "longPage is a placeholder on demo-nl"
    );
}

#[laravel::test]
async fn ac_store_48_a_reorder_index_is_clamped_to_the_last_position() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    tx.reorder(
        ux_leaf(&app, "leaf.about"),
        99,
        paula_at("2026-12-01T12:00:00Z"),
    )
    .await
    .expect("reordered");
    tx.commit().await.expect("committed");

    assert_eq!(
        head(&*storage, ux_leaf(&app, "leaf.about"), "demo-en")
            .await
            .position,
        6
    );
    assert_eq!(
        head(&*storage, ux_leaf(&app, "leaf.services"), "demo-en")
            .await
            .position,
        0
    );
    let positions: Vec<u32> = children(&*storage, ux_leaf(&app, "leaf.home"), "demo-en")
        .await
        .iter()
        .map(|summary| summary.position)
        .collect();
    assert_eq!(positions, (0..7).collect::<Vec<_>>());
}

#[laravel::test]
async fn ac_store_49_a_trashed_subtree_leaves_the_tree_and_its_paths() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");

    let trashed = tx
        .trash(about, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("trashed");
    tx.commit().await.expect("committed");

    assert_eq!(trashed, vec![about, team]);
    for leaf in [about, team] {
        assert_eq!(
            head(&*storage, leaf, "demo-en").await.trashed_in,
            Some(about)
        );
    }
    for (site, path) in [
        ("demo-en", "/about"),
        ("demo-en", "/about/team"),
        ("demo-nl", "/over-ons"),
    ] {
        assert!(
            resolves_nowhere(&*storage, site, path).await,
            "{site} {path}"
        );
    }
    assert_eq!(
        head(&*storage, ux_leaf(&app, "leaf.services"), "demo-en")
            .await
            .position,
        0
    );
}

#[laravel::test]
async fn ac_store_50_the_trash_keeps_versions_and_revisions() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let version_en = version_of(&*storage, about, "demo-en").await;
    let version_nl = version_of(&*storage, about, "demo-nl").await;
    assert_eq!(
        storage
            .revisions(about, "demo-nl")
            .await
            .expect("revisions")
            .len(),
        3
    );
    let mut tx = storage.begin().await.expect("a transaction");

    tx.trash(about, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("trashed");
    tx.commit().await.expect("committed");

    assert_eq!(
        storage
            .revisions(about, "demo-nl")
            .await
            .expect("revisions")
            .len(),
        3
    );
    assert_eq!(version_of(&*storage, about, "demo-en").await, version_en);
    assert_eq!(version_of(&*storage, about, "demo-nl").await, version_nl);
    assert!(
        storage
            .load(about, "demo-en", Variant::Draft)
            .await
            .expect("load")
            .is_none()
    );
}

#[laravel::test]
async fn ac_store_51_a_restored_leaf_has_lost_its_schedule() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let spring = ux_leaf(&app, "leaf.spring");
    assert!(head(&*storage, spring, "demo-en").await.has_scheduled);
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(spring, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("trashed");
    tx.commit().await.expect("committed");
    let mut tx = storage.begin().await.expect("a transaction");

    let restored = tx
        .restore(spring, paula_at("2026-12-01T12:00:01Z"))
        .await
        .expect("restored");
    tx.commit().await.expect("committed");

    assert_eq!(restored, vec![spring]);
    let spring_en = head(&*storage, spring, "demo-en").await;
    assert!(!spring_en.has_scheduled);
    assert_eq!(spring_en.status, Status::Draft);
    assert_eq!(spring_en.trashed_in, None);
}

#[laravel::test]
async fn ac_store_52_a_restored_leaf_returns_to_its_place_as_it_was() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let home = ux_leaf(&app, "leaf.home");
    let long_page = ux_leaf(&app, "leaf.longPage");
    let before = head(&*storage, long_page, "demo-en").await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(long_page, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("trashed");
    tx.commit().await.expect("committed");
    assert_eq!(children(&*storage, home, "demo-en").await.len(), 6);
    let mut tx = storage.begin().await.expect("a transaction");

    let restored = tx
        .restore(long_page, paula_at("2026-12-01T12:00:01Z"))
        .await
        .expect("restored");
    tx.commit().await.expect("committed");

    assert_eq!(restored, vec![long_page]);
    let summaries = children(&*storage, home, "demo-en").await;
    assert_eq!(ux_names_of(&app, &summaries, &HOME_CHILDREN), HOME_CHILDREN);
    assert_eq!(
        summaries
            .iter()
            .map(|summary| summary.position)
            .collect::<Vec<_>>(),
        (0..7).collect::<Vec<_>>()
    );
    let after = head(&*storage, long_page, "demo-en").await;
    assert_eq!(after.status, Status::Published);
    assert_eq!(after.version, before.version);
    assert_eq!(after.last_revision, before.last_revision);
    assert_eq!(
        head(&*storage, long_page, "demo-nl").await.state,
        LocalizationState::Absent
    );
}

#[laravel::test]
async fn ac_store_53_a_restore_onto_a_taken_path_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let contact = ux_leaf(&app, "leaf.contact");
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(contact, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("trashed");
    let z = new_ux_page(&app, &mut tx, "contact").await;
    tx.commit().await.expect("committed");
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx.restore(contact, paula_at("2026-12-01T12:00:01Z")).await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::PathTaken {
            site: "demo-en".to_owned(),
            path: "/contact".to_owned(),
            by: z,
        })
    );
    assert_eq!(
        head(&*storage, contact, "demo-en").await.trashed_in,
        Some(contact)
    );
}

#[laravel::test]
async fn ac_store_54_a_leaf_cannot_be_restored_under_a_trashed_parent() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(team, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("team trashed");
    tx.trash(about, paula_at("2026-12-01T12:00:01Z"))
        .await
        .expect("about trashed");

    let result = tx.restore(team, paula_at("2026-12-01T12:00:02Z")).await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(result, Err(StorageError::ParentTrashed { parent: about }));
    assert_eq!(
        head(&*storage, team, "demo-en").await.trashed_in,
        Some(team)
    );
}

#[laravel::test]
async fn ac_store_55_an_earlier_trash_item_stays_when_its_parent_comes_back() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(team, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("team trashed");

    let trashed = tx
        .trash(about, paula_at("2026-12-01T12:00:01Z"))
        .await
        .expect("about trashed");
    let restored = tx
        .restore(about, paula_at("2026-12-01T12:00:02Z"))
        .await
        .expect("about restored");
    tx.commit().await.expect("committed");

    assert_eq!(trashed, vec![about]);
    assert_eq!(restored, vec![about]);
    assert_eq!(
        head(&*storage, team, "demo-en").await.trashed_in,
        Some(team)
    );
    assert_eq!(head(&*storage, about, "demo-en").await.trashed_in, None);
    assert_eq!(
        resolved(&*storage, "demo-en", "/about", Variant::Live).await,
        Some(about)
    );
    assert!(resolves_nowhere(&*storage, "demo-en", "/about/team").await);
}

#[laravel::test]
async fn ac_store_57_a_purge_removes_the_item_with_every_leaf_below_it() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let team = ux_leaf(&app, "leaf.team");
    let leaves = app.database().count("oxleaf_leaves").await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(team, paula_at("2026-12-01T12:00:00Z"))
        .await
        .expect("team trashed");
    tx.trash(about, paula_at("2026-12-01T12:00:01Z"))
        .await
        .expect("about trashed");

    let purged = tx.purge(about).await.expect("purged");
    tx.commit().await.expect("committed");

    assert_eq!(purged, vec![about, team]);
    for leaf in [about, team] {
        assert!(
            storage.head(leaf, "demo-en").await.expect("head").is_none(),
            "{leaf}"
        );
    }
    assert_eq!(app.database().count("oxleaf_leaves").await, leaves - 2);
}

#[laravel::test]
async fn ac_store_58_only_a_trash_item_can_be_purged() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let mut tx = storage.begin().await.expect("a transaction");

    let result = tx.purge(about).await;
    tx.commit().await.expect("the transaction is still usable");

    assert_eq!(
        result,
        Err(StorageError::NotFound {
            leaf: Some(about),
            site: None
        })
    );
    assert!(
        storage
            .head(about, "demo-en")
            .await
            .expect("head")
            .is_some()
    );
}

#[laravel::test]
async fn ac_store_69_a_requested_slug_takes_effect_only_through_set_slug() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let services = ux_leaf(&app, "leaf.services");
    let mut renamed = draft_of(&*storage, services, "demo-en").await;
    renamed.slug = "what-we-do".to_owned();
    let mut tx = storage.begin().await.expect("a transaction");

    tx.write_draft(services, "demo-en", eddie_writes(renamed, None))
        .await
        .expect("written");
    let written = head(&tx, services, "demo-en").await;
    tx.publish(
        services,
        "demo-en",
        PublishFrom::Draft,
        paula_at("2026-12-01T12:00:01Z"),
    )
    .await
    .expect("published");
    let published = head(&tx, services, "demo-en").await;
    let live_before = resolved(&tx, "demo-en", "/services", Variant::Live).await;
    let changes = tx
        .set_slug(
            services,
            "demo-en",
            "what-we-do",
            paula_at("2026-12-01T12:00:01Z"),
        )
        .await
        .expect("set_slug");
    tx.commit().await.expect("committed");

    assert_eq!(written.status, Status::Changed);
    assert_eq!(written.path.as_deref(), Some("/services"));
    assert_eq!(published.status, Status::Published);
    assert_eq!(published.path.as_deref(), Some("/services"));
    assert_eq!(live_before, Some(services));
    assert_eq!(
        changes,
        vec![path_change(
            services,
            "demo-en",
            "/services",
            "/what-we-do",
            true
        )]
    );
    assert_eq!(
        resolved(&*storage, "demo-en", "/what-we-do", Variant::Live).await,
        Some(services)
    );
    assert_eq!(
        resolved(&*storage, "demo-en", "/services", Variant::Live).await,
        None
    );
    let after = head(&*storage, services, "demo-en").await;
    assert_eq!(after.status, Status::Published);
    assert_eq!(after.version, published.version);
}

/// A new folder under `parent` in `Lab/base`, localized on the given sites with one slug.
async fn new_folder(tx: &mut Tx, parent: LeafId, slug: &str, sites: &[&str]) -> LeafId {
    let folder = LeafId::new();
    tx.create_leaf(NewLeaf {
        id: folder,
        site_group: "lab".to_owned(),
        content_type: "folder".to_owned(),
        parent: ParentRef::Leaf(parent),
        index: None,
        stamp: lab::stamp(),
    })
    .await
    .expect("folder created");
    for site in sites {
        tx.create_localization(folder, site, localization(slug, json!({ "title": slug })))
            .await
            .expect("folder localized");
    }
    folder
}

/// The children of `lab.box` on `lab-en` as `Lab/base` names.
async fn box_children(read: &dyn StorageRead) -> Vec<&'static str> {
    children(read, id("lab.box"), "lab-en")
        .await
        .iter()
        .map(|summary| {
            lab::LEAVES
                .into_iter()
                .find(|name| id(name) == summary.id)
                .unwrap_or("?")
        })
        .collect()
}

/// `tree_version` of a site group.
async fn tree_version(app: &TestApp, group: &str) -> i64 {
    app.database()
        .query(
            "SELECT tree_version FROM oxleaf_trees WHERE site_group = $1",
            &[json!(group)],
        )
        .await
        .first()
        .and_then(|row| row.get("tree_version").and_then(Value::as_i64))
        .unwrap_or_else(|| panic!("no tree row for {group}"))
}

/// Every row of the tables that hold documents and derived rows, whole and in a fixed order.
async fn derived_rows(app: &TestApp) -> Vec<(String, Vec<Value>)> {
    let tables = [
        ("oxleaf_documents", "leaf_id, site, variant"),
        ("oxleaf_revisions", "leaf_id, site, number"),
        ("oxleaf_index_text", "leaf_id, site, variant, field, ord"),
        ("oxleaf_index_number", "leaf_id, site, variant, field, ord"),
        (
            "oxleaf_index_datetime",
            "leaf_id, site, variant, field, ord",
        ),
        ("oxleaf_index_bool", "leaf_id, site, variant, field, ord"),
        ("oxleaf_relations", "source_leaf_id, site, variant, ord"),
        ("oxleaf_search_docs", "id"),
    ];
    let mut dump = Vec::new();
    for (table, order) in tables {
        let rows = app
            .database()
            .query(&format!("SELECT * FROM {table} ORDER BY {order}"), &[])
            .await
            .into_iter()
            .map(Value::Object)
            .collect();
        dump.push((table.to_owned(), rows));
    }
    dump
}

#[laravel::test]
async fn trashed_rows_keep_current_paths_through_slug_changes_and_moves() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.c"), lab::stamp()).await.expect("trashed");
    let f = new_folder(&mut tx, id("lab.root"), "f", &["lab-en", "lab-nl"]).await;

    let renamed = tx
        .set_slug(id("lab.box"), "lab-en", "crate", lab::stamp())
        .await
        .expect("set_slug");
    let moved = tx
        .move_leaf(id("lab.box"), ParentRef::Leaf(f), None, lab::stamp())
        .await
        .expect("moved");
    tx.commit().await.expect("committed");

    assert_eq!(
        renamed.iter().map(|change| change.leaf).collect::<Vec<_>>(),
        [id("lab.box"), id("lab.a"), id("lab.b"), id("lab.d")],
        "a row in the trash is rewritten but not reported"
    );
    assert_eq!(
        moved
            .iter()
            .map(|change| (change.site.as_str(), change.new_path.as_str()))
            .collect::<Vec<_>>(),
        [
            ("lab-en", "/f/crate"),
            ("lab-en", "/f/crate/alpha"),
            ("lab-en", "/f/crate/bravo"),
            ("lab-en", "/f/crate/echo"),
            ("lab-nl", "/f/doos"),
            ("lab-nl", "/f/doos/alfa"),
        ]
    );
    let c = head(&*storage, id("lab.c"), "lab-en").await;
    assert_eq!(c.path.as_deref(), Some("/f/crate/charlie"));
    assert_eq!(c.depth, 4);
    let lineage = app
        .database()
        .query(
            "SELECT lineage FROM oxleaf_leaves WHERE id = $1",
            &[json!(id("lab.c"))],
        )
        .await;
    assert_eq!(
        lineage[0]["lineage"],
        json!(format!(
            "{}/{f}/{}/{}/",
            id("lab.root"),
            id("lab.box"),
            id("lab.c")
        ))
    );

    let mut tx = storage.begin().await.expect("a transaction");
    let restored = tx
        .restore(id("lab.c"), lab::stamp())
        .await
        .expect("restored");
    tx.commit().await.expect("committed");

    assert_eq!(restored, vec![id("lab.c")]);
    assert_eq!(
        resolved(&*storage, "lab-en", "/f/crate/charlie", Variant::Draft).await,
        Some(id("lab.c"))
    );
    assert_eq!(
        box_children(&*storage).await,
        ["lab.a", "lab.b", "lab.c", "lab.d"]
    );
}

#[laravel::test]
async fn structural_writes_change_no_derived_row_and_each_counts_once_in_the_tree_version() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let rows = derived_rows(&app).await;
    let mut version = tree_version(&app, "lab").await;

    let steps: Vec<(&str, bool)> = vec![
        ("set_slug", true),
        ("set_slug refused", false),
        ("set_enabled", true),
        ("move_leaf", true),
        ("move_leaf refused", false),
        ("reorder", true),
        ("trash", true),
        ("restore", true),
        ("restore refused", false),
    ];
    for (step, succeeds) in steps {
        let mut tx = storage.begin().await.expect("a transaction");
        let result = match step {
            "set_slug" => tx
                .set_slug(id("lab.box"), "lab-en", "crate", lab::stamp())
                .await
                .map(drop),
            "set_slug refused" => tx
                .set_slug(id("lab.b"), "lab-en", "alpha", lab::stamp())
                .await
                .map(drop),
            "set_enabled" => {
                tx.set_enabled(id("lab.box"), "lab-nl", false, lab::stamp())
                    .await
            }
            "move_leaf" => tx
                .move_leaf(
                    id("lab.c"),
                    ParentRef::Leaf(id("lab.root")),
                    None,
                    lab::stamp(),
                )
                .await
                .map(drop),
            "move_leaf refused" => tx
                .move_leaf(
                    id("lab.box"),
                    ParentRef::Leaf(id("lab.a")),
                    None,
                    lab::stamp(),
                )
                .await
                .map(drop),
            "reorder" => tx.reorder(id("lab.d"), 0, lab::stamp()).await,
            "trash" => tx.trash(id("lab.a"), lab::stamp()).await.map(drop),
            "restore" => tx.restore(id("lab.a"), lab::stamp()).await.map(drop),
            "restore refused" => tx.restore(id("lab.a"), lab::stamp()).await.map(drop),
            _ => unreachable!(),
        };
        tx.commit().await.expect("committed");
        assert_eq!(result.is_ok(), succeeds, "{step}: {result:?}");
        let now = tree_version(&app, "lab").await;
        assert_eq!(now, version + i64::from(succeeds), "{step}");
        version = now;
    }

    assert_eq!(derived_rows(&app).await, rows);
    let c = head(&*storage, id("lab.c"), "lab-en").await;
    assert_eq!(c.path.as_deref(), Some("/charlie"));
    assert_eq!(
        head(&*storage, id("lab.box"), "lab-nl").await.status,
        Status::Disabled
    );
    assert!(
        !head(&*storage, id("lab.a"), "lab-nl").await.reachable,
        "lab.a follows its parent's switch on lab-nl after the restore"
    );
    assert_eq!(box_children(&*storage).await, ["lab.d", "lab.a", "lab.b"]);
}

#[laravel::test]
async fn a_purge_deletes_every_row_of_the_purged_leaves() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.b"), lab::stamp())
        .await
        .expect("b trashed");
    tx.trash(id("lab.box"), lab::stamp())
        .await
        .expect("box trashed");

    let purged = tx.purge(id("lab.box")).await.expect("purged");
    tx.commit().await.expect("committed");

    assert_eq!(
        purged,
        [
            id("lab.box"),
            id("lab.a"),
            id("lab.b"),
            id("lab.c"),
            id("lab.d")
        ]
    );
    for (table, column) in [
        ("oxleaf_leaves", "id"),
        ("oxleaf_localizations", "leaf_id"),
        ("oxleaf_documents", "leaf_id"),
        ("oxleaf_revisions", "leaf_id"),
        ("oxleaf_index_text", "leaf_id"),
        ("oxleaf_index_number", "leaf_id"),
        ("oxleaf_index_datetime", "leaf_id"),
        ("oxleaf_index_bool", "leaf_id"),
        ("oxleaf_search_docs", "leaf_id"),
        ("oxleaf_relations", "source_leaf_id"),
    ] {
        for leaf in &purged {
            let rows = app
                .database()
                .query(
                    &format!("SELECT {column} FROM {table} WHERE {column} = $1"),
                    &[json!(leaf)],
                )
                .await;
            assert!(rows.is_empty(), "{table} still holds {leaf}");
        }
    }
    assert_eq!(app.database().count("oxleaf_leaves").await, 3);
    assert_eq!(
        app.database().count("oxleaf_search").await,
        app.database().count("oxleaf_search_docs").await,
        "no full-text row without its document"
    );
    assert_eq!(storage.descendant_count(id("lab.root"), true).await, Ok(0));
}

#[laravel::test]
async fn write_primitives_refuse_a_leaf_in_the_trash() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let b = id("lab.b");
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(b, lab::stamp()).await.expect("trashed");
    let trashed = StorageError::Trashed { leaf: b, item: b };

    assert_eq!(
        tx.set_slug(b, "lab-en", "bee", lab::stamp()).await,
        Err(trashed.clone())
    );
    assert_eq!(
        tx.set_enabled(b, "lab-en", false, lab::stamp()).await,
        Err(trashed.clone())
    );
    assert_eq!(
        tx.move_leaf(b, ParentRef::Leaf(id("lab.root")), None, lab::stamp())
            .await,
        Err(trashed.clone())
    );
    assert_eq!(tx.reorder(b, 0, lab::stamp()).await, Err(trashed.clone()));
    assert_eq!(
        tx.move_leaf(id("lab.a"), ParentRef::Leaf(b), None, lab::stamp())
            .await,
        Err(trashed)
    );
    let not_found = |leaf| StorageError::NotFound {
        leaf: Some(leaf),
        site: None,
    };
    assert_eq!(
        tx.restore(id("lab.a"), lab::stamp()).await,
        Err(not_found(id("lab.a")))
    );
    assert_eq!(tx.purge(id("lab.a")).await, Err(not_found(id("lab.a"))));
    let unknown = LeafId::new();
    assert_eq!(
        tx.move_leaf(unknown, ParentRef::SiteRoot, None, lab::stamp())
            .await,
        Err(not_found(unknown))
    );
    assert_eq!(
        tx.move_leaf(id("lab.a"), ParentRef::Leaf(unknown), None, lab::stamp())
            .await,
        Err(not_found(unknown))
    );
    assert_eq!(
        tx.set_slug(unknown, "lab-en", "x", lab::stamp()).await,
        Err(StorageError::NotFound {
            leaf: Some(unknown),
            site: Some("lab-en".to_owned())
        })
    );
    assert_eq!(tx.restore(b, lab::stamp()).await, Ok(vec![b]));
    assert_eq!(tx.restore(b, lab::stamp()).await, Err(not_found(b)));
    tx.commit().await.expect("committed");
}

#[laravel::test]
async fn slugs_moves_and_reorders_keep_to_their_rules() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    // An unchanged slug changes nothing; the root leaf's slug stays empty.
    assert_eq!(
        tx.set_slug(id("lab.a"), "lab-en", "alpha", lab::stamp())
            .await,
        Ok(Vec::new())
    );
    assert_eq!(
        tx.set_slug(id("lab.root"), "lab-en", "", lab::stamp())
            .await,
        Ok(Vec::new())
    );
    assert_eq!(
        tx.set_slug(id("lab.root"), "lab-en", "home", lab::stamp())
            .await,
        Err(StorageError::InvalidSlug {
            slug: "home".to_owned()
        })
    );
    assert!(matches!(
        tx.set_slug(id("lab.a"), "lab-en", "a/b", lab::stamp())
            .await,
        Err(StorageError::InvalidSlug { .. })
    ));
    assert!(matches!(
        tx.set_slug(id("lab.a"), "lab-en", "a\0b", lab::stamp())
            .await,
        Err(StorageError::InvalidDocument { .. })
    ));
    assert_eq!(
        tx.set_slug(id("lab.b"), "lab-nl", "bravo", lab::stamp())
            .await,
        Err(StorageError::NotLocalized {
            leaf: id("lab.b"),
            site: "lab-nl".to_owned()
        })
    );
    // A move to the current parent is a reorder: no path changes.
    assert_eq!(
        tx.move_leaf(
            id("lab.d"),
            ParentRef::Leaf(id("lab.box")),
            Some(0),
            lab::stamp()
        )
        .await,
        Ok(Vec::new())
    );
    assert_eq!(
        box_children(&tx).await,
        ["lab.d", "lab.a", "lab.b", "lab.c"]
    );
    tx.reorder(id("lab.d"), 2, lab::stamp())
        .await
        .expect("reordered");
    assert_eq!(
        box_children(&tx).await,
        ["lab.a", "lab.b", "lab.d", "lab.c"]
    );
    // A move with an index: the new siblings make room, the old ones close the gap.
    let changes = tx
        .move_leaf(
            id("lab.a"),
            ParentRef::Leaf(id("lab.root")),
            Some(0),
            lab::stamp(),
        )
        .await
        .expect("moved");
    assert_eq!(
        changes,
        vec![
            path_change(id("lab.a"), "lab-en", "/box/alpha", "/alpha", true),
            path_change(id("lab.a"), "lab-nl", "/doos/alfa", "/alfa", false),
        ]
    );
    assert_eq!(box_children(&tx).await, ["lab.b", "lab.d", "lab.c"]);
    let a = head(&tx, id("lab.a"), "lab-en").await;
    assert_eq!((a.position, a.depth), (0, 2));
    assert_eq!(head(&tx, id("lab.box"), "lab-en").await.position, 1);
    assert_eq!(
        head(&tx, id("lab.a"), "lab-nl").await.path.as_deref(),
        Some("/alfa")
    );
    tx.commit().await.expect("committed");
}

#[laravel::test]
async fn a_move_that_would_put_a_leaf_deeper_than_32_is_refused() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    // A chain of 30 folders under the root: depths 2 to 31.
    let mut last = id("lab.root");
    for n in 1..=30 {
        last = new_folder(&mut tx, last, &format!("c{n}"), &["lab-en", "lab-nl"]).await;
    }
    assert_eq!(head(&tx, last, "lab-en").await.depth, 31);

    // `lab.box` (depth 2) with its items (depth 3) would end at 32 and 33.
    let deep = tx
        .move_leaf(id("lab.box"), ParentRef::Leaf(last), None, lab::stamp())
        .await;
    // `lab.a` alone ends at 32, the limit.
    let a = tx
        .move_leaf(id("lab.a"), ParentRef::Leaf(last), None, lab::stamp())
        .await;
    tx.commit().await.expect("committed");

    assert_eq!(deep, Err(StorageError::TooDeep { depth: 33 }));
    assert!(a.is_ok(), "{a:?}");
    assert_eq!(head(&*storage, id("lab.a"), "lab-en").await.depth, 32);
    assert_eq!(
        head(&*storage, id("lab.box"), "lab-en").await.depth,
        2,
        "the refused move changed nothing"
    );
}

#[laravel::test]
async fn a_restored_item_goes_back_to_its_saved_position_or_the_last() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.d"), lab::stamp())
        .await
        .expect("d trashed");
    tx.trash(id("lab.a"), lab::stamp())
        .await
        .expect("a trashed");
    tx.trash(id("lab.b"), lab::stamp())
        .await
        .expect("b trashed");
    assert_eq!(box_children(&tx).await, ["lab.c"]);

    tx.restore(id("lab.d"), lab::stamp())
        .await
        .expect("d restored");
    let after_d = box_children(&tx).await;
    tx.restore(id("lab.a"), lab::stamp())
        .await
        .expect("a restored");
    let after_a = box_children(&tx).await;
    tx.commit().await.expect("committed");

    assert_eq!(after_d, ["lab.c", "lab.d"], "min(saved 3, 1 sibling)");
    assert_eq!(
        after_a,
        ["lab.a", "lab.c", "lab.d"],
        "min(saved 0, 2 siblings)"
    );
    let positions: Vec<u32> = children(&*storage, id("lab.box"), "lab-en")
        .await
        .iter()
        .map(|summary| summary.position)
        .collect();
    assert_eq!(positions, [0, 1, 2]);
}

/// The working-draft query on `Item` for `lab-en` with one filter (the data form the typed builder's
/// `Leaf::<Item>::query().site("lab-en").working_draft().where_eq(..)` will produce).
fn draft_items_where(filter: oxleaf::query::Filter) -> QuerySpec {
    QuerySpec {
        site: Some("lab-en".to_owned()),
        variant: Variant::Draft,
        include_absent: false,
        content_types: Some(vec!["item".to_owned()]),
        ids: None,
        tree: None,
        scope: ReadScope::all(),
        filters: vec![filter],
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

fn rank_is(rank: i32) -> oxleaf::query::Filter {
    oxleaf::query::Filter::Eq("rank".to_owned(), rank.into())
}

/// The `Lab/base` name of a leaf.
fn lab_name(leaf: LeafId) -> &'static str {
    lab::LEAVES
        .into_iter()
        .find(|name| id(name) == leaf)
        .unwrap_or("?")
}

/// The names of what a query finds.
async fn lab_found(read: &dyn StorageRead, spec: &QuerySpec) -> Vec<&'static str> {
    read.find(spec)
        .await
        .unwrap_or_else(|error| panic!("{spec:?}: {error}"))
        .summaries
        .iter()
        .map(|summary| lab_name(summary.id))
        .collect()
}

/// Every stored copy of a content type, following `next` page by page; also the page sizes.
async fn scan_all(
    read: &dyn StorageRead,
    content_type: &str,
    kinds: &[DocKind],
    limit: u32,
) -> (Vec<oxleaf::storage::ScanItem>, Vec<usize>) {
    let mut spec = oxleaf::storage::ScanSpec {
        content_type: content_type.to_owned(),
        kinds: kinds.to_vec(),
        after: None,
        limit,
    };
    let (mut items, mut pages) = (Vec::new(), Vec::new());
    loop {
        let page = read.scan(&spec).await.expect("a page of the scan");
        pages.push(page.items.len());
        items.extend(page.items);
        match page.next {
            Some(next) => spec.after = Some(next),
            None => return (items, pages),
        }
        assert!(pages.len() <= 100, "the scan ends");
    }
}

/// The revision number a scanned revision has in `Lab/base` (its id is `rev.<leaf>.<site>.<n>`).
fn lab_revision_number(item: &oxleaf::storage::ScanItem) -> Option<u32> {
    let id = item.revision?;
    (1..=3).find(|n| lab::revision_id(lab_name(item.leaf), &item.site, *n) == id)
}

const ALL_KINDS: [DocKind; 4] = [
    DocKind::Draft,
    DocKind::Live,
    DocKind::Scheduled,
    DocKind::Revision,
];

#[laravel::test]
async fn ac_store_80_a_scan_returns_every_stored_copy_once_page_by_page() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let (items, pages) = scan_all(&*storage, "item", &ALL_KINDS, 5).await;

    assert_eq!(pages, [5, 5, 5, 2]);
    let mut seen = std::collections::HashSet::new();
    for item in &items {
        assert!(
            seen.insert((item.leaf, item.site.clone(), item.kind, item.revision)),
            "{} on {} ({:?}) came twice",
            lab_name(item.leaf),
            item.site,
            item.kind
        );
    }
    let count = |kind: DocKind| items.iter().filter(|item| item.kind == kind).count();
    assert_eq!(count(DocKind::Draft), 5);
    assert_eq!(count(DocKind::Live), 3);
    assert_eq!(count(DocKind::Scheduled), 0);
    assert_eq!(count(DocKind::Revision), 9);

    // The order: leaf `seq`, site handle, kind, revision number.
    let order: Vec<(&str, &str, DocKind, Option<u32>)> = items
        .iter()
        .map(|item| {
            (
                lab_name(item.leaf),
                item.site.as_str(),
                item.kind,
                lab_revision_number(item),
            )
        })
        .collect();
    use DocKind::{Draft, Live, Revision};
    assert_eq!(
        order,
        [
            ("lab.a", "lab-en", Draft, None),
            ("lab.a", "lab-en", Live, None),
            ("lab.a", "lab-en", Revision, Some(1)),
            ("lab.a", "lab-en", Revision, Some(2)),
            ("lab.a", "lab-nl", Draft, None),
            ("lab.a", "lab-nl", Revision, Some(1)),
            ("lab.b", "lab-en", Draft, None),
            ("lab.b", "lab-en", Live, None),
            ("lab.b", "lab-en", Revision, Some(1)),
            ("lab.b", "lab-en", Revision, Some(2)),
            ("lab.c", "lab-en", Draft, None),
            ("lab.c", "lab-en", Revision, Some(1)),
            ("lab.d", "lab-en", Draft, None),
            ("lab.d", "lab-en", Live, None),
            ("lab.d", "lab-en", Revision, Some(1)),
            ("lab.d", "lab-en", Revision, Some(2)),
            ("lab.d", "lab-en", Revision, Some(3)),
        ]
    );
    // Each item is the stored copy.
    let title = |at: usize| items[at].document.fields["title"].clone();
    assert_eq!(title(12), json!("Echo two"), "the working draft of lab.d");
    assert_eq!(title(13), json!("Écho"), "the live version of lab.d");
    assert_eq!(title(14), json!("Écho"), "revision 1 of lab.d");
    assert_eq!(title(16), json!("Echo two"), "revision 3 of lab.d");
    assert_eq!(items[4].document.slug, "alfa");
}

#[laravel::test]
async fn ac_store_81_rewriting_a_working_draft_increments_only_its_version() {
    let app = lab::base_app().await;
    let storage = app.storage();
    // `Lab/base` stamps every draft `System` at the instant the clock stands at, so a rewrite
    // that re-stamped the draft would leave the stamp as it was. `eddie` saves lab.c's own
    // document again a few seconds later, and the clock moves an hour on before the rewrite:
    // a re-stamp now changes `draft_actor`, its names and `draft_updated_at`.
    let document = draft_of(&*storage, id("lab.c"), "lab-en").await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        id("lab.c"),
        "lab-en",
        DraftWrite {
            expected: None,
            document,
            stamp: eddie_at("2026-12-01T12:00:05Z"),
        },
    )
    .await
    .expect("saved by eddie");
    tx.commit().await.expect("committed");
    let before = head(&*storage, id("lab.c"), "lab-en").await;
    assert_eq!(before.draft_actor, Some(ux_user("user.eddie")));
    assert_eq!(before.draft_updated_at, Some(at("2026-12-01T12:00:05Z")));
    let version = before.version.expect("a version").get();
    app.clock().advance(std::time::Duration::from_secs(3600));

    let (items, _) = scan_all(&*storage, "item", &[DocKind::Draft], 500).await;
    let item = items
        .into_iter()
        .find(|item| item.leaf == id("lab.c"))
        .expect("the working draft of lab.c");
    let mut document = item.document.clone();
    document.fields.insert("rank".to_owned(), json!(9));
    let mut tx = storage.begin().await.expect("a transaction");
    tx.rewrite(&item, document).await.expect("rewritten");
    tx.commit().await.expect("committed");

    let after = head(&*storage, id("lab.c"), "lab-en").await;
    assert_eq!(after.version.expect("a version").get(), version + 1);
    assert_eq!(after.last_revision, before.last_revision);
    assert_eq!(after.draft_actor, before.draft_actor);
    assert_eq!(after.draft_actor_names, before.draft_actor_names);
    assert_eq!(after.draft_updated_at, before.draft_updated_at);
    assert_eq!(
        after.draft_revision, before.draft_revision,
        "no pointer moved"
    );
    assert_eq!(
        lab_found(&*storage, &draft_items_where(rank_is(9))).await,
        ["lab.c"]
    );
    assert!(
        lab_found(&*storage, &draft_items_where(rank_is(2)))
            .await
            .is_empty(),
        "the old index row is gone"
    );
    let stored = storage
        .load(id("lab.c"), "lab-en", Variant::Draft)
        .await
        .expect("loaded")
        .expect("a working draft");
    assert_eq!(stored.document.fields["rank"], json!(9));
}

#[laravel::test]
async fn ac_store_82_rewriting_a_revision_keeps_its_metadata() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let version = head(&*storage, id("lab.d"), "lab-en").await.version;
    let before = storage
        .revision(id("lab.d"), "lab-en", 1)
        .await
        .expect("read")
        .expect("revision 1");

    let (items, _) = scan_all(&*storage, "item", &[DocKind::Revision], 500).await;
    let item = items
        .into_iter()
        .find(|item| item.leaf == id("lab.d") && item.site == "lab-en")
        .expect("the first revision of lab.d on lab-en");
    assert_eq!(item.revision, Some(lab::revision_id("lab.d", "lab-en", 1)));
    assert_eq!(before.meta.created_at, lab::base_time());
    // Revision 1 was created at the instant the clock stands at: move the clock, so a rewrite
    // that reset `created_at` to now would change it.
    app.clock().advance(std::time::Duration::from_secs(3600));
    let mut document = item.document.clone();
    document.fields.insert("note".to_owned(), json!("migrated"));
    let mut tx = storage.begin().await.expect("a transaction");
    tx.rewrite(&item, document).await.expect("rewritten");
    tx.commit().await.expect("committed");

    let after = storage
        .revision(id("lab.d"), "lab-en", 1)
        .await
        .expect("read")
        .expect("revision 1");
    assert_eq!(after.document.fields["note"], json!("migrated"));
    assert_ne!(after.meta.hash, before.meta.hash);
    assert_eq!(after.meta.number, before.meta.number);
    assert_eq!(after.meta.event, before.meta.event);
    assert_eq!(after.meta.actor, before.meta.actor);
    assert_eq!(after.meta.created_at, before.meta.created_at);
    assert_eq!(after.meta.id, before.meta.id);
    assert_eq!(
        head(&*storage, id("lab.d"), "lab-en").await.version,
        version
    );
    let revision_2 = storage
        .revision(id("lab.d"), "lab-en", 2)
        .await
        .expect("read")
        .expect("revision 2");
    assert!(
        !revision_2.document.fields.contains_key("note"),
        "only that copy changed"
    );
}

#[laravel::test]
async fn ac_store_83_statistics_count_what_lab_base_holds() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let stats = storage.stats().await.expect("the statistics");

    assert_eq!(stats.leaves, 8);
    assert_eq!(stats.leaves_in_trash, 0);
    assert_eq!(stats.localizations, 12);
    assert_eq!(stats.placeholders, 10);
    assert_eq!(stats.drafts.count, 12);
    assert_eq!(stats.live.count, 9);
    assert_eq!(stats.scheduled.count, 0);
    assert_eq!(stats.revisions.count, 22);
    assert_eq!(stats.relation_rows, 20);
    assert_eq!(stats.search_docs, 22);
    let mut draft_bytes = 0;
    for (leaf, site, _) in lab::LOCALIZATIONS {
        let stored = storage
            .load(id(leaf), site, Variant::Draft)
            .await
            .expect("loaded")
            .expect("a working draft");
        draft_bytes += lab::canonical(&lab::envelope(&stored.document)).len();
    }
    assert_eq!(
        stats.drafts.bytes,
        u64::try_from(draft_bytes).expect("a size")
    );

    // What the AC does not name, checked against the tables.
    let backend = match app.db() {
        Db::Sqlite => Backend::Sqlite,
        Db::Postgres => Backend::Postgres,
    };
    assert_eq!(stats.backend, backend);
    let mut index_rows = 0;
    for table in [
        "oxleaf_index_text",
        "oxleaf_index_number",
        "oxleaf_index_datetime",
        "oxleaf_index_bool",
    ] {
        index_rows += app.database().count(table).await;
    }
    assert_eq!(stats.index_rows, index_rows);
    assert!(stats.live.bytes > 0 && stats.revisions.bytes > stats.drafts.bytes);
    assert_eq!(stats.scheduled.bytes, 0);
    assert!(stats.database_bytes.is_some_and(|bytes| bytes > 0));
}

#[laravel::test]
async fn ac_store_90_a_content_type_rename_marks_both_handles_stale() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let before = head(&*storage, id("lab.conf"), "lab-en").await;
    // This process finds `item` current and remembers it.
    assert_eq!(storage.count(&draft_items_where(rank_is(2))).await, Ok(1));

    let mut tx = storage.begin().await.expect("a transaction");
    let changed = tx.rename_content_type("datum", "item").await;
    tx.commit().await.expect("committed");

    assert_eq!(changed, Ok(1));
    let after = head(&*storage, id("lab.conf"), "lab-en").await;
    assert_eq!(after.content_type, "item");
    assert_eq!(after.version, before.version);
    assert_eq!(after.last_revision, before.last_revision);
    let status = storage.index_status().await.expect("the status");
    assert_eq!(status.stale_content_types, ["datum", "item"]);
    assert!(!status.site_layout_stale);
    // The process forgot that `item` was current.
    assert_eq!(
        storage.count(&draft_items_where(rank_is(2))).await,
        Err(StorageError::Query(QueryError::IndexStale {
            content_type: "item".to_owned()
        }))
    );

    let state_before = index_state_rows(&app).await;
    let mut tx = storage.begin().await.expect("a transaction");
    let refused = tx.rename_content_type("item", "nope").await;
    tx.commit().await.expect("committed");

    assert_eq!(
        refused,
        Err(StorageError::UnknownContentType {
            content_type: "nope".to_owned()
        })
    );
    assert_eq!(
        head(&*storage, id("lab.conf"), "lab-en").await.content_type,
        "item"
    );
    assert_eq!(
        head(&*storage, id("lab.a"), "lab-en").await.content_type,
        "item"
    );
    assert_eq!(
        index_state_rows(&app).await,
        state_before,
        "nothing changed"
    );
}

/// The rows of `oxleaf_index_state` without their times.
async fn index_state_rows(app: &TestApp) -> Vec<serde_json::Map<String, Value>> {
    app.database()
        .query(
            "SELECT scope, fingerprint FROM oxleaf_index_state ORDER BY scope",
            &[],
        )
        .await
}

#[laravel::test]
async fn a_scan_reaches_the_trash_and_checks_its_page_size() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.box"), lab::stamp())
        .await
        .expect("trashed");
    tx.commit().await.expect("committed");

    let (items, _) = scan_all(&*storage, "item", &[DocKind::Draft], 500).await;
    assert_eq!(items.len(), 5, "every working draft of the trashed items");
    let (folders, _) = scan_all(&*storage, "folder", &[DocKind::Live], 2).await;
    let names: Vec<&str> = folders.iter().map(|item| lab_name(item.leaf)).collect();
    assert_eq!(
        names,
        ["lab.root", "lab.root", "lab.root", "lab.box", "solo.root"]
    );
    let (none, pages) = scan_all(&*storage, "folder", &[], 5).await;
    assert!(none.is_empty());
    assert_eq!(pages, [0]);
    let (unknown, _) = scan_all(&*storage, "nope", &ALL_KINDS, 5).await;
    assert!(unknown.is_empty());

    for limit in [0, 501] {
        let spec = oxleaf::storage::ScanSpec {
            content_type: "item".to_owned(),
            kinds: ALL_KINDS.to_vec(),
            after: None,
            limit,
        };
        assert!(
            matches!(
                storage.scan(&spec).await,
                Err(StorageError::Query(QueryError::InvalidQuery { .. }))
            ),
            "limit {limit}"
        );
    }
}

#[laravel::test]
async fn rewriting_a_live_version_and_a_snapshot_keeps_versions_and_follows_the_hash() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    tx.snapshot_scheduled(id("lab.b"), "lab-en", lab::stamp())
        .await
        .expect("a snapshot");
    tx.commit().await.expect("committed");
    let before = head(&*storage, id("lab.b"), "lab-en").await;
    assert_eq!(before.status, Status::Scheduled);

    let (items, _) = scan_all(&*storage, "item", &[DocKind::Live, DocKind::Scheduled], 500).await;
    let copy = |kind: DocKind| {
        items
            .iter()
            .find(|item| item.leaf == id("lab.b") && item.kind == kind)
            .cloned()
            .expect("a copy of lab.b")
    };
    let (live, scheduled) = (copy(DocKind::Live), copy(DocKind::Scheduled));
    let mut retitled = live.document.clone();
    retitled
        .fields
        .insert("title".to_owned(), json!("Bravo live"));
    retitled.fields.insert("rank".to_owned(), json!(7));
    let mut rescheduled = scheduled.document.clone();
    rescheduled
        .fields
        .insert("title".to_owned(), json!("Bravo scheduled"));
    let mut tx = storage.begin().await.expect("a transaction");
    tx.rewrite(&live, retitled).await.expect("live rewritten");
    tx.rewrite(&scheduled, rescheduled)
        .await
        .expect("snapshot rewritten");
    let gone = oxleaf::storage::ScanItem {
        leaf: id("lab.c"),
        ..live.clone()
    };
    let missing = tx.rewrite(&gone, live.document.clone()).await;
    tx.commit().await.expect("committed");

    assert_eq!(
        missing,
        Err(StorageError::NotFound {
            leaf: Some(id("lab.c")),
            site: Some("lab-en".to_owned())
        }),
        "lab.c has no live version"
    );
    let after = head(&*storage, id("lab.b"), "lab-en").await;
    assert_eq!(after.version, before.version);
    assert_eq!(after.live_title.as_deref(), Some("Bravo live"));
    assert_eq!(after.title, "Bravo");
    assert_eq!(after.live_revision, before.live_revision);
    assert_eq!(after.status, Status::Scheduled);
    let published = QuerySpec {
        variant: Variant::Live,
        ..draft_items_where(rank_is(7))
    };
    assert_eq!(lab_found(&*storage, &published).await, ["lab.b"]);
    let live_hash = localization_column(&app, id("lab.b"), "lab-en", "live_hash").await;
    assert_eq!(
        document_column(&app, id("lab.b"), "lab-en", "live", "hash").await,
        live_hash
    );
    let scheduled_hash = localization_column(&app, id("lab.b"), "lab-en", "scheduled_hash").await;
    assert_eq!(
        document_column(&app, id("lab.b"), "lab-en", "scheduled", "hash").await,
        scheduled_hash
    );
    assert_ne!(scheduled_hash, live_hash);
    assert_ne!(
        scheduled_hash,
        localization_column(&app, id("lab.b"), "lab-en", "draft_hash").await,
        "the snapshot holds its own document"
    );
    let snapshot = storage
        .scan(&oxleaf::storage::ScanSpec {
            content_type: "item".to_owned(),
            kinds: vec![DocKind::Scheduled],
            after: None,
            limit: 500,
        })
        .await
        .expect("scanned");
    assert_eq!(
        snapshot.items[0].document.fields["title"],
        json!("Bravo scheduled")
    );
}

#[laravel::test]
async fn rewriting_a_working_draft_follows_the_title_and_the_status() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let (items, _) = scan_all(&*storage, "item", &[DocKind::Draft], 500).await;
    let item = items
        .into_iter()
        .find(|item| item.leaf == id("lab.a") && item.site == "lab-en")
        .expect("the working draft of lab.a");
    let mut document = item.document.clone();
    document
        .fields
        .insert("title".to_owned(), json!("Alpha migrated"));
    let mut tx = storage.begin().await.expect("a transaction");
    tx.rewrite(&item, document).await.expect("rewritten");
    tx.commit().await.expect("committed");

    let en = head(&*storage, id("lab.a"), "lab-en").await;
    assert_eq!(en.title, "Alpha migrated");
    assert_eq!(en.status, Status::Changed, "the live version differs now");
    let de = head(&*storage, id("lab.a"), "lab-de").await;
    assert_eq!(
        de.title, "Alpha migrated",
        "the placeholder follows the fallback"
    );
    assert_eq!(de.title_site, "lab-en");
    // The search document follows the working draft but keeps its time.
    let rows = app
        .database()
        .query(
            "SELECT title_key, updated_at FROM oxleaf_search_docs WHERE doc_key = $1",
            &[json!(format!("leaf:{}:lab-en", id("lab.a")))],
        )
        .await;
    assert_eq!(rows[0]["title_key"], json!("alpha migrated"));
    assert_eq!(rows[0]["updated_at"], json!("2026-12-01T12:00:00.000Z"));
}

#[laravel::test]
async fn ac_store_84_oxleaf_storage_stats_prints_the_statistics_as_one_json_object() {
    let app = TestApp::fixture(Fixture::Ux).await;

    let output = app
        .bin("starter")
        .args(&["oxleaf:storage:stats"])
        .run()
        .await;

    assert_eq!(output.exit_code, 0, "{output:?}");
    assert_eq!(output.stdout.lines().count(), 1, "{output:?}");
    let stats: Value = serde_json::from_str(output.stdout.trim_end()).expect("one JSON object");
    assert!(stats.is_object(), "{stats}");
    assert_eq!(stats["leaves_in_trash"], 1, "{stats}");
    assert_eq!(stats["scheduled"]["count"], 1, "{stats}");
    assert_eq!(stats["backend"], app.db().name(), "{stats}");
    assert!(
        stats["revisions"]["bytes"]
            .as_u64()
            .is_some_and(|bytes| bytes > 0),
        "{stats}"
    );
}

#[laravel::test]
async fn ac_store_94_a_callers_rollback_undoes_a_dispatch_its_audit_entry_and_its_event() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let ada = UserId::from_uuid(app.id("user.ada")).expect("never nil");
    let user_get = async || {
        app.as_user("ada")
            .read_json("user_get", json!({ "user": ada }))
            .await
            .expect("user_get")
    };
    let audit_total = async || {
        app.as_user("ada")
            .read_json("audit_list", json!({}))
            .await
            .expect("audit_list")["total"]
            .as_u64()
            .expect("a total")
    };
    let rename = oxleaf::auth::UpdateAccount {
        name: Some("Ada Lovelace".to_owned()),
        ..oxleaf::auth::UpdateAccount::default()
    };
    let before = user_get().await;

    let rolled_back = app
        .app()
        .scope(async || {
            laravel::db::transaction(async |_| {
                app.as_user("ada")
                    .dispatch(rename.clone())
                    .await
                    .expect("UpdateAccount");
                Err::<(), _>(laravel::Error::msg("the caller rolls back"))
            })
            .await
        })
        .await;

    let error = rolled_back.expect_err("db::transaction returns the closure's error");
    assert_eq!(error.to_string(), "the caller rolls back");
    let after = user_get().await;
    assert_eq!(after["name"], "Ada Admin");
    assert_eq!(after["version"], before["version"]);
    assert_eq!(audit_total().await, 10);
    assert!(app.events().is_empty(), "no event was emitted");
    assert!(app.write_log().is_empty(), "nothing was recorded");

    app.app()
        .scope(async || {
            laravel::db::transaction(async |_| {
                app.as_user("ada")
                    .dispatch(rename.clone())
                    .await
                    .expect("UpdateAccount");
                Ok(())
            })
            .await
        })
        .await
        .expect("the caller commits");

    assert_eq!(user_get().await["name"], "Ada Lovelace");
    assert_eq!(audit_total().await, 11);
    let events: Vec<&str> = app
        .events()
        .iter()
        .map(oxleaf::action::ContentEvent::name)
        .collect();
    assert_eq!(
        events,
        ["AccountUpdated"],
        "the event follows the caller's commit"
    );
    let log = app.write_log();
    assert_eq!(log.len(), 1);
    assert_eq!(
        serde_json::to_value(&log[0]).expect("serializes")["action"],
        "UpdateAccount"
    );
}

#[laravel::test]
async fn ac_store_96_placeholders_bind_by_their_number_on_both_databases() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");

    // Out of text order: on SQLite a `$n` would take the value of its first appearance.
    let inserted = framework_execute(
        &mut tx,
        "INSERT INTO oxleaf_index_state (scope, fingerprint, rebuilt_at) VALUES ($3, $1, $2)",
        &[
            json!("f"),
            json!("2026-12-01T12:00:05.250Z"),
            json!("probe"),
        ],
    )
    .await;
    tx.commit().await.expect("committed");

    assert_eq!(inserted, 1);
    let rows = app
        .database()
        .query(
            "SELECT scope, fingerprint, rebuilt_at FROM oxleaf_index_state WHERE scope = $1",
            &[json!("probe")],
        )
        .await;
    assert_eq!(
        rows,
        [json!({
            "scope": "probe",
            "fingerprint": "f",
            "rebuilt_at": "2026-12-01T12:00:05.250Z",
        })
        .as_object()
        .expect("an object")
        .clone()]
    );
}

#[laravel::test]
async fn ac_store_56_a_purge_removes_every_row_of_the_leaf() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let old_promo = LeafId::from_uuid(app.id("leaf.oldPromo")).expect("never nil");

    let mut tx = storage.begin().await.expect("a transaction");
    let purged = tx.purge(old_promo).await.expect("purged");
    tx.commit().await.expect("committed");

    assert_eq!(purged, [old_promo]);
    assert!(
        storage
            .head(old_promo, "demo-en")
            .await
            .expect("head")
            .is_none()
    );
    for (table, column) in [
        ("oxleaf_leaves", "id"),
        ("oxleaf_localizations", "leaf_id"),
        ("oxleaf_documents", "leaf_id"),
        ("oxleaf_revisions", "leaf_id"),
        ("oxleaf_index_text", "leaf_id"),
        ("oxleaf_index_number", "leaf_id"),
        ("oxleaf_index_datetime", "leaf_id"),
        ("oxleaf_index_bool", "leaf_id"),
        ("oxleaf_search_docs", "leaf_id"),
        ("oxleaf_relations", "source_leaf_id"),
    ] {
        let rows = app
            .database()
            .query(
                &format!("SELECT {column} FROM {table} WHERE {column} = $1"),
                &[json!(old_promo)],
            )
            .await;
        assert!(rows.is_empty(), "{table}: {rows:?}");
    }
}

#[laravel::test]
async fn ac_store_59_a_draft_write_on_a_leaf_in_the_trash_is_refused() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let old_promo = LeafId::from_uuid(app.id("leaf.oldPromo")).expect("never nil");
    let stored = storage
        .load(old_promo, "demo-en", Variant::Draft)
        .await
        .expect("a load");
    let document = match stored {
        Some(stored) => stored.document,
        None => document("old-promo", json!({ "title": "Old promo" })),
    };

    let mut tx = storage.begin().await.expect("a transaction");
    let error = tx
        .write_draft(old_promo, "demo-en", eddie_writes(document, None))
        .await
        .expect_err("in the trash");

    assert!(
        matches!(error, StorageError::Trashed { leaf, item } if leaf == old_promo && item == old_promo),
        "{error:?}"
    );
}

#[laravel::test]
async fn ac_store_97_lock_drafts_holds_a_concurrent_draft_write_until_the_commit() {
    let app = TestApp::fixture(Fixture::Ux).await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let original = draft_of(&*storage, about, "demo-nl").await;
    let v = version_of(&*storage, about, "demo-nl").await;
    warm_pool(&app, 2).await;

    let mut tx = storage.begin().await.expect("a transaction");
    tx.lock_drafts(about).await.expect("the lock");
    let writer = {
        let storage = Arc::clone(&storage);
        let write = eddie_writes(titled(&original, "Waited"), None);
        tokio::spawn(async move {
            let mut tx = storage.begin().await.expect("a transaction");
            let written = tx.write_draft(about, "demo-nl", write).await;
            tx.commit().await.expect("committed");
            written
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let waited = !writer.is_finished();
    tx.commit().await.expect("committed");
    let written = writer.await.expect("the task ran");

    assert!(waited, "the second write finished while the lock was held");
    assert_eq!(written, Ok(plus(v, 1)));

    let mut tx = storage.begin().await.expect("a transaction");
    let unknown = tx.lock_drafts(LeafId::new()).await;
    tx.rollback().await.expect("rolled back");
    assert!(
        matches!(unknown, Err(StorageError::NotFound { .. })),
        "{unknown:?}"
    );
}

#[laravel::test]
async fn ac_store_98_path_batches_have_point_read_visibility_and_see_transaction_writes() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let paths = ["/box/alpha", "/box/charlie", "/box/alpha", "/missing"];
    let before = storage.statements_executed();
    assert!(
        storage
            .resolve_paths("lab-en", &[], Variant::Live)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(storage.statements_executed(), before);
    let live = storage
        .resolve_paths("lab-en", &paths, Variant::Live)
        .await
        .unwrap();
    assert_eq!(storage.statements_executed() - before, 1);
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].summary.id, id("lab.a"));
    let drafts = storage
        .resolve_paths("lab-en", &paths, Variant::Draft)
        .await
        .unwrap();
    assert_eq!(drafts.len(), 2);
    assert!(drafts.iter().all(|leaf| leaf.variant == Variant::Draft));
    let mut tx = storage.begin().await.unwrap();
    tx.publish(id("lab.c"), "lab-en", PublishFrom::Draft, lab::stamp())
        .await
        .unwrap();
    let published = tx
        .resolve_paths("lab-en", &paths, Variant::Live)
        .await
        .unwrap();
    assert_eq!(published.len(), 2);
    tx.trash(id("lab.a"), lab::stamp()).await.unwrap();
    let remaining = tx
        .resolve_paths("lab-en", &paths, Variant::Live)
        .await
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].summary.id, id("lab.c"));
    tx.rollback().await.unwrap();
}
