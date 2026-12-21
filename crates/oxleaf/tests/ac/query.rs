//! QUERY: the public Rust query API, `Leaf::<T>::query()` and `oxleaf::query`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use laravel::pagination::Paginator;
use oxleaf::Leaf;
use oxleaf::editorial::Status;
use oxleaf::id::LeafId;
use oxleaf::query::{self, LeafQuery, QueryError, ReadScope, ScopeRule, SystemKey, TreeSet};
use oxleaf::site::{SiteContext, SiteRegistry};
use oxleaf::storage::{
    Document, IndexValue, LeafSummary, LocalizationState, NewLeaf, NewLocalization, ParentRef,
    Stamp, StampActor, StampNames, StampSource, Storage, StorageError, Variant,
};
use oxleaf::testing::ux::{self, Article};
use oxleaf::testing::{Fixture, TestApp};
use serde_json::json;

use crate::schemas::lab::{self, Folder, Item, id};

/// An app with the UX fixture.
pub(crate) async fn ux_app() -> TestApp {
    TestApp::fixture(Fixture::Ux).await
}

/// The leaf of a symbolic name of the UX fixture.
pub(crate) fn ux_leaf(app: &TestApp, name: &str) -> LeafId {
    LeafId::from_uuid(app.id(name)).expect("a fixture id is never nil")
}

/// The symbolic name of a leaf of the UX fixture or of `Lab/base`, `?` for any other.
pub(crate) fn name_of(leaf: LeafId) -> String {
    thread_local! {
        static NAMES: BTreeMap<uuid::Uuid, String> = ux::fixture_ids()
            .into_iter()
            .map(|(name, id)| (id, name))
            .chain(lab::LEAVES.iter().map(|name| (id(name).as_uuid(), (*name).to_owned())))
            .collect();
    }
    NAMES.with(|names| {
        names
            .get(&leaf.as_uuid())
            .cloned()
            .unwrap_or_else(|| "?".to_owned())
    })
}

/// The names of the leaves of a result, in their order.
fn names<T>(leaves: &[Leaf<T>]) -> Vec<String> {
    leaves.iter().map(|leaf| name_of(leaf.id)).collect()
}

/// The names of the summaries of a result, in their order.
fn summary_names(summaries: &[LeafSummary]) -> Vec<String> {
    summaries
        .iter()
        .map(|summary| name_of(summary.id))
        .collect()
}

/// The error of a query that must fail.
fn refused<T>(result: Result<T, StorageError>) -> StorageError {
    match result {
        Ok(_) => panic!("the query did not fail"),
        Err(error) => error,
    }
}

fn invalid_query(error: &StorageError) -> bool {
    matches!(error, StorageError::Query(QueryError::InvalidQuery { .. }))
}

/// The working-draft articles of `demo-en`, newest `published_at` first.
fn articles_by_newest() -> oxleaf::query::LeafQuery<Article> {
    Leaf::<Article>::query()
        .site("demo-en")
        .working_draft()
        .order_by("-published_at")
}

/// The working-draft query on `Item` for `lab-en`.
fn lab_drafts() -> LeafQuery<Item> {
    Leaf::<Item>::query().site("lab-en").working_draft()
}

/// The published query on `Item` for `lab-en`.
fn lab_published() -> LeafQuery<Item> {
    Leaf::<Item>::query().site("lab-en")
}

/// The names of the leaves a query gets, with their documents, in their order.
async fn got<T>(query: LeafQuery<T>, storage: &Arc<dyn Storage>) -> Vec<String> {
    let shown = format!("{query:?}");
    let leaves = query
        .get(storage)
        .await
        .unwrap_or_else(|error| panic!("{shown}: {error}"));
    names(&leaves)
}

/// The summaries a query reads, in their order.
async fn summarized<T>(query: LeafQuery<T>, storage: &Arc<dyn Storage>) -> Vec<LeafSummary> {
    let shown = format!("{query:?}");
    query
        .summaries(storage)
        .await
        .unwrap_or_else(|error| panic!("{shown}: {error}"))
}

/// The number of leaves a query counts.
async fn counted<T>(query: LeafQuery<T>, storage: &Arc<dyn Storage>) -> u64 {
    let shown = format!("{query:?}");
    query
        .count(storage)
        .await
        .unwrap_or_else(|error| panic!("{shown}: {error}"))
}

/// The error a query's `get` fails with, before any statement runs.
async fn refused_at_once<T>(query: LeafQuery<T>, storage: &Arc<dyn Storage>) -> StorageError {
    let before = storage.statements_executed();
    let error = refused(query.get(storage).await);
    assert_eq!(
        storage.statements_executed(),
        before,
        "{error:?} ran a statement"
    );
    error
}

/// A read scope of one rule.
pub(crate) fn one_rule(
    site: &str,
    include: TreeSet,
    exclude: Vec<TreeSet>,
    content_types: Option<&[&str]>,
) -> ReadScope {
    ReadScope::any_of(vec![ScopeRule {
        site: site.to_owned(),
        include,
        exclude,
        content_types: content_types
            .map(|types| types.iter().map(|handle| (*handle).to_owned()).collect()),
    }])
}

pub(crate) fn at(text: &str) -> laravel::time::Timestamp {
    text.parse().expect("a time")
}

/// Every `.rs` file below a directory, recursively.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = std::fs::read_dir(dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files
}

/// The default features of the crate's manifest, as listed in its `[features]` table.
fn default_features(manifest: &str) -> Vec<String> {
    let features = manifest
        .split("\n[features]\n")
        .nth(1)
        .expect("the manifest has a [features] table");
    let line = features
        .lines()
        .take_while(|line| !line.starts_with('['))
        .find(|line| line.trim_start().starts_with("default"))
        .expect("the [features] table has a default line");
    let list = line
        .split_once('=')
        .map(|(_, list)| list.trim())
        .and_then(|list| list.strip_prefix('[')?.strip_suffix(']'))
        .unwrap_or_else(|| panic!("a one-line list of default features: {line}"));
    list.split(',')
        .map(|feature| feature.trim().trim_matches('"').to_owned())
        .filter(|feature| !feature.is_empty())
        .collect()
}

#[laravel::test]
async fn ac_query_01_the_decided_query_shape_runs_without_a_renderer_feature() {
    let app = ux_app().await;
    let storage = app.storage();

    let leaves = Leaf::<Article>::query()
        .site("demo-en")
        .where_rel("category", ux_leaf(&app, "leaf.catProduct"))
        .order_by("-published_at")
        .get(&storage)
        .await
        .expect("the query");

    assert_eq!(names(&leaves), ["leaf.helloOxleaf", "leaf.winterSale"]);
    let first = &leaves[0];
    assert_eq!(first.path, "/news/hello-oxleaf");
    assert_eq!(first.variant, Variant::Live);
    assert_eq!(first.fields.summary, "Our first article.");

    // The test binary is built with the renderer features on, so what the query path consists of
    // is checked at its source: the default features carry no renderer, and no file of the path
    // names one.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("the manifest");
    assert_eq!(default_features(&manifest), ["postgres", "sqlite", "mcp"]);
    let mut files = vec![root.join("src/lib.rs")];
    for dir in ["src/query", "src/search", "src/storage"] {
        let found = rust_files(&root.join(dir));
        assert!(!found.is_empty(), "no Rust file below {dir}");
        files.extend(found);
    }
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("src/query/builder.rs"))
    );
    for file in files {
        let text = std::fs::read_to_string(&file)
            .expect("a source file")
            .to_lowercase();
        for renderer in ["inertia", "minijinja"] {
            assert!(!text.contains(renderer), "{file:?} names {renderer}");
        }
    }
}

