//! FTS: admin search: storage's own tokens, the query syntax, the match tiers and the search read
//! contract, `StorageRead::search_leaves` and `search_assets`.
//!
//! The tests whose names start with `ac_` are the checks of their ACs. The others test what the
//! ACs stand on; they carry no AC ID. Every test runs on both databases.

use std::collections::BTreeSet;

use oxleaf::editorial::Status;
use oxleaf::id::LeafId;
use oxleaf::query::{QueryError, ReadScope, TreeSet};
use oxleaf::search::{self, AssetProfile, AssetSearch, LeafHit, LeafSearch, MatchTier, SearchPage};
use oxleaf::storage::{
    DraftWrite, LocalizationState, ParentRef, Stamp, StampActor, StampNames, StampSource,
    StorageError, StorageRead, Tx, Variant,
};
use oxleaf::testing::{FIXTURE_NOW, TestApp};
use serde_json::json;

use crate::query::{at, name_of, one_rule, ux_app, ux_leaf};
use crate::schemas::lab::{self, id};

/// A leaf search with `ReadScope::all()`, no content types, no placeholders, `limit` 50 and no
/// offset.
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

/// The page of a search that must succeed.
async fn page(read: &dyn StorageRead, spec: &LeafSearch) -> SearchPage<LeafHit> {
    read.search_leaves(spec)
        .await
        .unwrap_or_else(|error| panic!("{spec:?}: {error}"))
}

/// A hit as (leaf name, site, tier).
type Hit = (String, String, MatchTier);

fn hit(name: &str, site: &str, tier: MatchTier) -> Hit {
    (name.to_owned(), site.to_owned(), tier)
}

/// The hits of a page, in rank order.
fn hits_of(page: &SearchPage<LeafHit>) -> Vec<Hit> {
    page.items
        .iter()
        .map(|hit| (name_of(hit.leaf.id), hit.leaf.site.clone(), hit.tier))
        .collect()
}

/// The titles of the hits of a page, in rank order.
fn titles(page: &SearchPage<LeafHit>) -> Vec<&str> {
    page.items
        .iter()
        .map(|hit| hit.leaf.title.as_str())
        .collect()
}

/// The hits of a search that must succeed, and its total.
async fn hits(read: &dyn StorageRead, spec: &LeafSearch) -> (Vec<Hit>, u64) {
    let page = page(read, spec).await;
    (hits_of(&page), page.total)
}

/// The error of a search that must fail.
async fn refused(read: &dyn StorageRead, spec: &LeafSearch) -> StorageError {
    match read.search_leaves(spec).await {
        Ok(page) => panic!("{spec:?} found {:?}", hits_of(&page)),
        Err(error) => error,
    }
}

fn invalid_query(error: &StorageError) -> bool {
    matches!(error, StorageError::Query(QueryError::InvalidQuery { .. }))
}

/// A stamp of the system from the CLI at a time.
fn stamp_at(time: &str) -> Stamp {
    Stamp {
        actor: StampActor::System,
        source: StampSource::Cli,
        at: at(time),
        names: StampNames::default(),
    }
}

/// Writes the working draft of a leaf on a site in `tx` with a new title, unchecked: the stored
/// working draft with only `title` changed.
async fn retitle(tx: &mut Tx, leaf: LeafId, site: &str, title: &str, stamp: Stamp) {
    let stored = tx
        .load(leaf, site, Variant::Draft)
        .await
        .expect("loaded")
        .expect("a working draft");
    let mut document = stored.document;
    document.fields.insert("title".to_owned(), json!(title));
    tx.write_draft(
        leaf,
        site,
        DraftWrite {
            expected: None,
            document,
            stamp,
        },
    )
    .await
    .expect("the working draft written");
}

/// Retitles the working draft of a `Lab/base` leaf on `lab-en` with a stamp at `time`, and
/// commits.
async fn retitle_lab(app: &TestApp, leaf: &str, title: &str, time: &str) {
    let storage = app.storage();
    let mut tx = storage.begin().await.expect("a transaction");
    retitle(&mut tx, id(leaf), "lab-en", title, stamp_at(time)).await;
    tx.commit().await.expect("committed");
}

