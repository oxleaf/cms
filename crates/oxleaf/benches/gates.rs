//! The benchmark gates of the beta, measured on the `bench-10k` seed on SQLite and on Postgres.
//!
//! Run through `pnpm harness bench`, which calls
//! `cargo bench --locked --workspace --features <HARNESS_FEATURES> -- --db <db>` once per
//! database. A gate is registered here, in the order of the gate table, once the module it
//! measures exists. Every benchmark runs on the app `bench::app` builds and drops it before it
//! returns, so its copy of the seed's template is removed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use oxleaf::Leaf;
use oxleaf::action::Handle;
use oxleaf::editorial::UpdateLeaf;
use oxleaf::id::LeafId;
use oxleaf::storage::{Storage, Version};
use oxleaf::testing::Db;
use oxleaf::testing::bench::{self, Bench, BoxFuture, Measurement, Unit};
use oxleaf::testing::ux::Article;
use serde_json::{Map, Value, json};

/// Both databases.
const BOTH: &[Db] = &[Db::Sqlite, Db::Postgres];

/// The registered benchmarks, in the order of the gate table.
const BENCHES: &[Bench] = &[
    Bench {
        name: "ac_bench_02_indexed_list",
        unit: Unit::Ms,
        threshold: 20.0,
        dbs: BOTH,
        run: indexed_list,
    },
    Bench {
        name: "ac_bench_03_admin_save",
        unit: Unit::Ms,
        threshold: 50.0,
        dbs: BOTH,
        run: admin_save,
    },
];

/// The leaves of the seed: the 10,000 generated ones and the 44 of the UX seed.
const SEED_LEAVES: u64 = 10_044;

/// The published articles of one generated category on `demo-en`.
const ARTICLES_PER_CATEGORY: u64 = 449;

/// The indexed list query: the 20 newest published articles of one category on `demo-en`, with
/// their documents, read through the public query API. Sample `j` asks for the category
/// `cat{(j mod 20)+1}`; the category ids are known before the timing.
fn indexed_list(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        let app = bench::app(db).await;
        let storage: Arc<dyn Storage> = app.storage();
        let categories: Vec<LeafId> = (1..=20)
            .map(|c| {
                LeafId::from_uuid(app.id(&format!("leaf.bench.cat{c:02}")))
                    .expect("a fixture id is never nil")
            })
            .collect();

        // The seed, before the timing.
        let stats = storage.stats().await.expect("the storage statistics");
        assert_eq!(
            stats.leaves, SEED_LEAVES,
            "the leaves of the bench-10k seed"
        );
        let in_cat07 = Leaf::<Article>::query()
            .site("demo-en")
            .where_rel("category", categories[6])
            .count(&storage)
            .await
            .expect("the articles of cat07");
        assert_eq!(in_cat07, ARTICLES_PER_CATEGORY, "the articles of cat07");

        let measurement = bench::p95(100, 1_000, 3, |j| {
            let storage = Arc::clone(&storage);
            let category = categories[j as usize % categories.len()];
            async move {
                let leaves = Leaf::<Article>::query()
                    .site("demo-en")
                    .where_rel("category", category)
                    .order_by("-published_at")
                    .limit(20)
                    .get(&storage)
                    .await
                    .unwrap_or_else(|error| panic!("sample {j}: the query failed: {error}"));
                assert_eq!(leaves.len(), 20, "sample {j}: the leaves of the query");
            }
        })
        .await;

        // The process ends without destructors: the app and its database go here.
        drop(storage);
        drop(app);
        measurement
    })
}

/// The generated articles the admin save targets: `9k+2` for `k` = 0 to 899.
const SAVE_TARGETS: u32 = 900;

/// The generated categories.
const CATEGORIES: u32 = 20;

/// The article that sample `j` saves: `9(j mod 900)+2`.
fn save_target(j: u32) -> u32 {
    9 * (j % SAVE_TARGETS) + 2
}

/// The symbolic name of generated article `i`.
fn article_name(i: u32) -> String {
    format!("leaf.bench.article{i:05}")
}