#[laravel::test]
async fn ac_query_03_a_working_draft_read_returns_the_working_draft() {
    let app = ux_app().await;
    let storage = app.storage();
    let hello = ux_leaf(&app, "leaf.helloOxleaf");

    let leaf = Leaf::<Article>::query()
        .site("demo-en")
        .working_draft()
        .ids(&[hello])
        .first(&storage)
        .await
        .expect("the query")
        .expect("leaf.helloOxleaf");

    assert_eq!(leaf.id, hello);
    assert_eq!(leaf.variant, Variant::Draft);
    assert_eq!(leaf.status, Status::Changed);
    assert_eq!(leaf.fields.summary, "Updated by the content agent.");
}

#[laravel::test]
async fn ac_query_04_paginate_returns_one_page_and_the_total() {
    let app = ux_app().await;
    let storage = app.storage();

    let page = articles_by_newest()
        .paginate(&storage, 2, 20)
        .await
        .expect("page 2");
    let first = articles_by_newest()
        .paginate(&storage, 1, 20)
        .await
        .expect("page 1");

    assert_eq!(page.total, 25);
    assert_eq!(page.page, 2);
    assert_eq!(page.per_page, 20);
    assert_eq!(
        names(&page.items),
        [
            "leaf.generated19",
            "leaf.winterSale",
            "leaf.generated20",
            "leaf.generated21",
            "leaf.generated22"
        ]
    );
    assert_eq!(first.total, 25);
    assert_eq!(first.page, 1);
    assert_eq!(first.items.len(), 20);
    assert_eq!(
        names(&first.items[..3]),
        ["leaf.releaseNotes", "leaf.helloOxleaf", "leaf.generated01"]
    );
}

#[laravel::test]
async fn ac_query_05_paginate_refuses_pages_out_of_range_and_answers_past_the_last() {
    let app = ux_app().await;
    let storage = app.storage();
    let published = || Leaf::<Article>::query().site("demo-en");

    for (page, per_page) in [(1, 0), (1, 201), (0, 20)] {
        let error = refused(published().paginate(&storage, page, per_page).await);
        assert!(
            invalid_query(&error),
            "page {page}, per_page {per_page}: {error:?}"
        );
    }
    let past = published().paginate(&storage, 9, 20).await.expect("page 9");

    assert!(past.items.is_empty());
    assert_eq!(past.total, 24);
    assert_eq!(past.page, 9);
}

/// The working-draft articles below `leaf.news` on `demo-nl`, newest `published_at` first, over
/// any content type restricted to `article`.
fn news_on_demo_nl(app: &TestApp) -> LeafQuery<oxleaf::storage::Fields> {
    query::leaves()
        .site("demo-nl")
        .working_draft()
        .include_absent()
        .content_types(&["article"])
        .children_of(ux_leaf(app, "leaf.news"))
        .order_by("-published_at")
}

#[laravel::test]
async fn ac_query_06_placeholders_come_last_on_an_order_key_with_their_display_title() {
    let app = ux_app().await;
    let storage = app.storage();

    let summaries = summarized(news_on_demo_nl(&app), &storage).await;

    assert_eq!(summaries.len(), 25);
    assert_eq!(
        summary_names(&summaries[..2]),
        ["leaf.helloOxleaf", "leaf.winterSale"]
    );
    for localized in &summaries[..2] {
        assert_eq!(localized.state, LocalizationState::Enabled);
        assert_eq!(localized.status, Status::Published);
    }
    let absent: BTreeSet<String> = summary_names(&summaries[2..]).into_iter().collect();
    let mut expected: BTreeSet<String> =
        (1..=22).map(|n| format!("leaf.generated{n:02}")).collect();
    expected.insert("leaf.releaseNotes".to_owned());
    assert_eq!(absent, expected);
    for placeholder in &summaries[2..] {
        assert_eq!(placeholder.state, LocalizationState::Absent);
        assert_eq!(placeholder.status, Status::Disabled);
        assert_eq!(placeholder.path, None);
        assert_eq!(placeholder.title_site, "demo-en");
    }
    let release_notes = summaries
        .iter()
        .find(|summary| name_of(summary.id) == "leaf.releaseNotes")
        .expect("leaf.releaseNotes");
    assert_eq!(release_notes.title, "Release notes 0.1");
}

#[laravel::test]
async fn ac_query_07_placeholders_need_include_absent_and_a_summaries_terminal() {
    let app = ux_app().await;
    let storage = app.storage();
    let news = ux_leaf(&app, "leaf.news");

    let without = summarized(
        query::leaves()
            .site("demo-nl")
            .working_draft()
            .content_types(&["article"])
            .children_of(news)
            .order_by("-published_at"),
        &storage,
    )
    .await;
    let with_documents = refused_at_once(news_on_demo_nl(&app), &storage).await;

    assert_eq!(
        summary_names(&without),
        ["leaf.helloOxleaf", "leaf.winterSale"]
    );
    assert!(invalid_query(&with_documents), "{with_documents:?}");
}

#[laravel::test]
async fn ac_query_08_an_order_by_a_number_reads_the_variant() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let published = lab_published()
        .order_by("rank")
        .get(&storage)
        .await
        .expect("the published query");
    let draft = lab_drafts()
        .order_by("rank")
        .get(&storage)
        .await
        .expect("the working-draft query");

    assert_eq!(names(&published), ["lab.b", "lab.d", "lab.a"]);
    let ranks: Vec<Option<f64>> = published.iter().map(|leaf| leaf.fields.rank).collect();
    assert_eq!(ranks, [Some(1.0), Some(2.0), Some(3.0)]);
    assert_eq!(names(&draft), ["lab.b", "lab.c", "lab.a", "lab.d"]);
    let ranks: Vec<Option<f64>> = draft.iter().map(|leaf| leaf.fields.rank).collect();
    assert_eq!(ranks, [Some(1.0), Some(2.0), Some(3.0), Some(5.0)]);
}

#[laravel::test]
async fn ac_query_09_a_leaf_without_a_value_is_last_in_both_directions() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let ascending = got(lab_drafts().order_by("seen_at"), &storage).await;
    let descending = got(lab_drafts().order_by("-seen_at"), &storage).await;

    assert_eq!(ascending, ["lab.b", "lab.d", "lab.a", "lab.c"]);
    assert_eq!(descending, ["lab.a", "lab.d", "lab.b", "lab.c"]);
}

#[laravel::test]
async fn ac_query_10_number_filters_compare_the_rows_of_the_variant() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let above = got(lab_drafts().where_gt("rank", 2), &storage).await;
    let between = got(lab_drafts().where_between("rank", 2, 3), &storage).await;
    let published = got(lab_published().where_gt("rank", 2), &storage).await;

    assert_eq!(above, ["lab.a", "lab.d"]);
    assert_eq!(between, ["lab.a", "lab.c"]);
    assert_eq!(published, ["lab.a"]);
}

#[laravel::test]
async fn ac_query_11_a_boolean_filter_matches_the_default_too() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let off = got(lab_drafts().where_eq("flag", false), &storage).await;
    let on = got(lab_drafts().where_eq("flag", true), &storage).await;

    // lab.c and lab.d have no `flag` member: they hold the default.
    assert_eq!(off, ["lab.b", "lab.c", "lab.d"]);
    assert_eq!(on, ["lab.a"]);
}

