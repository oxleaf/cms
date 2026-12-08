//! DBPAR: Postgres and SQLite behave the same.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases with the same expected
//! values. AC-DBPAR-01 is a static check (`tests/harness/checks/storage.checks.ts`).

use std::sync::Arc;

use laravel::time::Timestamp;
use oxleaf::id::LeafId;
use oxleaf::query::{Filter, Load, OrderBy, OrderKey, QuerySpec, ReadScope};
use oxleaf::search::{LeafSearch, MatchTier};
use oxleaf::storage::{
    DocStats, DraftWrite, IndexValue, LeafSummary, LocalizationState, NewLeaf, NewLocalization,
    ParentRef, RebuildOptions, RefTarget, RevisionMeta, StampActor, StampNames, StampSource,
    StorageError, StorageRead, StorageStats, UsageList, UsageQuery, UsageTarget, Variant, rebuild,
};
use oxleaf::testing::{Db, Fixture, TestApp, fixture_id};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::schemas::lab::{self, document, id};

/// The columns of every content table except `oxleaf_search` (whose full-text columns differ per
/// database by design), each with whether it may be `NULL`.
const COLUMNS: &[(&str, &[(&str, bool)])] = &[
    (
        "oxleaf_trees",
        &[("site_group", false), ("tree_version", false)],
    ),
    (
        "oxleaf_leaves",
        &[
            ("id", false),
            ("seq", false),
            ("site_group", false),
            ("area", false),
            ("content_type", false),
            ("parent_id", true),
            ("position", false),
            ("lineage", false),
            ("depth", false),
            ("trashed_in", true),
            ("created_at", false),
            ("updated_at", false),
        ],
    ),
    (
        "oxleaf_localizations",
        &[
            ("leaf_id", false),
            ("site", false),
            ("site_group", false),
            ("content_type", false),
            ("state", false),
            ("reachable", false),
            ("trashed", false),
            ("slug", true),
            ("path", true),
            ("status", false),
            ("version", false),
            ("title", false),
            ("title_key", false),
            ("title_site", false),
            ("live_title", true),
            ("live_title_key", true),
            ("draft_hash", true),
            ("live_hash", true),
            ("scheduled_hash", true),
            ("draft_derived", true),
            ("live_derived", true),
            ("draft_updated_at", true),
            ("draft_actor_kind", true),
            ("draft_actor_id", true),
            ("draft_actor_user_id", true),
            ("draft_actor_name", true),
            ("draft_actor_token_name", true),
            ("published_at", true),
            ("last_revision", false),
            ("created_at", true),
        ],
    ),
    (
        "oxleaf_documents",
        &[
            ("leaf_id", false),
            ("site", false),
            ("variant", false),
            ("body", false),
            ("hash", false),
            ("bytes", false),
            ("written_at", false),
            ("revision", true),
        ],
    ),
    (
        "oxleaf_revisions",
        &[
            ("id", false),
            ("leaf_id", false),
            ("site", false),
            ("number", false),
            ("event", false),
            ("actor_kind", false),
            ("actor_id", true),
            ("source", false),
            ("created_at", false),
            ("body", false),
            ("hash", false),
            ("bytes", false),
            ("title", false),
            ("details", true),
            ("autosave_run", true),
            ("actor_user_id", true),
            ("actor_name", true),
            ("actor_token_name", true),
        ],
    ),
    ("oxleaf_index_text", INDEX_TEXT),
    ("oxleaf_index_number", INDEX),
    ("oxleaf_index_datetime", INDEX),
    ("oxleaf_index_bool", INDEX),
    (
        "oxleaf_relations",
        &[
            ("source_leaf_id", false),
            ("site", false),
            ("variant", false),
            ("ord", false),
            ("field_key", true),
            ("field_path", false),
            ("target_kind", false),
            ("target_id", false),
        ],
    ),
    (
        "oxleaf_search_docs",
        &[
            ("id", false),
            ("doc_key", false),
            ("kind", false),
            ("leaf_id", true),
            ("site", true),
            ("asset_id", true),
            ("title_key", false),
            ("updated_at", false),
        ],
    ),
    (
        "oxleaf_index_state",
        &[
            ("scope", false),
            ("fingerprint", false),
            ("rebuilt_at", false),
        ],
    ),
];

const INDEX: &[(&str, bool)] = &[
    ("leaf_id", false),
    ("site", false),
    ("variant", false),
    ("field", false),
    ("ord", false),
    ("content_type", false),
    ("value", false),
];

const INDEX_TEXT: &[(&str, bool)] = &[
    ("leaf_id", false),
    ("site", false),
    ("variant", false),
    ("field", false),
    ("ord", false),
    ("content_type", false),
    ("value", false),
    ("sort_key", false),
];