/// The names of `leaf.generated01` to `leaf.generated22`.
fn generated() -> BTreeSet<String> {
    (1..=22).map(|n| format!("leaf.generated{n:02}")).collect()
}

#[test]
fn ac_fts_01_tokens_lowercase_fold_and_split_a_text() {
    let cases: [(&str, &[&str]); 10] = [
        ("Hello Oxleaf", &["hello", "oxleaf"]),
        ("hero-mountains.jpg", &["hero", "mountains", "jpg"]),
        ("Categorieën", &["categorieen"]),
        ("Release notes 0.1", &["release", "notes", "0", "1"]),
        ("Straße & Søn", &["strasse", "son"]),
        ("ada@oxleaf.test", &["ada", "oxleaf", "test"]),
        ("İstanbul", &["istanbul"]),
        ("ﬁne x²", &["fine", "x2"]),
        ("Привет, мир!", &["привет", "мир"]),
        ("   ", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(search::tokens(text), expected, "{text:?}");
    }
    assert_eq!(search::key("  Écho—TWO "), "echo two");
}

#[laravel::test]
async fn ac_fts_02_a_prefix_of_the_title_key_finds_every_generated_article() {
    let app = ux_app().await;
    let storage = app.storage();

    let (found, total) = hits(&*storage, &search("gener", &["demo-en"])).await;

    assert_eq!(total, 22);
    assert_eq!(found.len(), 22, "{found:?}");
    for (name, site, tier) in &found {
        assert!(generated().contains(name), "{name}");
        assert_eq!(site, "demo-en", "{name}");
        assert_eq!(*tier, MatchTier::Prefix, "{name}");
    }
    let names: BTreeSet<String> = found.into_iter().map(|(name, _, _)| name).collect();
    assert_eq!(names, generated());
}

#[laravel::test]
async fn ac_fts_03_every_query_token_in_the_title_is_the_title_tier() {
    let app = ux_app().await;
    let storage = app.storage();

    let (found, total) = hits(&*storage, &search("generated 07", &["demo-en"])).await;

    assert_eq!(
        found,
        [hit("leaf.generated07", "demo-en", MatchTier::Title)]
    );
    assert_eq!(total, 1);
}

#[laravel::test]
async fn ac_fts_04_the_title_key_decides_exact_prefix_and_title() {
    let app = ux_app().await;
    let storage = app.storage();

    for (q, tier) in [
        ("hello oxleaf", MatchTier::Exact),
        ("hello", MatchTier::Prefix),
        ("oxleaf hello", MatchTier::Title),
    ] {
        let (found, total) = hits(&*storage, &search(q, &["demo-en"])).await;
        assert_eq!(found, [hit("leaf.helloOxleaf", "demo-en", tier)], "{q}");
        assert_eq!(total, 1, "{q}");
    }
}

#[laravel::test]
async fn ac_fts_05_a_search_over_several_sites_ranks_by_tier_and_stays_on_its_sites() {
    let app = ux_app().await;
    let storage = app.storage();

    let all = page(
        &*storage,
        &search("brand", &["demo-en", "demo-nl", "brand-b-en"]),
    )
    .await;
    let (english, total) = hits(&*storage, &search("brand", &["demo-en"])).await;

    assert_eq!(
        hits_of(&all),
        [
            hit("leaf.bHome", "brand-b-en", MatchTier::Prefix),
            hit("leaf.bAbout", "brand-b-en", MatchTier::Title),
        ]
    );
    assert_eq!(titles(&all), ["Brand B home", "About Brand B"]);
    assert_eq!(all.total, 2);
    assert!(english.is_empty(), "{english:?}");
    assert_eq!(total, 0);
}

#[laravel::test]
async fn ac_fts_06_a_hit_is_the_working_draft_summary() {
    let app = ux_app().await;
    let storage = app.storage();

    let found = page(&*storage, &search("release", &["demo-en"])).await;

    let names: Vec<String> = hits_of(&found).into_iter().map(|(name, ..)| name).collect();
    assert_eq!(names, ["leaf.releaseNotes"]);
    assert_eq!(found.total, 1);
    let summary = &found.items[0].leaf;
    assert_eq!(summary.status, Status::Draft);
    assert_eq!(summary.path.as_deref(), Some("/news/release-notes-0-1"));
}

#[laravel::test]
async fn ac_fts_07_case_and_diacritics_do_not_matter_and_the_working_draft_title_counts() {
    let app = lab::base_app().await;
    let storage = app.storage();

    for (q, tier) in [
        ("two", MatchTier::Title),
        ("écho", MatchTier::Prefix),
        ("ECHO", MatchTier::Prefix),
    ] {
        let (found, total) = hits(&*storage, &search(q, &["lab-en"])).await;
        assert_eq!(found, [hit("lab.d", "lab-en", tier)], "{q}");
        assert_eq!(total, 1, "{q}");
    }
}

#[laravel::test]
async fn ac_fts_09_a_leaf_that_matches_on_two_sites_is_a_hit_per_site_in_site_order() {
    let app = ux_app().await;
    let storage = app.storage();

    let found = page(&*storage, &search("winter", &["demo-en", "demo-nl"])).await;

    assert_eq!(
        hits_of(&found),
        [
            hit("leaf.winterSale", "demo-en", MatchTier::Prefix),
            hit("leaf.winterSale", "demo-nl", MatchTier::Prefix),
        ]
    );
    assert_eq!(titles(&found), ["Winter sale", "Winteractie"]);
    assert_eq!(found.total, 2);
}

#[laravel::test]
async fn ac_fts_10_placeholders_match_by_their_display_title_only_with_include_absent() {
    let app = ux_app().await;
    let storage = app.storage();
    let mut spec = search("release", &["demo-nl"]);

    let without = page(&*storage, &spec).await;
    spec.include_absent = true;
    let with = page(&*storage, &spec).await;

    assert!(without.items.is_empty(), "{:?}", hits_of(&without));
    assert_eq!(without.total, 0);
    let names: Vec<String> = hits_of(&with).into_iter().map(|(name, ..)| name).collect();
    assert_eq!(names, ["leaf.releaseNotes"]);
    assert_eq!(with.total, 1);
    let summary = &with.items[0].leaf;
    assert_eq!(summary.site, "demo-nl");
    assert_eq!(summary.state, LocalizationState::Absent);
    assert_eq!(summary.path, None);
    assert_eq!(summary.title, "Release notes 0.1");
}

#[laravel::test]
async fn ac_fts_11_a_read_scope_restricts_the_hits_and_the_total_in_the_statement() {
    let app = ux_app().await;
    let storage = app.storage();
    let scope = one_rule(
        "demo-en",
        TreeSet::ChildrenOf(ParentRef::Leaf(ux_leaf(&app, "leaf.news"))),
        Vec::new(),
        Some(&["article"]),
    );
    let scoped = |q: &str| LeafSearch {
        scope: scope.clone(),
        ..search(q, &["demo-en"])
    };

    let about_in_scope = page(&*storage, &scoped("about")).await;
    let (about, _) = hits(&*storage, &search("about", &["demo-en"])).await;
    let generated_page = page(
        &*storage,
        &LeafSearch {
            limit: 8,
            ..scoped("generated")
        },
    )
    .await;

    assert!(
        about_in_scope.items.is_empty(),
        "{:?}",
        hits_of(&about_in_scope)
    );
    assert_eq!(about_in_scope.total, 0);
    assert!(
        about.iter().any(|(name, ..)| name == "leaf.about"),
        "{about:?}"
    );
    assert_eq!(generated_page.items.len(), 8);
    assert_eq!(generated_page.total, 22);
    for (name, ..) in hits_of(&generated_page) {
        assert!(generated().contains(&name), "{name}");
    }
}

#[laravel::test]
async fn ac_fts_12_indexed_text_matches_in_the_text_tier_and_text_that_is_not_indexed_never() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let (quick, quick_total) = hits(&*storage, &search("quick", &["lab-en"])).await;
    let (hidden, hidden_total) = hits(&*storage, &search("hidden", &["lab-en"])).await;
    let (alpha_lab, alpha_lab_total) = hits(&*storage, &search("alpha lab", &["lab-en"])).await;

    assert_eq!(quick, [hit("lab.a", "lab-en", MatchTier::Text)]);
    assert_eq!(quick_total, 1);
    assert!(hidden.is_empty(), "{hidden:?}");
    assert_eq!(hidden_total, 0);
    assert_eq!(alpha_lab, [hit("lab.a", "lab-en", MatchTier::Text)]);
    assert_eq!(alpha_lab_total, 1);
}