#[laravel::test]
async fn ac_query_12_select_and_multi_select_filters_match_any_value() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let kind_a = got(lab_drafts().where_eq("kind", "a"), &storage).await;
    let kind_b_or_c = got(lab_drafts().where_in("kind", ["b", "c"]), &storage).await;
    let tag_y = got(lab_drafts().where_eq("tags", "y"), &storage).await;
    let tag_z_or_y = got(lab_drafts().where_in("tags", ["z", "y"]), &storage).await;

    assert_eq!(kind_a, ["lab.a", "lab.d"]);
    assert_eq!(kind_b_or_c, ["lab.b"]);
    assert_eq!(tag_y, ["lab.a"]);
    assert_eq!(tag_z_or_y, ["lab.a", "lab.b"]);
}

#[laravel::test]
async fn ac_query_13_text_compares_exactly_and_orders_by_its_sort_key() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let exact = got(lab_drafts().where_eq("code", "c-3"), &storage).await;
    let other_case = got(lab_drafts().where_eq("code", "C-3"), &storage).await;
    let ordered = lab_drafts()
        .order_by("code")
        .get(&storage)
        .await
        .expect("ordered by code");

    assert_eq!(exact, ["lab.c"]);
    assert!(other_case.is_empty(), "{other_case:?}");
    assert_eq!(names(&ordered), ["lab.a", "lab.b", "lab.c", "lab.d"]);
    let keys: Vec<String> = ordered
        .iter()
        .map(|leaf| oxleaf::search::key(&leaf.fields.code))
        .collect();
    assert_eq!(keys, ["a 1", "b 2", "c 3", "d 4"]);
}

#[laravel::test]
async fn ac_query_14_a_key_inside_an_embedded_struct_filters_and_orders() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let scored = got(lab_drafts().where_eq("meta.score", 10), &storage).await;
    let by_score = got(lab_drafts().order_by("-meta.score"), &storage).await;

    assert_eq!(scored, ["lab.a"]);
    assert_eq!(by_score, ["lab.b", "lab.a", "lab.c", "lab.d"]);
}

#[laravel::test]
async fn ac_query_15_null_filters_ask_whether_the_document_has_a_value() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let null = got(lab_drafts().where_null("seen_at"), &storage).await;
    let not_null = got(lab_drafts().where_not_null("seen_at"), &storage).await;

    assert_eq!(null, ["lab.c"]);
    assert_eq!(not_null, ["lab.a", "lab.b", "lab.d"]);
}

#[laravel::test]
async fn ac_query_16_a_field_without_indexed_is_refused_without_a_statement() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let before = storage.statements_executed();

    let filtered = refused(
        lab_drafts()
            .where_eq("note", "hidden words")
            .get(&storage)
            .await,
    );
    let ordered = refused(lab_drafts().order_by("note").get(&storage).await);

    let not_indexed = StorageError::Query(QueryError::NotIndexed {
        field: "note".to_owned(),
        content_type: "item".to_owned(),
    });
    assert_eq!(filtered, not_indexed);
    assert_eq!(ordered, not_indexed);
    assert_eq!(storage.statements_executed(), before);
}

#[laravel::test]
async fn ac_query_17_unknown_mistyped_and_unsortable_keys_are_refused() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let unknown = refused_at_once(lab_drafts().where_eq("nope", 1), &storage).await;
    let text_for_number = refused_at_once(lab_drafts().where_eq("rank", "three"), &storage).await;
    let range_on_text = refused_at_once(lab_drafts().where_gt("code", "A"), &storage).await;
    let multi_select = refused_at_once(lab_drafts().order_by("tags"), &storage).await;
    let multiple_relation = refused_at_once(lab_drafts().order_by("friends"), &storage).await;

    assert_eq!(
        unknown,
        StorageError::Query(QueryError::UnknownField {
            field: "nope".to_owned(),
            content_type: "item".to_owned(),
        })
    );
    assert!(
        matches!(
            &text_for_number,
            StorageError::Query(QueryError::TypeMismatch { field, .. }) if field == "rank"
        ),
        "{text_for_number:?}"
    );
    assert!(
        matches!(
            &range_on_text,
            StorageError::Query(QueryError::TypeMismatch { field, .. }) if field == "code"
        ),
        "{range_on_text:?}"
    );
    assert_eq!(
        multi_select,
        StorageError::Query(QueryError::NotSortable {
            field: "tags".to_owned()
        })
    );
    assert_eq!(
        multiple_relation,
        StorageError::Query(QueryError::NotSortable {
            field: "friends".to_owned()
        })
    );
}

#[laravel::test]
async fn ac_query_18_a_query_needs_a_site_the_registry_knows() {
    let app = ux_app().await;
    let storage = app.storage();

    let without = refused(Leaf::<Article>::query().get(&storage).await);
    let nowhere = refused(Leaf::<Article>::query().site("nowhere").get(&storage).await);

    assert_eq!(without, StorageError::Query(QueryError::SiteRequired));
    assert_eq!(
        nowhere,
        StorageError::UnknownSite {
            site: "nowhere".to_owned()
        }
    );
}

#[laravel::test]
async fn ac_query_19_relation_and_asset_filters_read_the_relation_index_of_the_variant() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let owned_live = got(lab_published().where_rel("owner", id("lab.a")), &storage).await;
    let owned_draft = got(lab_drafts().where_rel("owner", id("lab.a")), &storage).await;
    let friends = got(lab_drafts().where_rel("friends", id("lab.c")), &storage).await;
    let link = got(lab_drafts().where_rel("more", id("lab.c")), &storage).await;
    let picture = got(
        lab_drafts().where_asset("picture", lab::asset("lab.asset1")),
        &storage,
    )
    .await;

    // lab.d's live version names lab.a as its owner; its working draft names no owner.
    assert_eq!(owned_live, ["lab.d"]);
    assert!(owned_draft.is_empty(), "{owned_draft:?}");
    assert_eq!(friends, ["lab.a"]);
    assert_eq!(link, ["lab.a"]);
    assert_eq!(picture, ["lab.a"]);
}

#[laravel::test]
async fn ac_query_20_a_reference_anywhere_includes_blocks_and_rich_text() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let anywhere = got(lab_drafts().references_leaf(id("lab.d")), &storage).await;
    let asset = got(
        lab_drafts().references_asset(lab::asset("lab.asset2")),
        &storage,
    )
    .await;
    let owner = got(lab_drafts().where_rel("owner", id("lab.d")), &storage).await;

    // lab.a links lab.d inside the rich text of a block, and shows lab.asset2 in that block.
    assert_eq!(anywhere, ["lab.a"]);
    assert_eq!(asset, ["lab.a"]);
    assert!(owner.is_empty(), "{owner:?}");
}

#[laravel::test]
async fn ac_query_21_an_order_by_title_reads_the_title_key() {
    let app = ux_app().await;
    let storage = app.storage();
    let drafts = || Leaf::<Article>::query().site("demo-en").working_draft();

    let first = drafts()
        .order_by("title")
        .first(&storage)
        .await
        .expect("ascending")
        .expect("an article");
    let last = drafts()
        .order_by("-title")
        .first(&storage)
        .await
        .expect("descending")
        .expect("an article");

    assert_eq!(name_of(first.id), "leaf.generated01");
    assert_eq!(name_of(last.id), "leaf.winterSale");
}