/// The columns of a table with whether each may be `NULL`, sorted by name.
async fn columns(app: &TestApp, table: &str) -> Vec<(String, bool)> {
    let sql = match app.db() {
        Db::Sqlite => r#"SELECT name, "notnull" AS required FROM pragma_table_info($1)"#,
        Db::Postgres => {
            "SELECT column_name::text AS name, (is_nullable = 'NO') AS required \
             FROM information_schema.columns \
             WHERE table_schema = current_schema() AND table_name::text = $1"
        }
    };
    let mut columns: Vec<(String, bool)> = app
        .database()
        .query(sql, &[json!(table)])
        .await
        .into_iter()
        .map(|row| {
            let name = row["name"].as_str().expect("a column name").to_owned();
            let required = match &row["required"] {
                Value::Bool(required) => *required,
                Value::Number(number) => number.as_i64() == Some(1),
                other => panic!("{table}.{name}: unexpected not-null flag {other}"),
            };
            (name, !required)
        })
        .collect();
    columns.sort();
    columns
}

#[laravel::test]
async fn the_content_tables_have_the_columns_of_section_3_on_both_databases() {
    let app = TestApp::builder().configure(lab::configure).build().await;

    for (table, expected) in COLUMNS {
        let mut expected: Vec<(String, bool)> = expected
            .iter()
            .map(|(name, nullable)| ((*name).to_owned(), *nullable))
            .collect();
        expected.sort();

        assert_eq!(columns(&app, table).await, expected, "{table}");
    }
}

/// In one `Tx`: a new leaf of content type `item` under `lab.box` at `index`, localized on `lab-en`
/// with `slug`; committed when both succeed, rolled back otherwise. Returns the leaf.
async fn create_item_under_box(
    storage: Arc<dyn oxleaf::storage::Storage>,
    index: Option<u32>,
    slug: String,
) -> Result<LeafId, StorageError> {
    let mut tx = storage.begin().await.expect("a transaction");
    let x = LeafId::new();
    let created = async {
        tx.create_leaf(NewLeaf {
            id: x,
            site_group: "lab".to_owned(),
            content_type: "item".to_owned(),
            parent: ParentRef::Leaf(id("lab.box")),
            index,
            stamp: lab::stamp(),
        })
        .await?;
        tx.create_localization(
            x,
            "lab-en",
            NewLocalization {
                document: document(&slug, json!({ "title": slug })),
                stamp: lab::stamp(),
            },
        )
        .await
    }
    .await;
    match created {
        Ok(_) => {
            tx.commit().await?;
            Ok(x)
        }
        Err(error) => {
            tx.rollback().await.expect("rolled back");
            Err(error)
        }
    }
}

/// Starts `count` tasks at the same moment, each running [`create_item_under_box`] with the
/// index and slug `task` gives for its number, and returns their results in task order.
async fn race(
    app: &TestApp,
    count: usize,
    task: impl Fn(usize) -> (Option<u32>, String),
) -> Vec<Result<LeafId, StorageError>> {
    crate::store::warm_pool(app, count).await;
    let start = Arc::new(tokio::sync::Barrier::new(count));
    let handles: Vec<_> = (0..count)
        .map(|n| {
            let (storage, start) = (app.storage(), Arc::clone(&start));
            let (index, slug) = task(n);
            tokio::spawn(async move {
                start.wait().await;
                create_item_under_box(storage, index, slug).await
            })
        })
        .collect();
    let mut results = Vec::with_capacity(count);
    for handle in handles {
        results.push(handle.await.expect("the task ran"));
    }
    results
}

#[laravel::test]
async fn ac_dbpar_07_two_creates_of_one_path_end_as_one_leaf_and_path_taken() {
    let app = lab::base_app().await;

    let results = race(&app, 2, |_| (None, "race".to_owned())).await;

    let created: Vec<LeafId> = results
        .iter()
        .filter_map(|result| result.clone().ok())
        .collect();
    let taken: Vec<&StorageError> = results
        .iter()
        .filter_map(|result| result.as_ref().err())
        .collect();
    assert_eq!(created.len(), 1, "{results:?}");
    assert_eq!(
        taken,
        [&StorageError::PathTaken {
            site: "lab-en".to_owned(),
            path: "/box/race".to_owned(),
            by: created[0],
        }],
        "{results:?}"
    );
    let holders = app
        .database()
        .query(
            "SELECT leaf_id FROM oxleaf_localizations WHERE site = $1 AND path = $2",
            &[json!("lab-en"), json!("/box/race")],
        )
        .await;
    assert_eq!(
        holders,
        [json!({ "leaf_id": created[0] })
            .as_object()
            .cloned()
            .expect("an object")]
    );
    // The refused task rolled back its leaf: lab.box has its four children and the new one.
    assert_eq!(app.database().count("oxleaf_leaves").await, 9);
}