#[laravel::test]
async fn ac_fts_13_operators_are_ordinary_tokens_and_punctuation_separates() {
    let app = ux_app().await;
    let storage = app.storage();

    let (or, or_total) = hits(&*storage, &search("hello OR zzz", &["demo-en"])).await;
    let (quoted, quoted_total) = hits(&*storage, &search("\"hello\" -oxleaf*", &["demo-en"])).await;

    assert!(or.is_empty(), "{or:?}");
    assert_eq!(or_total, 0);
    let names: Vec<String> = quoted.into_iter().map(|(name, ..)| name).collect();
    assert_eq!(names, ["leaf.helloOxleaf"]);
    assert_eq!(quoted_total, 1);
}

#[laravel::test]
async fn ac_fts_14_a_query_without_tokens_finds_nothing_and_executes_no_statement() {
    let app = ux_app().await;
    let storage = app.storage();
    let before = storage.statements_executed();

    let empty = page(&*storage, &search("", &["demo-en"])).await;
    let punctuation = page(&*storage, &search("!!! --", &["demo-en"])).await;
    let mut assets = Vec::new();
    for profile in [AssetProfile::Palette, AssetProfile::Library] {
        let found = storage
            .search_assets(&AssetSearch {
                q: String::new(),
                profile,
                limit: None,
            })
            .await
            .unwrap_or_else(|error| panic!("{profile:?}: {error}"));
        assets.push(found);
    }

    assert_eq!(storage.statements_executed(), before);
    for found in [&empty, &punctuation] {
        assert!(found.items.is_empty(), "{:?}", hits_of(found));
        assert_eq!(found.total, 0);
    }
    for found in assets {
        assert!(found.is_empty(), "{found:?}");
    }
}