#[laravel::test]
async fn ac_query_22_a_single_relation_orders_by_the_title_of_its_target() {
    let app = ux_app().await;
    let storage = app.storage();
    let engineering = ux_leaf(&app, "leaf.catEngineering");

    let leaves = Leaf::<Article>::query()
        .site("demo-en")
        .working_draft()
        .order_by("category")
        .get(&storage)
        .await
        .expect("ordered by category");

    assert_eq!(leaves.len(), 25);
    for leaf in &leaves[..22] {
        let category = leaf.fields.category.map(|category| category.id());
        assert_eq!(category, Some(engineering), "{}", name_of(leaf.id));
    }
    let product: BTreeSet<String> = names(&leaves[22..24]).into_iter().collect();
    assert_eq!(
        product,
        BTreeSet::from(["leaf.helloOxleaf".to_owned(), "leaf.winterSale".to_owned()])
    );
    assert_eq!(name_of(leaves[24].id), "leaf.releaseNotes");
    assert!(leaves[24].fields.category.is_none());
}

#[laravel::test]
async fn ac_query_23_where_status_is_for_working_draft_reads() {
    let app = ux_app().await;
    let storage = app.storage();

    let drafts = got(
        Leaf::<Article>::query()
            .site("demo-en")
            .working_draft()
            .where_status(&[Status::Draft]),
        &storage,
    )
    .await;
    let published = refused_at_once(
        Leaf::<Article>::query()
            .site("demo-en")
            .where_status(&[Status::Draft]),
        &storage,
    )
    .await;

    assert_eq!(drafts, ["leaf.releaseNotes"]);
    assert!(invalid_query(&published), "{published:?}");
}

#[laravel::test]
async fn ac_query_24_matching_restricts_to_the_search_query_and_an_empty_one_to_nothing() {
    let app = ux_app().await;
    let storage = app.storage();
    let drafts = || Leaf::<Article>::query().site("demo-en").working_draft();

    let winter = got(drafts().matching("winter"), &storage).await;
    let empty = got(drafts().matching(""), &storage).await;

    assert_eq!(winter, ["leaf.winterSale"]);
    assert_eq!(empty.len(), 25);
}

#[laravel::test]
async fn ac_query_25_by_path_finds_the_leaf_at_an_exact_path_of_the_variant() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let at = |path: &'static str, variant: Variant| {
        let storage = storage.clone();
        async move {
            query::by_path(&storage, "lab-en", path, variant)
                .await
                .unwrap_or_else(|error| panic!("{path}: {error}"))
                .map(|leaf| (name_of(leaf.id), leaf.title))
        }
    };
    let found = |name: &str, title: &str| Some((name.to_owned(), title.to_owned()));

    assert_eq!(at("/box/echo", Variant::Live).await, found("lab.d", "Écho"));
    assert_eq!(
        at("/box/echo", Variant::Draft).await,
        found("lab.d", "Echo two")
    );
    assert_eq!(at("/box/charlie", Variant::Live).await, None);
    assert_eq!(
        at("/box/charlie", Variant::Draft).await,
        found("lab.c", "Charlie")
    );
    assert_eq!(at("/box/Echo", Variant::Live).await, None);
    assert_eq!(at("/box/echo/", Variant::Live).await, None);
    assert_eq!(
        at("/_data/conf", Variant::Live).await,
        found("lab.conf", "Config")
    );
}

#[laravel::test]
async fn ac_query_26_a_typed_lookup_answers_only_for_its_content_type_and_published_leaves() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let item = Leaf::<Item>::by_path(&storage, "lab-en", "/box/alpha")
        .await
        .expect("the item lookup");
    let folder = Leaf::<Folder>::by_path(&storage, "lab-en", "/box/alpha")
        .await
        .expect("the folder lookup");
    let on_nl = Leaf::<Item>::find(&storage, "lab-nl", id("lab.a"))
        .await
        .expect("the lookup on lab-nl");

    let item = item.expect("lab.a");
    assert_eq!(item.id, id("lab.a"));
    assert_eq!(item.fields.code, "A-1");
    assert!(folder.is_none());
    assert!(on_nl.is_none());
}

#[laravel::test]
async fn ac_query_27_children_of_a_leaf_with_child_counts_and_placeholders() {
    let app = ux_app().await;
    let storage = app.storage();
    let children = || {
        query::leaves()
            .site("demo-nl")
            .working_draft()
            .children_of(ux_leaf(&app, "leaf.home"))
            .with_child_count()
    };

    let with_absent = summarized(children().include_absent(), &storage).await;
    let without = summarized(children(), &storage).await;

    assert_eq!(
        summary_names(&with_absent),
        [
            "leaf.about",
            "leaf.services",
            "leaf.contact",
            "leaf.spring",
            "leaf.longPage",
            "leaf.news",
            "leaf.categories"
        ]
    );
    let state = |name: &str| {
        with_absent
            .iter()
            .find(|summary| name_of(summary.id) == name)
            .map(|summary| summary.state)
            .expect("a child of leaf.home")
    };
    assert_eq!(state("leaf.longPage"), LocalizationState::Absent);
    assert_eq!(state("leaf.about"), LocalizationState::Enabled);
    let count = |summaries: &[LeafSummary], name: &str| {
        summaries
            .iter()
            .find(|summary| name_of(summary.id) == name)
            .and_then(|summary| summary.child_count)
    };
    assert_eq!(count(&with_absent, "leaf.about"), Some(1));
    assert_eq!(count(&with_absent, "leaf.news"), Some(25));
    assert_eq!(
        summary_names(&without),
        [
            "leaf.about",
            "leaf.services",
            "leaf.contact",
            "leaf.spring",
            "leaf.news",
            "leaf.categories"
        ]
    );
    assert_eq!(count(&without, "leaf.about"), Some(1));
    assert_eq!(count(&without, "leaf.news"), Some(25));
}

#[laravel::test]
async fn ac_query_28_the_children_of_the_data_root_and_the_ancestors_of_a_leaf() {
    let app = ux_app().await;
    let storage = app.storage();

    let data = summarized(
        query::leaves()
            .site("demo-en")
            .child_of(ParentRef::DataRoot),
        &storage,
    )
    .await;
    let of_team = query::ancestors(&storage, "demo-en", ux_leaf(&app, "leaf.team"))
        .await
        .expect("the ancestors of leaf.team");
    let of_menu = query::ancestors(&storage, "demo-en", ux_leaf(&app, "leaf.mainMenu"))
        .await
        .expect("the ancestors of leaf.mainMenu");

    assert_eq!(summary_names(&data), ["leaf.mainMenu", "leaf.settings"]);
    assert_eq!(summary_names(&of_team), ["leaf.home", "leaf.about"]);
    assert!(of_menu.is_empty(), "{:?}", summary_names(&of_menu));
}

#[laravel::test]
async fn ac_query_29_descendants_of_a_leaf_at_any_depth_without_the_leaf() {
    let app = ux_app().await;
    let storage = app.storage();
    let below_home = || {
        query::leaves()
            .site("demo-en")
            .descendants_of(ux_leaf(&app, "leaf.home"))
    };

    let published = counted(below_home(), &storage).await;
    let drafts = counted(below_home().working_draft(), &storage).await;
    let below_about = summarized(
        query::leaves()
            .site("demo-en")
            .descendants_of(ux_leaf(&app, "leaf.about")),
        &storage,
    )
    .await;

    // 6 pages, 3 categories and the 24 articles with a live version; and every localization.
    assert_eq!(published, 33);
    assert_eq!(drafts, 36);
    assert_eq!(summary_names(&below_about), ["leaf.team"]);
}