#[laravel::test]
async fn ac_dbpar_08_eight_concurrent_creates_keep_the_positions_dense() {
    let app = lab::base_app().await;

    let results = race(&app, 8, |n| (Some(0), format!("race-{n}"))).await;

    assert!(results.iter().all(Result::is_ok), "{results:?}");
    let mut positions: Vec<i64> = app
        .database()
        .query(
            "SELECT position FROM oxleaf_leaves WHERE parent_id = $1",
            &[json!(id("lab.box"))],
        )
        .await
        .iter()
        .map(|row| row["position"].as_i64().expect("a position"))
        .collect();
    positions.sort_unstable();
    assert_eq!(positions, (0..12).collect::<Vec<i64>>());
    // The positions read through storage agree: every child of lab.box on lab-en, once each.
    let storage = app.storage();
    let mut children = vec![id("lab.a"), id("lab.b"), id("lab.c"), id("lab.d")];
    children.extend(results.into_iter().map(|result| result.expect("created")));
    let mut seen = Vec::new();
    for child in children {
        let head = storage
            .head(child, "lab-en")
            .await
            .expect("head")
            .expect("a row on lab-en");
        seen.push(head.position);
    }
    seen.sort_unstable();
    assert_eq!(seen, (0..12).collect::<Vec<u32>>());
}

#[laravel::test]
async fn a_structural_write_waits_for_the_tree_row_and_then_sees_the_committed_tree() {
    let app = lab::base_app().await;
    if app.db() != Db::Postgres {
        // On SQLite a second transaction does not even begin while the first is open.
        return;
    }
    let storage = app.storage();
    let mut first = storage.begin().await.expect("a transaction");
    let x = LeafId::new();
    first
        .create_leaf(NewLeaf {
            id: x,
            site_group: "lab".to_owned(),
            content_type: "item".to_owned(),
            parent: ParentRef::Leaf(id("lab.box")),
            index: None,
            stamp: lab::stamp(),
        })
        .await
        .expect("x created");
    first
        .create_localization(
            x,
            "lab-en",
            NewLocalization {
                document: document("race", json!({ "title": "Race" })),
                stamp: lab::stamp(),
            },
        )
        .await
        .expect("x localized");

    // A second structural write in the same tree takes the tree's row first: it waits for the first
    // transaction and then checks against the committed tree.
    let second = tokio::spawn(create_item_under_box(
        app.storage(),
        None,
        "race".to_owned(),
    ));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let waiting = !second.is_finished();
    first.commit().await.expect("committed");
    let result = second.await.expect("the task ran");

    assert!(
        waiting,
        "the second structural write did not wait for the tree row"
    );
    assert_eq!(
        result,
        Err(StorageError::PathTaken {
            site: "lab-en".to_owned(),
            path: "/box/race".to_owned(),
            by: x,
        })
    );
    assert_eq!(app.database().count("oxleaf_leaves").await, 9);
}

/// The data form of the working-draft query on `Item` for `lab-en`.
fn draft_items() -> QuerySpec {
    QuerySpec {
        site: Some("lab-en".to_owned()),
        variant: Variant::Draft,
        include_absent: false,
        content_types: Some(vec!["item".to_owned()]),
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

/// The `Lab/base` names of what a query finds, in order.
async fn names(read: &dyn StorageRead, spec: &QuerySpec) -> Vec<&'static str> {
    let found = read
        .find(spec)
        .await
        .unwrap_or_else(|error| panic!("{spec:?}: {error}"));
    found
        .summaries
        .iter()
        .map(|summary| {
            lab::LEAVES
                .into_iter()
                .find(|name| id(name) == summary.id)
                .unwrap_or("?")
        })
        .collect()
}

/// Writes the working drafts of `Lab/base` leaves on `lab-en`, each its stored working draft with
/// one field set, in one committed transaction.
async fn set_field(app: &TestApp, field: &str, values: &[(&str, Value)]) {
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    for (leaf, value) in values {
        let mut document = tx
            .load(id(leaf), "lab-en", Variant::Draft)
            .await
            .expect("loaded")
            .expect("a working draft")
            .document;
        document.fields.insert(field.to_owned(), value.clone());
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
}

fn by_code(descending: bool) -> QuerySpec {
    QuerySpec {
        order: vec![OrderKey {
            by: OrderBy::Key("code".to_owned()),
            descending,
        }],
        ..draft_items()
    }
}

#[laravel::test]
async fn ac_dbpar_04_text_orders_by_its_sort_key_then_by_the_exact_value() {
    let app = lab::base_app().await;
    set_field(
        &app,
        "code",
        &[
            ("lab.a", json!("Zeta")),
            ("lab.b", json!("éclair")),
            ("lab.c", json!("10")),
            ("lab.d", json!("Eclair")),
        ],
    )
    .await;
    let storage = app.storage();

    let ascending = names(&*storage, &by_code(false)).await;
    let descending = names(&*storage, &by_code(true)).await;

    assert_eq!(ascending, ["lab.c", "lab.d", "lab.b", "lab.a"]);
    assert_eq!(descending, ["lab.a", "lab.b", "lab.d", "lab.c"]);
}

#[laravel::test]
async fn ac_dbpar_05_times_compare_at_millisecond_precision() {
    let app = lab::base_app().await;
    set_field(
        &app,
        "seen_at",
        &[
            ("lab.b", json!("2026-11-05T10:00:00.123456Z")),
            ("lab.c", json!("2026-11-05T10:00:00.1239Z")),
        ],
    )
    .await;
    let storage = app.storage();
    let at: laravel::time::Timestamp = "2026-11-05T10:00:00.123Z".parse().expect("a time");

    let spec = QuerySpec {
        filters: vec![Filter::Eq("seen_at".to_owned(), IndexValue::DateTime(at))],
        ..draft_items()
    };

    assert_eq!(names(&*storage, &spec).await, ["lab.b", "lab.c"]);
    // A finer filter value is truncated the same way before it is bound.
    let finer: laravel::time::Timestamp = "2026-11-05T10:00:00.123999Z".parse().expect("a time");
    let spec = QuerySpec {
        filters: vec![Filter::Eq(
            "seen_at".to_owned(),
            IndexValue::DateTime(finer),
        )],
        ..draft_items()
    };
    assert_eq!(names(&*storage, &spec).await, ["lab.b", "lab.c"]);
}

#[laravel::test]
async fn ac_dbpar_06_numbers_compare_as_f64() {
    let app = lab::base_app().await;
    set_field(
        &app,
        "rank",
        &[
            ("lab.c", json!(0.1 + 0.2)),
            (
                "lab.b",
                serde_json::from_str::<Value>("9007199254740993").expect("a number"),
            ),
        ],
    )
    .await;
    let storage = app.storage();
    let rank = |value: f64| QuerySpec {
        filters: vec![Filter::Eq("rank".to_owned(), IndexValue::Number(value))],
        ..draft_items()
    };

    assert_eq!(names(&*storage, &rank(0.1 + 0.2)).await, ["lab.c"]);
    assert!(names(&*storage, &rank(0.3)).await.is_empty());
    assert_eq!(
        names(&*storage, &rank(9_007_199_254_740_992.0)).await,
        ["lab.b"]
    );
}

/// The committed parity dump that both databases reproduce byte for byte.
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/storage_parity.json"
);

/// The sites of `Lab`, in registry order.
const LAB_SITES: [&str; 4] = ["lab-en", "lab-nl", "lab-de", "solo-en"];

/// The name of a `Lab/base` leaf or asset; the dump holds no identifier.
fn lab_ref(uuid: uuid::Uuid) -> &'static str {
    lab::LEAVES
        .into_iter()
        .chain(["lab.asset1", "lab.asset2"])
        .find(|name| fixture_id(name) == uuid)
        .unwrap_or_else(|| panic!("{uuid} is no name of Lab/base"))
}