#[laravel::test]
async fn ac_fts_15_a_long_query_is_cut_to_its_tokens_and_the_limits_are_refused() {
    let app = ux_app().await;
    let storage = app.storage();

    let longest = page(&*storage, &search(&"a".repeat(200), &["demo-en"])).await;
    let too_long = refused(&*storage, &search(&"a".repeat(201), &["demo-en"])).await;
    let no_limit = refused(
        &*storage,
        &LeafSearch {
            limit: 0,
            ..search("hello", &["demo-en"])
        },
    )
    .await;

    assert!(longest.items.is_empty(), "{:?}", hits_of(&longest));
    assert_eq!(longest.total, 0);
    assert!(invalid_query(&too_long), "{too_long:?}");
    assert!(invalid_query(&no_limit), "{no_limit:?}");
}

#[laravel::test]
async fn ac_fts_19_a_search_through_the_tx_reads_its_own_working_draft() {
    let app = ux_app().await;
    let storage = app.storage();
    let about = ux_leaf(&app, "leaf.about");

    let mut tx = storage.begin().await.expect("a transaction");
    retitle(
        &mut tx,
        about,
        "demo-en",
        "Zebra crossing",
        stamp_at(FIXTURE_NOW),
    )
    .await;
    let (zebra, zebra_total) = hits(&tx, &search("zebra", &["demo-en"])).await;
    let (about_hits, _) = hits(&tx, &search("about", &["demo-en"])).await;
    tx.rollback().await.expect("rolled back");

    assert_eq!(zebra, [hit("leaf.about", "demo-en", MatchTier::Prefix)]);
    assert_eq!(zebra_total, 1);
    assert!(
        !about_hits.iter().any(|(name, ..)| name == "leaf.about"),
        "{about_hits:?}"
    );
}