#[laravel::test]
async fn ac_query_30_a_read_scope_restricts_inside_the_statement() {
    let app = ux_app().await;
    let storage = app.storage();
    let scope = one_rule(
        "demo-en",
        TreeSet::ChildrenOf(ParentRef::Leaf(ux_leaf(&app, "leaf.news"))),
        Vec::new(),
        Some(&["article"]),
    );
    let scoped = || {
        query::leaves()
            .site("demo-en")
            .working_draft()
            .within(scope.clone())
    };

    let count = counted(scoped(), &storage).await;
    let about = summarized(scoped().ids(&[ux_leaf(&app, "leaf.about")]), &storage).await;
    let hello = summarized(scoped().ids(&[ux_leaf(&app, "leaf.helloOxleaf")]), &storage).await;

    assert_eq!(count, 25);
    assert!(about.is_empty(), "{:?}", summary_names(&about));
    assert_eq!(summary_names(&hello), ["leaf.helloOxleaf"]);
}

#[laravel::test]
async fn ac_query_31_a_scope_rule_holds_for_its_site_with_its_excludes() {
    let app = ux_app().await;
    let storage = app.storage();
    let scope = one_rule(
        "demo-en",
        TreeSet::SubtreeOf(ux_leaf(&app, "leaf.home")),
        vec![
            TreeSet::DescendantsOf(ux_leaf(&app, "leaf.news")),
            TreeSet::DescendantsOf(ux_leaf(&app, "leaf.categories")),
        ],
        None,
    );
    let scoped =
        |site: &str, scope: ReadScope| query::leaves().site(site).working_draft().within(scope);

    let on_en = counted(scoped("demo-en", scope.clone()), &storage).await;
    let on_nl = counted(scoped("demo-nl", scope.clone()), &storage).await;
    let nothing = counted(scoped("demo-en", ReadScope::none()), &storage).await;

    assert_eq!(on_en, 9);
    assert_eq!(on_nl, 0);
    assert_eq!(nothing, 0);
    let read: BTreeSet<String> =
        summary_names(&summarized(scoped("demo-en", scope), &storage).await)
            .into_iter()
            .collect();
    let expected: BTreeSet<String> = [
        "leaf.home",
        "leaf.about",
        "leaf.team",
        "leaf.services",
        "leaf.contact",
        "leaf.spring",
        "leaf.longPage",
        "leaf.news",
        "leaf.categories",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(read, expected);
}

#[laravel::test]
async fn ac_query_32_the_trees_of_two_site_groups_are_separate() {
    let app = ux_app().await;
    let storage = app.storage();

    let count = counted(query::leaves().site("brand-b-en").working_draft(), &storage).await;
    let about = summarized(
        query::leaves()
            .site("brand-b-en")
            .ids(&[ux_leaf(&app, "leaf.about")]),
        &storage,
    )
    .await;

    assert_eq!(count, 4);
    assert!(about.is_empty(), "{:?}", summary_names(&about));
}

#[laravel::test]
async fn ac_query_33_placeholders_match_no_field_filter_and_order_by_their_display_title() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let in_box = || {
        query::leaves()
            .site("lab-nl")
            .working_draft()
            .include_absent()
            .children_of(id("lab.box"))
    };

    let all = summarized(in_box(), &storage).await;
    let flag = summarized(
        in_box().content_types(&["item"]).where_eq("flag", false),
        &storage,
    )
    .await;
    let by_title = summarized(in_box().order_by("-title"), &storage).await;

    assert_eq!(summary_names(&all), ["lab.a", "lab.b", "lab.c", "lab.d"]);
    assert_eq!(all[0].state, LocalizationState::Enabled);
    assert_eq!(all[0].title, "Alfa");
    for placeholder in &all[1..] {
        assert_eq!(placeholder.state, LocalizationState::Absent);
    }
    assert_eq!(all[3].title, "Echo two");
    assert_eq!(summary_names(&flag), ["lab.a"]);
    assert_eq!(
        summary_names(&by_title),
        ["lab.d", "lab.c", "lab.b", "lab.a"]
    );
    let keys: Vec<String> = by_title
        .iter()
        .map(|summary| oxleaf::search::key(&summary.title))
        .collect();
    assert_eq!(keys, ["echo two", "charlie", "bravo", "alfa"]);
}

#[laravel::test]
async fn ac_query_34_with_values_fills_the_values_of_the_keys_asked_for() {
    let app = ux_app().await;
    let storage = app.storage();

    let summaries = summarized(
        articles_by_newest()
            .with_values(&["published_at", "category"])
            .limit(2),
        &storage,
    )
    .await;

    assert_eq!(
        summary_names(&summaries),
        ["leaf.releaseNotes", "leaf.helloOxleaf"]
    );
    let release_notes = BTreeMap::from([(
        "published_at".to_owned(),
        vec![IndexValue::DateTime(at("2026-12-05T09:00:00Z"))],
    )]);
    assert_eq!(summaries[0].values, release_notes);
    let hello = BTreeMap::from([
        (
            "published_at".to_owned(),
            vec![IndexValue::DateTime(at("2026-11-21T08:30:00Z"))],
        ),
        (
            "category".to_owned(),
            vec![IndexValue::Leaf(ux_leaf(&app, "leaf.catProduct"))],
        ),
    ]);
    assert_eq!(summaries[1].values, hello);
}

#[laravel::test]
async fn ac_query_35_limit_and_offset_cut_and_a_fourth_order_key_is_refused() {
    let app = ux_app().await;
    let storage = app.storage();

    let cut = articles_by_newest()
        .limit(3)
        .offset(1)
        .get(&storage)
        .await
        .expect("the cut query");
    let four = refused(
        articles_by_newest()
            .order_by("title")
            .order_by("position")
            .order_by("created_at")
            .limit(3)
            .offset(1)
            .get(&storage)
            .await,
    );

    assert_eq!(
        names(&cut),
        ["leaf.helloOxleaf", "leaf.generated01", "leaf.generated02"]
    );
    assert!(invalid_query(&four), "{four:?}");
}

#[laravel::test]
async fn ac_query_36_a_query_through_the_tx_sees_its_own_writes() {
    let app = ux_app().await;
    let storage = app.storage();
    let stamp = Stamp {
        actor: StampActor::System,
        source: StampSource::Cli,
        at: app.clock().now(),
        names: StampNames::default(),
    };
    let fields = json!({ "title": "In flight" })
        .as_object()
        .cloned()
        .expect("an object");
    let mut tx = storage.begin().await.expect("a transaction");
    let leaf = LeafId::new();
    tx.create_leaf(NewLeaf {
        id: leaf,
        site_group: "demo".to_owned(),
        content_type: "article".to_owned(),
        parent: ParentRef::Leaf(ux_leaf(&app, "leaf.news")),
        index: None,
        stamp: stamp.clone(),
    })
    .await
    .expect("the leaf");
    tx.create_localization(
        leaf,
        "demo-en",
        NewLocalization {
            document: Document {
                slug: "in-flight".to_owned(),
                fields,
            },
            stamp,
        },
    )
    .await
    .expect("its localization on demo-en");
    let drafts = || Leaf::<Article>::query().site("demo-en").working_draft();

    let through_tx = drafts().count(&mut tx).await.expect("the count in the Tx");
    let through_handle = drafts()
        .count(&storage)
        .await
        .expect("the count on the handle");

    assert_eq!(through_tx, 26);
    assert_eq!(through_handle, 25);
    tx.rollback().await.expect("rolled back");
}