fn leaf_ref(leaf: LeafId) -> &'static str {
    lab_ref(leaf.as_uuid())
}

fn time_json(at: Timestamp) -> Value {
    json!(format!("{at:.3}"))
}

fn actor_json(actor: StampActor) -> Value {
    match actor {
        StampActor::System => json!({ "kind": "system" }),
        StampActor::User(user) => json!({ "kind": "user", "id": user.to_string() }),
        StampActor::Token(token) => json!({ "kind": "token", "id": token.to_string() }),
    }
}

fn names_json(names: &StampNames) -> Value {
    json!({
        "user": names.user.map(|user| user.to_string()),
        "name": names.name,
        "token_name": names.token_name,
    })
}

fn source_json(source: StampSource) -> Value {
    json!(match source {
        StampSource::Admin => "admin",
        StampSource::Cli => "cli",
        StampSource::Mcp => "mcp",
        StampSource::Scheduler => "scheduler",
        StampSource::Extension => "extension",
    })
}

fn index_value_json(value: &IndexValue) -> Value {
    match value {
        IndexValue::Text(text) => json!({ "text": text }),
        IndexValue::Number(number) => json!({ "number": number }),
        IndexValue::Bool(flag) => json!({ "bool": flag }),
        IndexValue::DateTime(at) => json!({ "datetime": time_json(*at) }),
        IndexValue::Leaf(leaf) => json!({ "leaf": leaf_ref(*leaf) }),
        IndexValue::Asset(asset) => json!({ "asset": lab_ref(asset.as_uuid()) }),
    }
}

fn target_json(target: RefTarget) -> Value {
    match target {
        RefTarget::Leaf(leaf) => json!({ "leaf": leaf_ref(leaf) }),
        RefTarget::Asset(asset) => json!({ "asset": lab_ref(asset.as_uuid()) }),
    }
}

/// Every member of a summary, identifiers as names.
fn summary_json(summary: &LeafSummary) -> Value {
    let values: serde_json::Map<String, Value> = summary
        .values
        .iter()
        .map(|(key, values)| {
            (
                key.clone(),
                Value::Array(values.iter().map(index_value_json).collect()),
            )
        })
        .collect();
    json!({
        "id": leaf_ref(summary.id),
        "site": summary.site,
        "site_group": summary.site_group,
        "content_type": summary.content_type,
        "parent": match summary.parent {
            ParentRef::SiteRoot => Value::Null,
            ParentRef::DataRoot => json!("_data"),
            ParentRef::Leaf(parent) => json!(leaf_ref(parent)),
        },
        "position": summary.position,
        "depth": summary.depth,
        "state": match summary.state {
            LocalizationState::Absent => "absent",
            LocalizationState::Enabled => "enabled",
            LocalizationState::Disabled => "disabled",
        },
        "reachable": summary.reachable,
        "status": summary.status.as_str(),
        "slug": summary.slug,
        "path": summary.path,
        "title": summary.title,
        "title_site": summary.title_site,
        "live_title": summary.live_title,
        "version": summary.version.map(|version| version.get()),
        "has_live": summary.has_live,
        "has_scheduled": summary.has_scheduled,
        "draft_updated_at": summary.draft_updated_at.map(time_json),
        "draft_actor": summary.draft_actor.map(actor_json),
        "draft_actor_names": names_json(&summary.draft_actor_names),
        "draft_revision": summary.draft_revision,
        "live_revision": summary.live_revision,
        "scheduled_revision": summary.scheduled_revision,
        "published_at": summary.published_at.map(time_json),
        "last_revision": summary.last_revision,
        "trashed_in": summary.trashed_in.map(leaf_ref),
        "child_count": summary.child_count,
        "values": values,
    })
}

