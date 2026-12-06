//! The benchmark gates of the beta, measured on the `bench-10k` seed on SQLite and on Postgres.
//!
//! Run through `pnpm harness bench`, which calls
//! `cargo bench --locked --workspace --features <HARNESS_FEATURES> -- --db <db>` once per
//! database. Each gate is registered here together with the module it measures; none exists
//! yet.

use oxleaf::testing::bench::{self, Bench};

/// The registered benchmarks, in the order of the gate table.
const BENCHES: &[Bench] = &[];

fn main() {
    bench::main(BENCHES);
}