#[laravel::test]
async fn ac_query_37_tree_sets_name_the_data_tree_the_site_tree_and_a_subtree() {
    let app = ux_app().await;
    let storage = app.storage();
    let in_tree = |set: TreeSet| query::leaves().site("demo-en").in_tree(set);

    let data = counted(in_tree(TreeSet::DataTree), &storage).await;
    let site = counted(in_tree(TreeSet::SiteTree), &storage).await;
    let about = counted(
        in_tree(TreeSet::SubtreeOf(ux_leaf(&app, "leaf.about"))),
        &storage,
    )
    .await;

    // leaf.mainMenu and leaf.settings; leaf.home and the 33 published leaves below it; leaf.about
    // and leaf.team.
    assert_eq!(data, 2);
    assert_eq!(site, 34);
    assert_eq!(about, 2);
}

#[laravel::test]
async fn ac_query_38_a_page_converts_into_the_frameworks_paginator() {
    let app = ux_app().await;
    let storage = app.storage();
    let page = articles_by_newest()
        .paginate(&storage, 2, 20)
        .await
        .expect("page 2");
    let ids: Vec<LeafId> = page.items.iter().map(|leaf| leaf.id).collect();

    let paginator: Paginator<Leaf<Article>> = app.app().scope(async move || page.into()).await;

    assert_eq!(paginator.total(), 25);
    assert_eq!(paginator.last_page(), 2);
    let items: Vec<LeafId> = paginator.items().iter().map(|leaf| leaf.id).collect();
    assert_eq!(items, ids);
    let first = paginator.url(1);
    assert!(first.starts_with("http://localhost:8000"), "{first}");
    assert!(first.contains("page=1"), "{first}");
}

#[laravel::test]
async fn a_site_a_site_context_and_a_handle_name_the_same_site() {
    let app = ux_app().await;
    let storage = app.storage();
    let registry = app.resolve::<SiteRegistry>();
    let site = registry.site("demo-nl").expect("demo-nl").clone();
    let context = SiteContext {
        site: site.clone(),
        site_group: registry.group("demo").expect("demo").clone(),
        locale: site.locale().to_owned(),
        path: "/".to_owned(),
    };
    let handle = "demo-nl".to_owned();
    let count = |query: oxleaf::query::LeafQuery<Article>| {
        let storage = storage.clone();
        async move {
            query
                .working_draft()
                .count(&storage)
                .await
                .expect("a count")
        }
    };

    let by_name = count(Leaf::<Article>::query().site("demo-nl")).await;

    assert_eq!(by_name, 2);
    assert_eq!(count(Leaf::<Article>::query().site(&handle)).await, by_name);
    assert_eq!(count(Leaf::<Article>::query().site(&site)).await, by_name);
    assert_eq!(
        count(Leaf::<Article>::query().site(&context)).await,
        by_name
    );
    let about = ux_leaf(&app, "leaf.about");
    let found = Leaf::<ux::Page>::find(&storage, &context, about)
        .await
        .expect("the lookup")
        .expect("leaf.about on demo-nl");
    assert_eq!(found.site, "demo-nl");
}

#[laravel::test]
async fn exists_tells_whether_the_query_finds_a_leaf() {
    let app = ux_app().await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");
    let old_promo = ux_leaf(&app, "leaf.oldPromo");

    let articles = Leaf::<Article>::query().site("demo-en");
    assert!(articles.clone().exists(&*storage).await.expect("exists"));
    assert!(
        !articles
            .clone()
            .ids(&[about])
            .exists(&*storage)
            .await
            .expect("an id of another content type")
    );
    assert!(
        !articles
            .working_draft()
            .ids(&[old_promo])
            .exists(&*storage)
            .await
            .expect("a leaf in the trash")
    );
    assert!(
        query::leaves()
            .site("demo-en")
            .ids(&[about])
            .exists(&*storage)
            .await
            .expect("any content type")
    );
}

#[laravel::test]
async fn first_on_an_empty_result_is_none() {
    let app = ux_app().await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");

    let first = Leaf::<Article>::query()
        .site("demo-en")
        .ids(&[about])
        .first(&storage)
        .await
        .expect("the query");

    assert!(first.is_none());
}

#[laravel::test]
async fn find_answers_none_for_a_leaf_of_another_content_type() {
    let app = ux_app().await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");

    let as_article = Leaf::<Article>::find(&storage, "demo-en", about)
        .await
        .expect("the article lookup");
    let as_page = Leaf::<ux::Page>::find(&storage, "demo-en", about)
        .await
        .expect("the page lookup")
        .expect("leaf.about is a page");

    assert!(as_article.is_none());
    assert_eq!(as_page.id, about);
    assert_eq!(as_page.variant, Variant::Live);
    assert_eq!(as_page.path, "/about");
    assert_eq!(as_page.title, as_page.fields.title);
}

#[laravel::test]
async fn ancestors_leave_out_the_data_node_and_the_leaf_itself() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let of_conf = query::ancestors(&storage, "lab-en", id("lab.conf"))
        .await
        .expect("the ancestors of lab.conf");
    let of_a = query::ancestors(&storage, "lab-en", id("lab.a"))
        .await
        .expect("the ancestors of lab.a");

    assert!(of_conf.is_empty());
    assert_eq!(summary_names(&of_a), ["lab.root", "lab.box"]);
}

#[laravel::test]
async fn paginate_ignores_limit_and_offset() {
    let app = ux_app().await;
    let storage = app.storage();

    let page = articles_by_newest()
        .limit(3)
        .offset(5)
        .paginate(&storage, 1, 20)
        .await
        .expect("a page");
    let summaries = articles_by_newest()
        .limit(3)
        .offset(5)
        .paginate_summaries(&storage, 2, 20)
        .await
        .expect("a page of summaries");

    assert_eq!(page.total, 25);
    assert_eq!(page.items.len(), 20);
    assert_eq!(name_of(page.items[0].id), "leaf.releaseNotes");
    assert_eq!(summaries.total, 25);
    assert_eq!(
        summary_names(&summaries.items),
        [
            "leaf.generated19",
            "leaf.winterSale",
            "leaf.generated20",
            "leaf.generated21",
            "leaf.generated22"
        ]
    );
}

#[laravel::test]
async fn a_typed_query_reads_only_its_content_type() {
    let app = ux_app().await;
    let storage = app.storage();

    let spec = Leaf::<Article>::query().site("demo-en").into_spec();
    let articles = storage.count(&spec).await.expect("a count");

    assert_eq!(spec.content_types, Some(vec!["article".to_owned()]));
    assert_eq!(
        articles,
        Leaf::<Article>::query()
            .site("demo-en")
            .count(&storage)
            .await
            .expect("the typed count")
    );
    assert_eq!(
        articles,
        query::leaves()
            .site("demo-en")
            .content_types(&["article"])
            .count(&storage)
            .await
            .expect("the count over any content type")
    );
}

#[laravel::test]
async fn ids_and_where_in_values_have_their_limits() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let ids = |n: usize| vec![id("lab.a"); n];

    let too_many_ids = refused_at_once(lab_drafts().ids(&ids(1_001)), &storage).await;
    let too_many_values = refused_at_once(lab_drafts().where_in("rank", 0..101), &storage).await;
    let before = storage.statements_executed();
    let counted_ids = refused(lab_drafts().ids(&ids(1_001)).count(&storage).await);
    assert_eq!(storage.statements_executed(), before);

    assert!(invalid_query(&too_many_ids), "{too_many_ids:?}");
    assert!(invalid_query(&too_many_values), "{too_many_values:?}");
    assert!(invalid_query(&counted_ids), "{counted_ids:?}");
    // At the limits the query runs, and a repeated id gives its leaf once.
    assert_eq!(
        got(lab_drafts().ids(&ids(1_000)), &storage).await,
        ["lab.a"]
    );
    assert_eq!(
        got(lab_drafts().where_in("rank", 0..100), &storage).await,
        ["lab.a", "lab.b", "lab.c", "lab.d"]
    );
}