fn usages_json(list: &UsageList) -> Value {
    let items: Vec<Value> = list
        .items
        .iter()
        .map(|usage| {
            let paths: Vec<Value> = usage
                .paths
                .iter()
                .map(|path| {
                    json!({
                        "field_path": path.field_path,
                        "target": target_json(path.target),
                        "in_draft": path.in_draft,
                        "in_live": path.in_live,
                    })
                })
                .collect();
            json!({ "source": summary_json(&usage.source), "paths": paths })
        })
        .collect();
    json!({ "total": list.total, "items": items })
}

/// A revision's metadata without its `id`.
fn revision_json(meta: &RevisionMeta) -> Value {
    json!({
        "number": meta.number,
        "event": meta.event,
        "actor": actor_json(meta.actor),
        "actor_names": names_json(&meta.actor_names),
        "source": source_json(meta.source),
        "autosave_run": meta.autosave_run.map(|run| run.to_string()),
        "created_at": time_json(meta.created_at),
        "title": meta.title,
        "hash": meta.hash,
        "bytes": meta.bytes,
        "details": meta.details,
    })
}

fn doc_stats_json(stats: DocStats) -> Value {
    json!({ "count": stats.count, "bytes": stats.bytes })
}

/// `StorageStats` without `backend` and `database_bytes`, the members that may differ.
fn stats_json(stats: &StorageStats) -> Value {
    json!({
        "leaves": stats.leaves,
        "leaves_in_trash": stats.leaves_in_trash,
        "localizations": stats.localizations,
        "placeholders": stats.placeholders,
        "drafts": doc_stats_json(stats.drafts),
        "live": doc_stats_json(stats.live),
        "scheduled": doc_stats_json(stats.scheduled),
        "revisions": doc_stats_json(stats.revisions),
        "relation_rows": stats.relation_rows,
        "index_rows": stats.index_rows,
        "search_docs": stats.search_docs,
    })
}

fn tier_json(tier: MatchTier) -> Value {
    json!(match tier {
        MatchTier::Exact => "exact",
        MatchTier::Prefix => "prefix",
        MatchTier::Title => "title",
        MatchTier::Text => "text",
    })
}

