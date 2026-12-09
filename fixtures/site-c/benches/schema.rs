//! The benchmark of the schema description of this app's registration, run with the other
//! benchmarks through `pnpm harness bench`. It reads no database, so it runs on SQLite only.

use fixture_site_c::oxleaf::configure;
use oxleaf::testing::Db;
use oxleaf::testing::bench::{self, Bench, BoxFuture, Measurement, Unit};

const BENCHES: &[Bench] = &[Bench {
    name: "ac_schema_50_site_c_description_build",
    unit: Unit::Ms,
    threshold: 20.0,
    dbs: &[Db::Sqlite],
    run: description_build,
}];

/// The description built 200 times in one process after 20 warm-up builds, from the registration
/// `configure` makes.
fn description_build(_db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async {
        let registration = oxleaf::testing::registration(configure);
        let registration = &registration;
        bench::p95(20, 200, 1, move |_| async move {
            let description = oxleaf::testing::describe(registration)
                .unwrap_or_else(|errors| panic!("the description does not build: {errors}"));
            assert_eq!(description.content_types().len(), 19);
        })
        .await
    })
}

fn main() {
    bench::main(BENCHES);
}
