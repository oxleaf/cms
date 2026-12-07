//! The benchmark gates of the beta, measured on the `bench-10k` seed on SQLite and on Postgres.
//!
//! Run through `pnpm harness bench`, which calls
//! `cargo bench --locked --workspace --features <HARNESS_FEATURES> -- --db <db>` once per
//! database. A gate is registered here, in the order of the gate table, once the module it
//! measures exists. Every benchmark runs on the app `bench::app` builds and drops it before it
//! returns, so its copy of the seed's template is removed.

use std::sync::Arc;

use oxleaf::Leaf;
use oxleaf::id::LeafId;
use oxleaf::storage::Storage;
use oxleaf::testing::Db;
use oxleaf::testing::bench::{self, Bench, BoxFuture, Measurement, Unit};
use oxleaf::testing::ux::Article;

/// Both databases.
const BOTH: &[Db] = &[Db::Sqlite, Db::Postgres];

/// The registered benchmarks, in the order of the gate table.
const BENCHES: &[Bench] = &[Bench {
    name: "ac_bench_02_indexed_list",
    unit: Unit::Ms,
    threshold: 20.0,
    dbs: BOTH,
    run: indexed_list,
}];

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

fn main() {
    bench::main(BENCHES);
}