fn ordered(key: &str) -> OrderKey {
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

fn leaves_in(values: &[&str]) -> Vec<LeafId> {
    values.iter().map(|name| id(name)).collect()
}

/// The queries of AC-QUERY-08 to AC-QUERY-15, AC-QUERY-19 and AC-QUERY-20 in their data form,
/// with the results those ACs state.
fn filter_queries() -> Vec<(&'static str, QuerySpec, Vec<&'static str>)> {
    let published = QuerySpec {
        variant: Variant::Live,
        ..draft_items()
    };
    let draft = draft_items();
    let with = |base: &QuerySpec, filter: Filter| QuerySpec {
        filters: vec![filter],
        ..base.clone()
    };
    let by = |base: &QuerySpec, key: &str| QuerySpec {
        order: vec![ordered(key)],
        ..base.clone()
    };
    let text = |value: &str| IndexValue::Text(value.to_owned());
    let number = IndexValue::Number;
    let rel = |field: &str, target: &str| Filter::Rel {
        field: Some(field.to_owned()),
        targets: leaves_in(&[target]),
    };
    vec![
        (
            "08 published order_by(rank)",
            by(&published, "rank"),
            vec!["lab.b", "lab.d", "lab.a"],
        ),
        (
            "08 working_draft order_by(rank)",
            by(&draft, "rank"),
            vec!["lab.b", "lab.c", "lab.a", "lab.d"],
        ),
        (
            "09 working_draft order_by(seen_at)",
            by(&draft, "seen_at"),
            vec!["lab.b", "lab.d", "lab.a", "lab.c"],
        ),
        (
            "09 working_draft order_by(-seen_at)",
            by(&draft, "-seen_at"),
            vec!["lab.a", "lab.d", "lab.b", "lab.c"],
        ),
        (
            "10 working_draft where_gt(rank, 2)",
            with(&draft, Filter::Gt("rank".to_owned(), number(2.0))),
            vec!["lab.a", "lab.d"],
        ),
        (
            "10 working_draft where_between(rank, 2, 3)",
            with(
                &draft,
                Filter::Between("rank".to_owned(), number(2.0), number(3.0)),
            ),
            vec!["lab.a", "lab.c"],
        ),
        (
            "10 published where_gt(rank, 2)",
            with(&published, Filter::Gt("rank".to_owned(), number(2.0))),
            vec!["lab.a"],
        ),
        (
            "11 working_draft where_eq(flag, false)",
            with(
                &draft,
                Filter::Eq("flag".to_owned(), IndexValue::Bool(false)),
            ),
            vec!["lab.b", "lab.c", "lab.d"],
        ),
        (
            "11 working_draft where_eq(flag, true)",
            with(
                &draft,
                Filter::Eq("flag".to_owned(), IndexValue::Bool(true)),
            ),
            vec!["lab.a"],
        ),
        (
            "12 working_draft where_eq(kind, a)",
            with(&draft, Filter::Eq("kind".to_owned(), text("a"))),
            vec!["lab.a", "lab.d"],
        ),
        (
            "12 working_draft where_in(kind, [b, c])",
            with(
                &draft,
                Filter::In("kind".to_owned(), vec![text("b"), text("c")]),
            ),
            vec!["lab.b"],
        ),
        (
            "12 working_draft where_eq(tags, y)",
            with(&draft, Filter::Eq("tags".to_owned(), text("y"))),
            vec!["lab.a"],
        ),
        (
            "12 working_draft where_in(tags, [z, y])",
            with(
                &draft,
                Filter::In("tags".to_owned(), vec![text("z"), text("y")]),
            ),
            vec!["lab.a", "lab.b"],
        ),
        (
            "13 working_draft where_eq(code, c-3)",
            with(&draft, Filter::Eq("code".to_owned(), text("c-3"))),
            vec!["lab.c"],
        ),
        (
            "13 working_draft where_eq(code, C-3)",
            with(&draft, Filter::Eq("code".to_owned(), text("C-3"))),
            vec![],
        ),
        (
            "13 working_draft order_by(code)",
            by(&draft, "code"),
            vec!["lab.a", "lab.b", "lab.c", "lab.d"],
        ),
        (
            "14 working_draft where_eq(meta.score, 10)",
            with(&draft, Filter::Eq("meta.score".to_owned(), number(10.0))),
            vec!["lab.a"],
        ),
        (
            "14 working_draft order_by(-meta.score)",
            by(&draft, "-meta.score"),
            vec!["lab.b", "lab.a", "lab.c", "lab.d"],
        ),
        (
            "15 working_draft where_null(seen_at)",
            with(&draft, Filter::Null("seen_at".to_owned())),
            vec!["lab.c"],
        ),
        (
            "15 working_draft where_not_null(seen_at)",
            with(&draft, Filter::NotNull("seen_at".to_owned())),
            vec!["lab.a", "lab.b", "lab.d"],
        ),
        (
            "19 published where_rel(owner, lab.a)",
            with(&published, rel("owner", "lab.a")),
            vec!["lab.d"],
        ),
        (
            "19 working_draft where_rel(owner, lab.a)",
            with(&draft, rel("owner", "lab.a")),
            vec![],
        ),
        (
            "19 working_draft where_rel(friends, lab.c)",
            with(&draft, rel("friends", "lab.c")),
            vec!["lab.a"],
        ),
        (
            "19 working_draft where_rel(more, lab.c)",
            with(&draft, rel("more", "lab.c")),
            vec!["lab.a"],
        ),
        (
            "19 working_draft where_asset(picture, lab.asset1)",
            with(
                &draft,
                Filter::Asset {
                    field: Some("picture".to_owned()),
                    asset: lab::asset("lab.asset1"),
                },
            ),
            vec!["lab.a"],
        ),
        (
            "20 working_draft references_leaf(lab.d)",
            with(
                &draft,
                Filter::Rel {
                    field: None,
                    targets: leaves_in(&["lab.d"]),
                },
            ),
            vec!["lab.a"],
        ),
        (
            "20 working_draft references_asset(lab.asset2)",
            with(
                &draft,
                Filter::Asset {
                    field: None,
                    asset: lab::asset("lab.asset2"),
                },
            ),
            vec!["lab.a"],
        ),
        (
            "20 working_draft where_rel(owner, lab.d)",
            with(&draft, rel("owner", "lab.d")),
            vec![],
        ),
    ]
}

/// The order keys of the `orders` member.
const ORDER_KEYS: [&str; 10] = [
    "code",
    "rank",
    "flag",
    "seen_at",
    "kind",
    "meta.score",
    "owner",
    "title",
    "path",
    "position",
];

/// The queries of the `search` member.
const SEARCHES: [&str; 11] = [
    "a",
    "al",
    "alpha",
    "b 2",
    "echo",
    "two ec",
    "quick brown",
    "config",
    "v1",
    "wur",
    "box",
];

/// The parity dump on an app holding `Lab/base`, as a JSON value.
async fn parity_dump(app: &TestApp) -> Value {
    let storage = app.storage();
    let read: &dyn StorageRead = &*storage;

    let mut summaries = serde_json::Map::new();
    for site in LAB_SITES {
        let spec = QuerySpec {
            site: Some(site.to_owned()),
            include_absent: true,
            content_types: None,
            order: vec![ordered("title")],
            ..draft_items()
        };
        let found = read
            .find(&spec)
            .await
            .unwrap_or_else(|error| panic!("summaries of {site}: {error}"));
        let list: Vec<Value> = found.summaries.iter().map(summary_json).collect();
        summaries.insert(site.to_owned(), Value::Array(list));
    }

    let mut orders = serde_json::Map::new();
    for (label, variant) in [
        ("published", Variant::Live),
        ("working_draft", Variant::Draft),
    ] {
        let mut keys = serde_json::Map::new();
        for key in ORDER_KEYS {
            for key in [key.to_owned(), format!("-{key}")] {
                let spec = QuerySpec {
                    variant,
                    order: vec![ordered(&key)],
                    ..draft_items()
                };
                keys.insert(key, json!(names(read, &spec).await));
            }
        }
        orders.insert(label.to_owned(), Value::Object(keys));
    }

    let mut filters = serde_json::Map::new();
    for (label, spec, _) in filter_queries() {
        filters.insert(label.to_owned(), json!(names(read, &spec).await));
    }

    let mut usages = serde_json::Map::new();
    let targets = lab::LEAVES
        .into_iter()
        .map(|name| (name, UsageTarget::LeafSubtree(id(name))))
        .chain(
            ["lab.asset1", "lab.asset2"]
                .into_iter()
                .map(|name| (name, UsageTarget::Asset(lab::asset(name)))),
        );
    for (name, target) in targets {
        let list = read
            .usages(&UsageQuery {
                target,
                limit: None,
            })
            .await
            .unwrap_or_else(|error| panic!("usages of {name}: {error}"));
        usages.insert(name.to_owned(), usages_json(&list));
    }

    let mut search = serde_json::Map::new();
    for q in SEARCHES {
        let page = read
            .search_leaves(&LeafSearch {
                q: q.to_owned(),
                sites: LAB_SITES.iter().map(|site| (*site).to_owned()).collect(),
                scope: ReadScope::all(),
                content_types: None,
                include_absent: true,
                limit: 200,
                offset: 0,
            })
            .await
            .unwrap_or_else(|error| panic!("search {q:?}: {error}"));
        let hits: Vec<Value> = page
            .items
            .iter()
            .map(|hit| {
                json!({
                    "leaf": leaf_ref(hit.leaf.id),
                    "site": hit.leaf.site,
                    "tier": tier_json(hit.tier),
                })
            })
            .collect();
        search.insert(q.to_owned(), Value::Array(hits));
    }

    let mut revisions = serde_json::Map::new();
    for (leaf, site, _) in lab::LOCALIZATIONS {
        let list = read
            .revisions(id(leaf), site)
            .await
            .unwrap_or_else(|error| panic!("revisions of {leaf} on {site}: {error}"));
        let entry = revisions
            .entry(leaf.to_owned())
            .or_insert_with(|| json!({}));
        entry[site] = Value::Array(list.iter().map(revision_json).collect());
    }

    let stats = read.stats().await.expect("the statistics");
    json!({
        "summaries": summaries,
        "orders": orders,
        "filters": filters,
        "usages": usages,
        "search": search,
        "revisions": revisions,
        "stats": stats_json(&stats),
    })
}

#[laravel::test]
async fn ac_dbpar_03_the_parity_dump_equals_the_committed_file() {
    let app = lab::base_app().await;

    let dump = parity_dump(&app).await;

    // What the ACs state, before the bytes are compared: the queries of AC-QUERY-08 to 15, 19
    // and 20, the totals of `Lab/base` and a summary list per site.
    for (label, _, expected) in filter_queries() {
        assert_eq!(dump["filters"][label], json!(expected), "{label}");
    }
    assert_eq!(dump["stats"]["leaves"], json!(8));
    assert_eq!(dump["stats"]["localizations"], json!(12));
    assert_eq!(dump["stats"]["placeholders"], json!(10));
    assert_eq!(dump["stats"]["drafts"]["count"], json!(12));
    assert_eq!(dump["stats"]["live"]["count"], json!(9));
    assert_eq!(dump["stats"]["revisions"]["count"], json!(22));
    assert_eq!(dump["stats"]["relation_rows"], json!(20));
    for (site, rows) in [("lab-en", 7), ("lab-nl", 7), ("lab-de", 7), ("solo-en", 1)] {
        let list = dump["summaries"][site].as_array().expect("a list");
        assert_eq!(list.len(), rows, "{site}");
    }

    let actual = lab::canonical(&dump);
    let golden = std::fs::read(GOLDEN).unwrap_or_default();
    if actual.as_bytes() != golden.as_slice() {
        // For the reader of a failure: the dump this database produced. Nothing rewrites the
        // committed file.
        let backend = match app.db() {
            Db::Sqlite => "sqlite",
            Db::Postgres => "postgres",
        };
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/harness/tmp")
            .join(format!("storage_parity.{backend}.json"));
        let written = std::fs::create_dir_all(out.parent().expect("a directory"))
            .and_then(|()| std::fs::write(&out, &actual))
            .is_ok();
        let at = actual
            .bytes()
            .zip(golden.iter().copied())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| actual.len().min(golden.len()));
        panic!(
            "the parity dump differs from {GOLDEN} at byte {at} (lengths {} and {}); \
             the dump of {backend} {}",
            actual.len(),
            golden.len(),
            if written {
                format!("is in {}", out.display())
            } else {
                "could not be written".to_owned()
            }
        );
    }
}