/// A rich text value of paragraphs, each the words of one entry.
fn paragraphs(paragraphs: &[String]) -> Value {
    let content: Vec<Value> = paragraphs
        .iter()
        .map(|text| json!({ "type": "paragraph", "content": [ { "type": "text", "text": text } ] }))
        .collect();
    json!({ "type": "doc", "content": content })
}

/// The admin save: one `UpdateLeaf` as `ada` through the admin on `demo-en`, with the version of
/// its target read before the timing. Sample `j` saves the article `9(j mod 900)+2`; of every ten
/// samples, eight change `summary` (20 words) and `body` (five paragraphs of 40 words), one changes
/// `title` and one changes `category` to the next category, an indexed relation that is shared, so
/// the save also writes the article's working draft on `demo-nl` where it has one. The words come
/// from SplitMix64 seeded with the sample number. A failed save fails the benchmark.
fn admin_save(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        let app = bench::app(db).await;
        let ada = app.as_user("ada");
        let site = Handle::new("demo-en").expect("a site handle");
        let categories: Vec<String> = (1..=CATEGORIES)
            .map(|c| app.id(&format!("leaf.bench.cat{c:02}")).to_string())
            .collect();

        // The versions and categories of the targets, before the timing; each save then returns
        // the version the next save of its target is based on.
        let mut targets = HashMap::new();
        for k in 0..SAVE_TARGETS {
            let i = 9 * k + 2;
            let leaf =
                LeafId::from_uuid(app.id(&article_name(i))).expect("a fixture id is never nil");
            let detail = ada
                .read_json(
                    "leaf_get",
                    json!({ "leaf": leaf.to_string(), "site": "demo-en" }),
                )
                .await
                .unwrap_or_else(|error| panic!("ada reads article {i}: {error}"));
            let version =
                Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1");
            // Article `i` starts in the category `((i-1) mod 20)+1`, counted from 0 here.
            targets.insert(
                i,
                Target {
                    leaf,
                    version,
                    category: (i - 1) % CATEGORIES,
                },
            );
        }
        let targets = Mutex::new(targets);

        let measurement = bench::p95(100, 1_000, 3, |j| {
            let i = save_target(j);
            let target = *targets
                .lock()
                .expect("the targets")
                .get(&i)
                .expect("a target");
            let mut words = bench::words(u64::from(j));
            let mut next = |count: usize| words.by_ref().take(count).collect::<Vec<_>>().join(" ");
            let mut fields = Map::new();
            let mut category = target.category;
            match j % 10 {
                8 => {
                    fields.insert(
                        "title".to_owned(),
                        Value::from(format!("Bench article {}", next(4))),
                    );
                }
                9 => {
                    category = (target.category + 1) % CATEGORIES;
                    fields.insert(
                        "category".to_owned(),
                        Value::from(categories[category as usize].as_str()),
                    );
                }
                _ => {
                    fields.insert("summary".to_owned(), Value::from(next(20)));
                    let body: Vec<String> = (0..5).map(|_| next(40)).collect();
                    fields.insert("body".to_owned(), paragraphs(&body));
                }
            }
            let input = UpdateLeaf {
                leaf: target.leaf,
                site: site.clone(),
                base_version: target.version,
                fields: Some(fields),
                slug: None,
                autosave_run: None,
            };
            let ada = &ada;
            let targets = &targets;
            async move {
                let saved = ada.dispatch(input).await.unwrap_or_else(|error| {
                    panic!("sample {j}: the save of article {i} failed: {error}")
                });
                targets.lock().expect("the targets").insert(
                    i,
                    Target {
                        leaf: target.leaf,
                        version: saved.version,
                        category,
                    },
                );
            }
        })
        .await;

        // The process ends without destructors: the app and its database go here.
        drop(ada);
        drop(app);
        measurement
    })
}

/// What the admin save knows about one target between its samples.
#[derive(Clone, Copy)]
struct Target {
    leaf: LeafId,
    /// The working draft's version on `demo-en`.
    version: Version,
    /// The index of its category among the generated ones, from 0.
    category: u32,
}

fn main() {
    bench::main(BENCHES);
}