#[laravel::test]
async fn where_rel_any_matches_any_of_the_leaves_once() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let leaves = |names: &[&str]| names.iter().map(|name| id(name)).collect::<Vec<_>>();

    let friends = got(
        lab_drafts().where_rel_any("friends", &leaves(&["lab.b", "lab.c", "lab.a"])),
        &storage,
    )
    .await;
    let owners_live = got(
        lab_published().where_rel_any("owner", &leaves(&["lab.a", "lab.b"])),
        &storage,
    )
    .await;
    let owners_draft = got(
        lab_drafts().where_rel_any("owner", &leaves(&["lab.a", "lab.b"])),
        &storage,
    )
    .await;
    let none = got(lab_drafts().where_rel_any("friends", &[]), &storage).await;

    // lab.a refers to lab.b and lab.c among its friends and is listed once.
    assert_eq!(friends, ["lab.a", "lab.d"]);
    assert_eq!(owners_live, ["lab.a", "lab.d"]);
    assert_eq!(owners_draft, ["lab.a"]);
    assert!(none.is_empty(), "{none:?}");
}

#[laravel::test]
async fn order_by_system_means_the_system_key_against_a_field_of_the_same_name() {
    let app = ux_app().await;
    let storage = app.storage();
    let drafts = || Leaf::<Article>::query().site("demo-en").working_draft();

    let by_field = summarized(drafts().order_by("-published_at"), &storage).await;
    let by_system = summarized(
        drafts().order_by_system(SystemKey::PublishedAt, true),
        &storage,
    )
    .await;

    // The field: leaf.releaseNotes is to be published on 2026-12-05, leaf.helloOxleaf was on
    // 2026-11-21.
    assert_eq!(
        summary_names(&by_field[..2]),
        ["leaf.releaseNotes", "leaf.helloOxleaf"]
    );
    // The system key: when the live version went live. leaf.releaseNotes has none and is last.
    assert_eq!(by_system.len(), 25);
    assert_eq!(name_of(by_system[0].id), "leaf.helloOxleaf");
    assert_eq!(name_of(by_system[24].id), "leaf.releaseNotes");
    assert_eq!(by_system[24].published_at, None);
    let times: Vec<laravel::time::Timestamp> = by_system[..24]
        .iter()
        .map(|summary| summary.published_at.expect("a live version"))
        .collect();
    assert!(times.windows(2).all(|pair| pair[0] >= pair[1]), "{times:?}");
    assert!(times[0] > times[1]);
    // Over any content type only system keys resolve, so the same key is the system key.
    let any = summarized(
        query::leaves()
            .site("demo-en")
            .working_draft()
            .order_by("-published_at")
            .limit(1),
        &storage,
    )
    .await;
    assert_eq!(summary_names(&any), ["leaf.helloOxleaf"]);
}

#[laravel::test]
async fn a_tree_set_naming_an_unknown_leaf_selects_nothing() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let nobody = LeafId::new();
    let drafts = || {
        query::leaves()
            .site("lab-en")
            .working_draft()
            .include_absent()
    };

    for set in [
        TreeSet::Leaf(nobody),
        TreeSet::ChildrenOf(ParentRef::Leaf(nobody)),
        TreeSet::DescendantsOf(nobody),
        TreeSet::SubtreeOf(nobody),
    ] {
        assert_eq!(counted(drafts().in_tree(set.clone()), &storage).await, 0);
        let read = summarized(drafts().in_tree(set.clone()), &storage).await;
        assert!(read.is_empty(), "{set:?}: {:?}", summary_names(&read));
    }
    assert_eq!(counted(drafts().children_of(nobody), &storage).await, 0);
    assert_eq!(counted(drafts().descendants_of(nobody), &storage).await, 0);
    let include = one_rule("lab-en", TreeSet::SubtreeOf(nobody), Vec::new(), None);
    assert_eq!(counted(drafts().within(include), &storage).await, 0);
    // An exclude that names an unknown leaf excludes nothing.
    let exclude = one_rule(
        "lab-en",
        TreeSet::SubtreeOf(id("lab.box")),
        vec![TreeSet::SubtreeOf(nobody)],
        None,
    );
    assert_eq!(
        summary_names(&summarized(drafts().within(exclude), &storage).await),
        ["lab.box", "lab.a", "lab.b", "lab.c", "lab.d"]
    );
}

#[laravel::test]
async fn leaves_without_content_types_resolve_no_index_key() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let any = || query::leaves().site("lab-en").working_draft();
    let unknown = |error: &StorageError, key: &str| {
        matches!(
            error,
            StorageError::Query(QueryError::UnknownField { field, .. }) if field == key
        )
    };

    let refusals = [
        (
            refused_at_once(any().where_eq("rank", 3), &storage).await,
            "rank",
        ),
        (
            refused_at_once(any().where_in("kind", ["a"]), &storage).await,
            "kind",
        ),
        (
            refused_at_once(any().where_null("seen_at"), &storage).await,
            "seen_at",
        ),
        (
            refused_at_once(any().order_by("rank"), &storage).await,
            "rank",
        ),
        (
            refused_at_once(any().order_by("owner"), &storage).await,
            "owner",
        ),
        (
            refused_at_once(any().where_rel("owner", id("lab.b")), &storage).await,
            "owner",
        ),
        (
            refused_at_once(
                any().where_asset("picture", lab::asset("lab.asset1")),
                &storage,
            )
            .await,
            "picture",
        ),
    ];
    for (error, key) in &refusals {
        assert!(unknown(error, key), "{key}: {error:?}");
    }
    // With the content types the keys resolve.
    let items = || any().content_types(&["item"]);
    assert_eq!(got(items().where_eq("rank", 3), &storage).await, ["lab.a"]);
    assert_eq!(
        got(items().where_rel("owner", id("lab.b")), &storage).await,
        ["lab.a"]
    );
    assert_eq!(
        got(items().order_by("owner"), &storage).await,
        ["lab.a", "lab.b", "lab.c", "lab.d"]
    );
    // Over two content types the key must be indexed in each.
    let both = refused_at_once(
        any()
            .content_types(&["item", "datum"])
            .where_eq("code", "A-1"),
        &storage,
    )
    .await;
    assert_eq!(
        both,
        StorageError::Query(QueryError::UnknownField {
            field: "code".to_owned(),
            content_type: "datum".to_owned(),
        })
    );
    // A system key and a reference anywhere name no field. The title keys, descending: `root`,
    // `echo two`, `config`, `charlie`, `bravo`, `box`, `alpha`.
    assert_eq!(
        got(any().order_by("-title"), &storage).await,
        [
            "lab.root", "lab.d", "lab.conf", "lab.c", "lab.b", "lab.box", "lab.a"
        ]
    );
    assert_eq!(
        got(any().references_leaf(id("lab.d")), &storage).await,
        ["lab.a"]
    );
}

#[laravel::test]
async fn ac_query_02_a_trashed_leaf_is_counted_in_neither_variant() {
    let app = ux_app().await;
    let storage = app.storage();

    let live = Leaf::<Article>::query()
        .site("demo-en")
        .count(&storage)
        .await
        .expect("the live count");
    let drafts = Leaf::<Article>::query()
        .site("demo-en")
        .working_draft()
        .count(&storage)
        .await
        .expect("the draft count");

    assert_eq!((live, drafts), (24, 25));
}