#[laravel::test]
async fn ac_dbpar_09_a_document_and_its_hash_survive_a_write_and_a_rebuild() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let fields: Value = serde_json::from_str(
        r#"{"title":"T","note":"🙂 שלום é","legacy":{"z":[1,1.0,1e21,-0.5,9007199254740993,[],{}],"a":null}}"#,
    )
    .expect("the fields");
    let expected_hash = {
        let canonical = lab::canonical(&json!({ "fields": fields, "slug": "charlie" }));
        let digest = Sha256::digest(canonical.as_bytes());
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let mut tx = storage.begin().await.expect("a transaction");
    tx.write_draft(
        id("lab.c"),
        "lab-en",
        DraftWrite {
            expected: None,
            document: document("charlie", fields.clone()),
            stamp: lab::stamp(),
        },
    )
    .await
    .expect("written");
    tx.commit().await.expect("committed");
    let load = || async {
        storage
            .load(id("lab.c"), "lab-en", Variant::Draft)
            .await
            .expect("loaded")
            .expect("a working draft")
    };

    let written = load().await;
    let report = rebuild(
        &*storage,
        RebuildOptions {
            force: true,
            ..RebuildOptions::default()
        },
    )
    .await
    .expect("rebuilt");
    let rebuilt = load().await;

    assert_eq!(report.rebuilt.len(), 3, "every content type");
    for loaded in [&written, &rebuilt] {
        assert_eq!(Value::Object(loaded.document.fields.clone()), fields);
        assert_eq!(loaded.document.slug, "charlie");
        assert_eq!(loaded.hash, expected_hash);
    }
    // The exact members that a database could reformat.
    let z = &rebuilt.document.fields["legacy"]["z"];
    assert!(z[0].is_u64() && z[1].is_f64() && z[2].is_f64());
    assert_eq!(z[4].as_u64(), Some(9_007_199_254_740_993));
    assert_eq!(
        rebuilt.document.fields["note"],
        json!("\u{1f642} \u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{e9}")
    );
}