#[laravel::test]
async fn ac_fts_20_the_newer_working_draft_ranks_first_within_a_tier() {
    let app = lab::base_app().await;
    retitle_lab(&app, "lab.b", "Alp two", "2026-12-01T12:05:00Z").await;
    let storage = app.storage();

    let (found, total) = hits(&*storage, &search("al", &["lab-en"])).await;

    assert_eq!(
        found,
        [
            hit("lab.b", "lab-en", MatchTier::Prefix),
            hit("lab.a", "lab-en", MatchTier::Prefix),
        ]
    );
    assert_eq!(total, 2);
}

#[laravel::test]
async fn ac_fts_21_a_cyrillic_title_is_found_by_prefix_and_in_another_case() {
    let app = lab::base_app().await;
    retitle_lab(&app, "lab.c", "Привет мир", FIXTURE_NOW).await;
    let storage = app.storage();

    for (q, tier) in [("прив", MatchTier::Prefix), ("МИР", MatchTier::Title)] {
        let (found, total) = hits(&*storage, &search(q, &["lab-en"])).await;
        assert_eq!(found, [hit("lab.c", "lab-en", tier)], "{q}");
        assert_eq!(total, 1, "{q}");
    }
}

#[laravel::test]
async fn ac_fts_22_a_placeholder_follows_the_title_on_its_fallback_site() {
    let app = lab::base_app().await;
    retitle_lab(&app, "lab.b", "Bravissimo", FIXTURE_NOW).await;
    let storage = app.storage();

    let found = page(
        &*storage,
        &LeafSearch {
            include_absent: true,
            ..search("bravissimo", &["lab-nl"])
        },
    )
    .await;

    let names: Vec<(String, String)> = hits_of(&found)
        .into_iter()
        .map(|(name, site, _)| (name, site))
        .collect();
    assert_eq!(names, [("lab.b".to_owned(), "lab-nl".to_owned())]);
    assert_eq!(found.total, 1);
    let summary = &found.items[0].leaf;
    assert_eq!(summary.state, LocalizationState::Absent);
    assert_eq!(summary.title_site, "lab-en");
    assert_eq!(summary.title, "Bravissimo");
}

#[laravel::test]
async fn ac_fts_23_a_diaeresis_matches_exactly_with_and_without_it() {
    let app = ux_app().await;
    let storage = app.storage();

    for q in ["categorieën", "categorieen"] {
        let found = page(&*storage, &search(q, &["demo-nl"])).await;
        assert_eq!(
            hits_of(&found),
            [hit("leaf.categories", "demo-nl", MatchTier::Exact)],
            "{q}"
        );
        assert_eq!(titles(&found), ["Categorieën"], "{q}");
        assert_eq!(found.total, 1, "{q}");
    }
}

#[laravel::test]
async fn an_unknown_site_is_refused() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let error = refused(&*storage, &search("alpha", &["lab-en", "nowhere"])).await;

    assert!(
        matches!(&error, StorageError::UnknownSite { site } if site == "nowhere"),
        "{error:?}"
    );
}

#[laravel::test]
async fn no_sites_give_an_empty_result() {
    let app = lab::base_app().await;
    let storage = app.storage();

    let found = page(&*storage, &search("alpha", &[])).await;

    assert!(found.items.is_empty(), "{:?}", hits_of(&found));
    assert_eq!(found.total, 0);
}

#[laravel::test]
async fn only_the_first_16_tokens_of_a_query_are_used() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let alphas = |n: usize| "alpha ".repeat(n);

    // The 16th token must match; a 17th is left out.
    let (sixteenth, _) = hits(
        &*storage,
        &search(&format!("{}zzz", alphas(15)), &["lab-en"]),
    )
    .await;
    let (seventeenth, total) = hits(
        &*storage,
        &search(&format!("{}zzz", alphas(16)), &["lab-en"]),
    )
    .await;

    assert!(sixteenth.is_empty(), "{sixteenth:?}");
    assert_eq!(seventeenth, [hit("lab.a", "lab-en", MatchTier::Title)]);
    assert_eq!(total, 1);
}