#[laravel::test]
async fn ac_query_39_children_of_any_is_one_tree_set_of_direct_children() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let root = id("lab.root");
    let folder = id("lab.box");
    let all = || query::leaves().site("lab-en").order_by("title");
    assert_eq!(counted(all().children_of_any(&[]), &storage).await, 0);
    assert_eq!(
        got(all().children_of_any(&[root]), &storage).await,
        ["lab.box"]
    );
    assert_eq!(
        got(
            all().children_of_any(&[folder, folder, LeafId::new()]),
            &storage
        )
        .await,
        got(all().children_of(folder), &storage).await
    );
    let both = [folder, root];
    let before = storage.statements_executed();
    let rows = summarized(all().children_of_any(&both), &storage).await;
    assert_eq!(storage.statements_executed() - before, 1);
    assert_eq!(summary_names(&rows), ["lab.a", "lab.box", "lab.b", "lab.d"]);
    assert_eq!(
        got(all().children_of_any(&both).children_of(root), &storage).await,
        ["lab.box"]
    );
    assert_eq!(
        counted(all().children_of(root).children_of_any(&both), &storage).await,
        4
    );
    assert_eq!(
        counted(
            all().children_of_any(&both).in_tree(TreeSet::DataTree),
            &storage
        )
        .await,
        1
    );
    app.seed()
        .trash_leaf("lab.box", oxleaf::testing::seed::By::System)
        .await;
    assert_eq!(
        counted(all().working_draft().children_of_any(&both), &storage).await,
        0
    );
}

#[laravel::test]
async fn ac_query_40_parent_sets_intersect_scopes_before_ordering_and_pagination() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let parents = [id("lab.root"), id("lab.box")];
    let scope = one_rule(
        "lab-en",
        TreeSet::SubtreeOf(id("lab.box")),
        vec![TreeSet::Leaf(id("lab.a"))],
        None,
    );
    let base = lab_drafts().where_gte("rank", 2.0).order_by("-rank");
    for q in [
        base.clone().within(scope.clone()).children_of_any(&parents),
        base.clone().children_of_any(&parents).within(scope.clone()),
    ] {
        assert_eq!(counted(q.clone(), &storage).await, 2);
        let page = q.paginate(&storage, 2, 1).await.unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(names(&page.items), ["lab.c"]);
    }
    assert_eq!(
        counted(
            lab_drafts()
                .site("lab-nl")
                .within(scope)
                .children_of_any(&parents),
            &storage
        )
        .await,
        0
    );
}

#[laravel::test]
async fn ac_query_41_the_parent_limit_precedes_sql_and_counts_duplicate_ids() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let ids = vec![id("lab.box"); 1001];
    assert_eq!(
        counted(lab_published().children_of_any(&ids[..1000]), &storage).await,
        3
    );
    let scope = one_rule("lab-en", TreeSet::ChildrenOfAny(ids.clone()), vec![], None);
    assert!(invalid_query(
        &refused_at_once(lab_drafts().within(scope), &storage).await
    ));
    let query = lab_drafts().children_of_any(&ids);
    assert!(invalid_query(
        &refused_at_once(query.clone(), &storage).await
    ));
    let before = storage.statements_executed();
    assert!(invalid_query(&refused(query.count(&storage).await)));
    assert_eq!(storage.statements_executed(), before);
}

#[laravel::test]
async fn ac_query_42_all_predicates_apply_to_one_visible_child_on_the_same_site() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let folders = || Leaf::<Folder>::query().site("lab-en");
    let ranked = || folders().where_has_children::<Item>(|q| q.where_gt("rank", 4.0));
    assert_eq!(counted(ranked(), &storage).await, 0);
    assert_eq!(got(ranked().working_draft(), &storage).await, ["lab.box"]);
    let separate = folders()
        .where_has_children::<Item>(|q| q.where_eq("code", "B-2"))
        .where_has_children::<Item>(|q| q.where_eq("flag", true));
    assert_eq!(counted(separate, &storage).await, 1);
    let split =
        folders().where_has_children::<Item>(|q| q.where_eq("code", "B-2").where_eq("flag", true));
    assert_eq!(counted(split, &storage).await, 0);
    let same = folders()
        .where_has_children::<Item>(|q| q.where_eq("code", "A-1").where_rel("owner", id("lab.b")));
    assert_eq!(got(same.clone(), &storage).await, ["lab.box"]);
    assert_eq!(
        counted(same.clone().site("lab-nl").working_draft(), &storage).await,
        0
    );
    let hidden = one_rule(
        "lab-en",
        TreeSet::SiteTree,
        vec![TreeSet::Leaf(id("lab.a"))],
        None,
    );
    assert_eq!(counted(same.clone().within(hidden), &storage).await, 0);
    app.seed()
        .trash_leaf("lab.a", oxleaf::testing::seed::By::System)
        .await;
    assert_eq!(counted(same, &storage).await, 0);
}

#[laravel::test]
async fn ac_query_43_child_existence_preserves_parent_order_and_totals() {
    use crate::schemas::owned::{self, Product, Variant};
    use oxleaf::testing::seed::By;

    let app = owned::build().await;
    let storage = app.storage();
    let mut seed = app.seed();
    for (name, parent) in [("green", "owned.chair"), ("blue", "owned.table")] {
        seed.leaf(
            name,
            "variant",
            Some(parent),
            "shop-en",
            name,
            json!({ "title": name }),
            By::System,
        )
        .await;
        seed.publish(name, "shop-en", By::System).await;
    }
    // This would take the first slot if children were checked after pagination.
    seed.leaf(
        "empty",
        "product",
        Some("owned.home"),
        "shop-en",
        "empty",
        json!({ "title": "Wardrobe" }),
        By::System,
    )
    .await;
    seed.publish("empty", "shop-en", By::System).await;
    let variants = Leaf::<Variant>::query()
        .site("shop-en")
        .children_of_any(&[owned::id("owned.table"), owned::id("owned.chair")])
        .order_by("title")
        .paginate(&storage, 2, 1)
        .await
        .unwrap();
    assert_eq!(variants.total, 3);
    assert_eq!(variants.items[0].id, owned::id("green"));
    let parents = Leaf::<Product>::query()
        .site("shop-en")
        .order_by("-title")
        .where_has_children::<Variant>(|q| q);
    assert_eq!(counted(parents.clone(), &storage).await, 2);
    let page = parents
        .clone()
        .paginate_summaries(&storage, 2, 1)
        .await
        .unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items[0].id, owned::id("owned.chair"));
    assert_eq!(
        counted(parents.ids(&[owned::id("owned.table")]), &storage).await,
        1
    );
}

#[laravel::test]
async fn ac_query_44_child_filters_are_checked_against_the_child_before_sql() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let folders = || Leaf::<Folder>::query().site("lab-en");
    let bad = folders().where_has_children::<Item>(|q| q.where_eq("note", "hello"));
    assert!(matches!(refused_at_once(bad, &storage).await,
        StorageError::Query(QueryError::NotIndexed {content_type, field}) if content_type == "item" && field == "note"));
    let bad = folders().where_has_children::<Item>(|q| q.where_eq("rank", true));
    assert!(matches!(
        refused_at_once(bad, &storage).await,
        StorageError::Query(QueryError::TypeMismatch { .. })
    ));
    let too_many = folders().where_has_children::<Item>(|q| q.where_in("rank", [1.0; 101]));
    assert!(invalid_query(&refused_at_once(too_many, &storage).await));
    let bad = folders().where_has_children::<Article>(|q| q);
    assert!(matches!(
        refused_at_once(bad, &storage).await,
        StorageError::UnknownContentType { .. }
    ));
}