/// A connection of its own to the app's Postgres database, beside the app's pool.
async fn second_connection(app: &TestApp) -> laravel::db::sqlx::postgres::PgConnection {
    use laravel::db::sqlx::Connection as _;
    let rows = app
        .database()
        .query("SELECT current_database()::text AS name", &[])
        .await;
    let name = rows[0]["name"].as_str().expect("a database name");
    let cluster = std::env::var("OXLEAF_TEST_PG_URL").expect("the cluster's URL");
    let (base, query) = cluster
        .split_once('?')
        .map_or((cluster.as_str(), None), |(base, query)| {
            (base, Some(query))
        });
    let authority = base.find("://").map_or(0, |at| at + 3);
    let server = base[authority..]
        .find('/')
        .map_or(base, |slash| &base[..authority + slash]);
    let url = match query {
        Some(query) => format!("{server}/{name}?{query}"),
        None => format!("{server}/{name}"),
    };
    laravel::db::sqlx::postgres::PgConnection::connect(&url)
        .await
        .unwrap_or_else(|error| panic!("a second connection to {name}: {error}"))
}

#[laravel::test]
async fn ac_dbpar_02_a_save_leaves_no_advisory_lock_and_no_temporary_table() {
    oxleaf::testing::skip_unless_db!(Db::Postgres);
    use laravel::db::sqlx;
    let app = TestApp::fixture(Fixture::Ux).await;
    let about = fixture_id("leaf.about").to_string();
    let detail = app
        .as_user("eddie")
        .read_json("leaf_get", json!({ "leaf": about, "site": "demo-en" }))
        .await
        .expect("eddie reads about");

    app.as_user("eddie")
        .dispatch_json(
            "leaf_update",
            json!({
                "leaf": about,
                "site": "demo-en",
                "base_version": detail["version"],
                "fields": { "title": "About us, changed" },
            }),
        )
        .await
        .expect("eddie saves about");

    let mut connection = second_connection(&app).await;
    // Advisory locks of this database; the kit's own lock on the maintenance database, which other
    // test processes take while they copy a template, is of another database.
    let advisory: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_locks WHERE locktype = 'advisory' \
         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
    )
    .fetch_one(&mut connection)
    .await
    .expect("pg_locks");
    let temporary: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pg_class WHERE relpersistence = 't'")
            .fetch_one(&mut connection)
            .await
            .expect("pg_class");
    let _ = sqlx::Connection::close(connection).await;
    assert_eq!(advisory, 0, "advisory locks");
    assert_eq!(temporary, 0, "temporary tables");
}