#[laravel::test]
async fn content_types_narrow_the_hits() {
    let app = lab::base_app().await;
    let storage = app.storage();
    let of = |types: Option<&[&str]>| LeafSearch {
        content_types: types.map(|types| types.iter().map(|t| (*t).to_owned()).collect()),
        ..search("b", &["lab-en"])
    };

    let (all, _) = hits(&*storage, &of(None)).await;
    let (items, items_total) = hits(&*storage, &of(Some(&["item"]))).await;
    let (folders, folders_total) = hits(&*storage, &of(Some(&["folder"]))).await;
    let (data, data_total) = hits(&*storage, &of(Some(&["datum"]))).await;

    assert_eq!(
        all,
        [
            hit("lab.box", "lab-en", MatchTier::Prefix),
            hit("lab.b", "lab-en", MatchTier::Prefix),
            hit("lab.a", "lab-en", MatchTier::Text),
        ]
    );
    assert_eq!(
        items,
        [
            hit("lab.b", "lab-en", MatchTier::Prefix),
            hit("lab.a", "lab-en", MatchTier::Text),
        ]
    );
    assert_eq!(items_total, 2);
    assert_eq!(folders, [hit("lab.box", "lab-en", MatchTier::Prefix)]);
    assert_eq!(folders_total, 1);
    assert!(data.is_empty(), "{data:?}");
    assert_eq!(data_total, 0);
}

#[laravel::test]
async fn offset_pages_through_a_ranked_result_without_gaps_or_repeats() {
    let app = ux_app().await;
    let storage = app.storage();
    let (whole, _) = hits(&*storage, &search("generated", &["demo-en"])).await;
    assert_eq!(whole.len(), 22);

    let mut paged = Vec::new();
    for offset in (0..25).step_by(5) {
        let spec = LeafSearch {
            limit: 5,
            offset,
            ..search("generated", &["demo-en"])
        };
        let (found, total) = hits(&*storage, &spec).await;
        assert_eq!(total, 22, "offset {offset}");
        assert_eq!(
            found.len(),
            if offset == 20 { 2 } else { 5 },
            "offset {offset}"
        );
        paged.extend(found);
    }
    let beyond = page(
        &*storage,
        &LeafSearch {
            limit: 5,
            offset: 25,
            ..search("generated", &["demo-en"])
        },
    )
    .await;

    assert_eq!(paged, whole);
    assert!(beyond.items.is_empty());
    assert_eq!(beyond.total, 22);
}

#[laravel::test]
async fn a_leaf_in_the_trash_is_not_found() {
    // The fixture's trashed leaf keeps its search document; the read leaves it out.
    let app = ux_app().await;
    let storage = app.storage();
    let old_promo = ux_leaf(&app, "leaf.oldPromo");
    let head = storage
        .head(old_promo, "demo-en")
        .await
        .expect("read")
        .expect("a localization");
    let documents = app
        .database()
        .query(
            "SELECT title_key FROM oxleaf_search_docs WHERE leaf_id = $1 AND site = $2",
            &[json!(old_promo.to_string()), json!("demo-en")],
        )
        .await;
    assert!(head.trashed_in.is_some());
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0]["title_key"], "old promo");

    let (found, total) = hits(&*storage, &search("old promo", &["demo-en", "demo-nl"])).await;
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(total, 0);

    // A leaf trashed in a transaction is gone from a search through it.
    let app = lab::base_app().await;
    let storage = app.storage();
    let (before, _) = hits(&*storage, &search("charlie", &["lab-en"])).await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.trash(id("lab.c"), lab::stamp()).await.expect("trashed");
    let (in_tx, in_tx_total) = hits(&tx, &search("charlie", &["lab-en"])).await;
    tx.rollback().await.expect("rolled back");

    assert_eq!(before, [hit("lab.c", "lab-en", MatchTier::Exact)]);
    assert!(in_tx.is_empty(), "{in_tx:?}");
    assert_eq!(in_tx_total, 0);
}

/// The fixture names of the assets an asset search returns, in rank order.
async fn asset_hits(
    read: &dyn StorageRead,
    app: &TestApp,
    q: &str,
    profile: AssetProfile,
) -> Vec<String> {
    let names = [
        "asset.heroMountains",
        "asset.teamAda",
        "asset.office",
        "asset.unusedBanner",
        "asset.priceList",
    ];
    read.search_assets(&AssetSearch {
        q: q.to_owned(),
        profile,
        limit: None,
    })
    .await
    .unwrap_or_else(|error| panic!("{q}: {error}"))
    .into_iter()
    .map(|hit| {
        names
            .iter()
            .find(|name| app.id(name) == hit.asset.as_uuid())
            .map_or_else(|| hit.asset.to_string(), |name| (*name).to_owned())
    })
    .collect()
}

#[laravel::test]
async fn ac_fts_16_the_palette_matches_filenames_and_folders_only() {
    let app = TestApp::fixture(oxleaf::testing::Fixture::Ux).await;
    let storage = app.storage();

    let mountains = asset_hits(&*storage, &app, "mountains", AssetProfile::Palette).await;
    let team = asset_hits(&*storage, &app, "team", AssetProfile::Palette).await;
    let bergen = asset_hits(&*storage, &app, "bergen", AssetProfile::Palette).await;

    assert_eq!(mountains, ["asset.heroMountains"]);
    assert_eq!(team, ["asset.teamAda"]);
    assert!(bergen.is_empty(), "{bergen:?}");
}

#[laravel::test]
async fn ac_fts_18_an_asset_document_is_removed_and_put_again_with_new_fields() {
    let app = TestApp::fixture(oxleaf::testing::Fixture::Ux).await;
    let storage = app.storage();
    let office = oxleaf::id::AssetId::from_uuid(app.id("asset.office")).expect("never nil");

    let mut tx = storage.begin().await.expect("a transaction");
    tx.remove_asset_doc(office).await.expect("removed");
    tx.commit().await.expect("committed");
    let removed = asset_hits(&*storage, &app, "office", AssetProfile::Library).await;
    let mut tx = storage.begin().await.expect("a transaction");
    tx.put_asset_doc(search::AssetSearchDoc {
        asset: office,
        filename: "desk.png".to_owned(),
        folder: "furniture".to_owned(),
        texts: vec!["Standing desk".to_owned()],
        updated_at: at(FIXTURE_NOW),
    })
    .await
    .expect("put");
    tx.commit().await.expect("committed");
    let palette = asset_hits(&*storage, &app, "furn", AssetProfile::Palette).await;
    let standing = asset_hits(&*storage, &app, "standing", AssetProfile::Library).await;
    let library = asset_hits(&*storage, &app, "furn", AssetProfile::Library).await;

    assert!(removed.is_empty(), "{removed:?}");
    assert_eq!(palette, ["asset.office"]);
    assert_eq!(standing, ["asset.office"]);
    assert!(library.is_empty(), "{library:?}");
}

#[laravel::test]
async fn ac_fts_08_a_leaf_in_the_trash_is_never_found() {
    let app = ux_app().await;
    let storage = app.storage();

    let (found, total) = hits(&*storage, &search("old promo", &["demo-en", "demo-nl"])).await;

    assert_eq!(total, 0, "{found:?}");
}

#[laravel::test]
async fn ac_fts_17_the_library_search_reads_alt_texts_and_leaves_out_the_trash() {
    let app = TestApp::fixture(oxleaf::testing::Fixture::Ux).await;
    let storage = app.storage();

    let bergen = asset_hits(&*storage, &app, "bergen", AssetProfile::Library).await;
    let portrait = asset_hits(&*storage, &app, "portrait", AssetProfile::Library).await;
    let team = asset_hits(&*storage, &app, "team", AssetProfile::Library).await;
    let old = asset_hits(&*storage, &app, "old", AssetProfile::Library).await;

    assert_eq!(bergen, ["asset.heroMountains"]);
    assert_eq!(portrait, ["asset.teamAda"]);
    assert!(team.is_empty(), "{team:?}");
    assert!(old.is_empty(), "{old:?}");
}
