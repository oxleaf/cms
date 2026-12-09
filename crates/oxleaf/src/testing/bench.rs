//! The benchmark runner.
//!
//! A benchmark is a function in a bench target (`benches/*.rs` with `harness = false`),
//! registered with this runner:
//!
//! ```ignore
//! use oxleaf::testing::bench::{self, Bench};
//!
//! fn main() {
//!     bench::main(&[/* Bench { name: "ac_bench_01_leaf_props", … } */]);
//! }
//! ```
//!
//! Every gate is an absolute number: no benchmark is measured against an older build. A benchmark
//! measures the app [`app`] (or [`app_with`]) builds: the `bench-10k` seed on a fresh copy of its
//! template. A benchmark of a fixture app's release binary starts it with [`server_command`]
//! against that app's database.
//!
//! This file and `clock.rs` are the only ones under `crates/oxleaf/src` that read a clock of the
//! machine: a benchmark measures real time, whatever the app clock says.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::time::Instant;

use serde_json::{Value, json};

use super::{Db, Fixture, TestApp, TestAppBuilder, current_db, paths};

/// A boxed future that can move between threads: what a benchmark's `run` returns.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The unit of a benchmark's value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    /// Milliseconds.
    Ms,
    /// 2^20 bytes.
    MiB,
}

impl Unit {
    /// The unit as a result line names it: `ms` or `MiB`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ms => "ms",
            Self::MiB => "MiB",
        }
    }
}

/// One registered benchmark.
#[derive(Clone, Copy, Debug)]
pub struct Bench {
    /// Starts with the AC ID in snake case: `ac_bench_01_leaf_props`.
    pub name: &'static str,
    /// The unit of the measured value and the threshold.
    pub unit: Unit,
    /// Pass means `value < threshold`.
    pub threshold: f64,
    /// Both databases, unless the AC is tagged.
    pub dbs: &'static [Db],
    /// Runs the benchmark on one database and returns what it measured.
    pub run: fn(Db) -> BoxFuture<'static, Measurement>,
}

/// What a benchmark measured.
#[derive(Clone, PartialEq, Debug)]
pub struct Measurement {
    /// The number that is held against the threshold.
    pub value: f64,
    /// The result of each round.
    pub rounds: Vec<f64>,
    /// How many timed samples one round holds.
    pub samples: u32,
    /// Anything else the benchmark records; `{}` when there is nothing.
    pub extra: Value,
}

/// Runs `op` `warmups` times untimed, then `rounds` rounds of `samples` timed calls.
///
/// A round's result is its nearest-rank p95; the value is the median of the rounds' results.
/// Times are measured with the monotonic clock around one call, in milliseconds with three
/// decimals. The calls run one after another on the calling task. `op` receives the running
/// sample number: the timed calls count from 0 across all rounds, and so do the warm-ups before
/// them.
///
/// # Panics
///
/// Panics when `samples` or `rounds` is 0.
pub async fn p95<F, Fut>(warmups: u32, samples: u32, rounds: u32, mut op: F) -> Measurement
where
    F: FnMut(u32 /* running sample number, from 0 */) -> Fut,
    Fut: Future<Output = ()>,
{
    assert!(
        samples > 0 && rounds > 0,
        "p95 needs at least one sample and one round"
    );

    for warmup in 0..warmups {
        op(warmup).await;
    }

    let mut number = 0;
    let mut results = Vec::with_capacity(rounds as usize);
    for _ in 0..rounds {
        let mut times = Vec::with_capacity(samples as usize);
        for _ in 0..samples {
            // Preparing the input of a sample is not timed: `op` returns the future first.
            let call = op(number);
            let started = Instant::now();
            call.await;
            times.push(milliseconds(started.elapsed()));
            number += 1;
        }
        times.sort_by(f64::total_cmp);
        results.push(nearest_rank_p95(&times));
    }

    Measurement {
        value: median(&results),
        rounds: results,
        samples,
        extra: json!({}),
    }
}

/// The nearest-rank 95th percentile: with the `N` values sorted ascending and numbered from 1,
/// the value at position `ceil(0.95 × N)` (position 950 of 1,000).
///
/// # Panics
///
/// Panics when the slice is empty.
#[must_use]
pub fn nearest_rank_p95(sorted_ascending: &[f64]) -> f64 {
    assert!(
        !sorted_ascending.is_empty(),
        "nearest_rank_p95 needs at least one value"
    );
    // Whole numbers: `0.95 × N` in floating point can land just above the position it means.
    let position = (sorted_ascending.len() * 95).div_ceil(100);
    sorted_ascending[position - 1]
}

/// The app a benchmark measures: [`Fixture::Bench10k`] on `db`, on a fresh copy of the seed's
/// template named `target/harness/db/bench_<12 hex>.sqlite` or `oxleaf_bench_<12 hex>`. The first
/// app of a benchmark binary builds the template. It prints to standard error how long the app took
/// to be ready, which includes building the template when there was none yet.
///
/// The copy is removed when the last handle of the app is dropped. [`main`] ends the process
/// without running destructors, so a benchmark drops its app before it returns its measurement.
///
/// # Panics
///
/// As [`TestAppBuilder::build`](super::TestAppBuilder::build).
pub async fn app(db: Db) -> TestApp {
    app_with(db, |builder| builder).await
}

/// The app a benchmark measures, as [`app`] builds it, with further options of the builder:
/// `bench::app_with(db, |app| app.renderer(renderer))` with a renderer adapter's `renderer()`.
///
/// # Panics
///
/// As [`TestAppBuilder::build`].
pub async fn app_with(db: Db, options: impl FnOnce(TestAppBuilder) -> TestAppBuilder) -> TestApp {
    let started = Instant::now();
    let app = options(
        TestApp::builder()
            .fixture(Fixture::Bench10k)
            .db(db)
            .bench_database(),
    )
    .build()
    .await;
    eprintln!(
        "{} on {}: the app was ready after {:.3} s",
        Fixture::Bench10k.name(),
        db.name(),
        started.elapsed().as_secs_f64()
    );
    app
}

/// A fixture app's release binary: `target/<profile>/<app>`, beside the directory of the
/// benchmark executable (`target/<profile>/deps`). `pnpm harness fixture build <app>` builds it.
#[must_use]
pub fn fixture_binary(app: &str) -> PathBuf {
    let executable = std::env::current_exe()
        .unwrap_or_else(|error| panic!("cannot find the benchmark executable: {error}"));
    let directory = executable.parent().unwrap_or_else(|| Path::new("."));
    let profile = if directory.file_name().is_some_and(|name| name == "deps") {
        directory.parent().unwrap_or(directory)
    } else {
        directory
    };
    profile.join(app)
}

/// The command that starts a fixture app's release binary ([`fixture_binary`]) as a production
/// server on `127.0.0.1:<port>`, against the database and the asset disk of `app`, a benchmark's
/// app.
///
/// The server gets the environment `app` was built with, and on top of it: `APP_ENV=production`
/// and `APP_DEBUG=false`; `APP_URL`, `OXLEAF_ADMIN_URL` and every site origin on `port`;
/// `SERVER_PORT` and `PORT` set to `port` (the framework listens on `SERVER_PORT` outside Laravel
/// Cloud); test mode on, with `OXLEAF_FIXTURE` naming `app`'s fixture; server-side rendering off; the
/// queue `sync`; and logs on standard error. Of this process's environment it keeps only `PATH`,
/// `HOME` and `TMPDIR`. It runs in the fixture app's directory `fixtures/<binary>`, where its root
/// view and the Vite manifest of its frontend are, as a developer starts it. Standard input and
/// output are discarded; standard error goes to `stderr`, which a benchmark reads when the server
/// does not come up.
///
/// # Panics
///
/// Panics with `fixture app binary not found: <path>; run: pnpm harness fixture build <binary>`
/// when the binary does not exist.
#[must_use]
pub fn server_command(app: &TestApp, binary: &str, port: u16, stderr: Stdio) -> Command {
    let executable = fixture_binary(binary);
    assert!(
        executable.is_file(),
        "fixture app binary not found: {}; run: pnpm harness fixture build {binary}",
        executable.display()
    );
    let origin = format!("http://localhost:{port}");
    let mut environment: Vec<(String, String)> = app
        .environment()
        .iter()
        .map(|(key, value)| {
            let site = key.starts_with("OXLEAF_SITE_") && key.ends_with("_URL");
            let value = if site {
                on_port(value, port)
            } else {
                value.clone()
            };
            (key.clone(), value)
        })
        .collect();
    let port_text = port.to_string();
    let mut overrides = vec![
        ("APP_ENV", "production"),
        ("APP_DEBUG", "false"),
        ("APP_URL", origin.as_str()),
        ("OXLEAF_ADMIN_URL", origin.as_str()),
        ("SERVER_PORT", port_text.as_str()),
        ("PORT", port_text.as_str()),
        ("OXLEAF_TEST_MODE", "1"),
        crate::render::SSR_TEST_FALLBACK,
        ("QUEUE_CONNECTION", "sync"),
        ("LOG_CHANNEL", "stderr"),
    ];
    if let Some(fixture) = app.registration_of() {
        overrides.push(("OXLEAF_FIXTURE", fixture.name()));
    }
    environment.extend(
        overrides
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
    );

    let mut command = Command::new(&executable);
    command
        .current_dir(paths::workspace_root().join("fixtures").join(binary))
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);
    for name in ["PATH", "HOME", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for (key, value) in environment {
        command.env(key, value);
    }
    command
}

/// An origin such as `http://brand-b.localhost:8000` with another port.
fn on_port(origin: &str, port: u16) -> String {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return origin.to_owned();
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority
        .rsplit_once(':')
        .filter(|(_, number)| number.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or(authority, |(host, _)| host);
    format!("{scheme}://{host}:{port}{path}")
}

/// The words of the seed's generated texts as an endless stream: entries of the seed's fixed list
/// of 64 lower-case words, drawn with the generator SplitMix64 seeded with `seed`. The seed draws
/// its texts this way; a benchmark draws the texts of its writes from the same list, seeded with
/// the sample number.
pub fn words(seed: u64) -> impl Iterator<Item = &'static str> {
    let mut generator = super::ux::bench::SplitMix64::new(seed);
    std::iter::repeat_with(move || generator.word())
}

/// A duration in milliseconds with three decimals.
fn milliseconds(duration: std::time::Duration) -> f64 {
    (duration.as_secs_f64() * 1_000_000.0).round() / 1_000.0
}

/// The middle value; with an even number of values, the mean of the two in the middle.
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        f64::midpoint(sorted[middle - 1], sorted[middle])
    }
}

/// Which benchmarks a command line selects.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Selection {
    db: Db,
    /// An AC ID in snake case without the leading `ac_`: `bench_01`.
    only: Option<String>,
}

/// Reads the arguments after the program name.
///
/// `cargo bench` adds `--bench` for every bench target; it is accepted and means nothing here.
fn parse_arguments(
    arguments: &[String],
    default_db: impl FnOnce() -> Db,
) -> Result<Selection, String> {
    let mut db = None;
    let mut only = None;
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match argument.as_str() {
            "--bench" => {}
            "--db" => {
                db = Some(match rest.next().map(String::as_str) {
                    Some("sqlite") => Db::Sqlite,
                    Some("postgres") => Db::Postgres,
                    _ => return Err("--db takes sqlite or postgres".to_owned()),
                });
            }
            "--only" => {
                let id = rest.next().ok_or("--only takes an AC ID")?;
                only = Some(snake_case_id(id).ok_or_else(|| format!("{id} is not an AC ID"))?);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Selection {
        db: db.unwrap_or_else(default_db),
        only,
    })
}

/// `AC-BENCH-01` (or `ac_bench_01`) as `bench_01`; `None` when the text is no AC ID.
fn snake_case_id(id: &str) -> Option<String> {
    let lower = id.to_ascii_lowercase().replace('-', "_");
    let rest = lower.strip_prefix("ac_")?;
    let (prefix, number) = rest.rsplit_once('_')?;
    let valid = !prefix.is_empty()
        && prefix.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && number.len() == 2
        && number.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| rest.to_owned())
}

/// The AC ID a benchmark's name starts with: `AC-BENCH-01` for `ac_bench_01_leaf_props`.
fn ac_id(name: &str) -> Option<String> {
    let mut parts = name.split('_');
    let (ac, prefix, number) = (parts.next()?, parts.next()?, parts.next()?);
    // Words must follow the number.
    parts.next()?;
    let id = format!("{ac}_{prefix}_{number}");
    snake_case_id(&id).map(|_| id.to_ascii_uppercase().replace('_', "-"))
}

/// Whether the selection runs this benchmark.
fn selected(bench: &Bench, selection: &Selection) -> bool {
    bench.dbs.contains(&selection.db)
        && selection.only.as_ref().is_none_or(|only| {
            bench
                .name
                .strip_prefix("ac_")
                .and_then(|rest| rest.strip_prefix(only.as_str()))
                .is_some_and(|rest| rest.starts_with('_'))
        })
}

/// One result line and whether the benchmark passed.
fn result_line(bench: &Bench, db: Db, measurement: &Measurement) -> (String, bool) {
    let pass = measurement.value < bench.threshold;
    let line = json!({
        "ac": ac_id(bench.name),
        "name": bench.name,
        "db": db.name(),
        "unit": bench.unit.name(),
        "value": measurement.value,
        "threshold": bench.threshold,
        "pass": pass,
        "rounds": measurement.rounds,
        "samples": measurement.samples,
        "extra": measurement.extra,
    });
    (line.to_string(), pass)
}

/// Parses `--db <sqlite|postgres>` and `--only <AC id>`, runs the selected benchmarks one after
/// another, prints one JSON line per result to standard output, and exits 1 when a value is not
/// under its threshold.
///
/// Without `--db` the database is the one `OXLEAF_TEST_DB` selects. A wrong command line, or a
/// benchmark whose name does not start with an AC ID, exits 2.
pub fn main(benches: &[Bench]) -> ! {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let code = run(
        &arguments,
        current_db,
        benches,
        &mut std::io::stdout().lock(),
    );
    std::process::exit(code);
}

/// What [`main`] does, with the command line, the default database and the output given: it
/// returns the exit code.
fn run(
    arguments: &[String],
    default_db: impl FnOnce() -> Db,
    benches: &[Bench],
    output: &mut dyn std::io::Write,
) -> i32 {
    let selection = match parse_arguments(arguments, default_db) {
        Ok(selection) => selection,
        Err(message) => {
            eprintln!("{message}; usage: [--db sqlite|postgres] [--only <AC id>]");
            return 2;
        }
    };
    if let Some(bench) = benches.iter().find(|bench| ac_id(bench.name).is_none()) {
        eprintln!(
            "the benchmark {} does not start with an AC ID in snake case",
            bench.name
        );
        return 2;
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the benchmark runtime could not be created");
    let mut passed = true;
    for bench in benches.iter().filter(|bench| selected(bench, &selection)) {
        let measurement = runtime.block_on((bench.run)(selection.db));
        let (line, pass) = result_line(bench, selection.db, &measurement);
        writeln!(output, "{line}").expect("the result line could not be written");
        passed &= pass;
    }
    i32::from(!passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    fn bench(name: &'static str, dbs: &'static [Db]) -> Bench {
        Bench {
            name,
            unit: Unit::Ms,
            threshold: 10.0,
            dbs,
            run: |_| Box::pin(async { unreachable!("not run in these tests") }),
        }
    }

    const BOTH: &[Db] = &[Db::Sqlite, Db::Postgres];

    #[test]
    fn the_word_stream_is_the_seed_generator_and_the_same_for_the_same_seed() {
        let expected = crate::testing::ux::bench::SplitMix64::new(1_021).words(40);
        let first: Vec<&str> = words(1_021).take(40).collect();
        let again: Vec<&str> = words(1_021).take(40).collect();
        let other: Vec<&str> = words(1_022).take(40).collect();
        assert_eq!(first, expected);
        assert_eq!(again, first);
        assert_ne!(other, first);
    }

    #[test]
    fn the_command_line_selects_a_database_and_one_ac() {
        assert_eq!(
            parse_arguments(&arguments("--db postgres --bench"), || Db::Sqlite),
            Ok(Selection {
                db: Db::Postgres,
                only: None
            })
        );
        assert_eq!(
            parse_arguments(&arguments("--only AC-BENCH-03 --db sqlite"), || {
                Db::Postgres
            }),
            Ok(Selection {
                db: Db::Sqlite,
                only: Some("bench_03".to_owned())
            })
        );
        // Without `--db`: the database of the process.
        assert_eq!(
            parse_arguments(&[], || Db::Postgres),
            Ok(Selection {
                db: Db::Postgres,
                only: None
            })
        );
    }

    #[test]
    fn a_wrong_command_line_is_refused() {
        for (line, message) in [
            ("--db mysql", "--db takes sqlite or postgres"),
            ("--db", "--db takes sqlite or postgres"),
            ("--only", "--only takes an AC ID"),
            ("--only leaf_props", "leaf_props is not an AC ID"),
            ("--only AC-BENCH-1", "AC-BENCH-1 is not an AC ID"),
            ("--baseline", "unknown argument --baseline"),
        ] {
            assert_eq!(
                parse_arguments(&arguments(line), || Db::Sqlite),
                Err(message.to_owned()),
                "{line}"
            );
        }
    }

    #[test]
    fn a_benchmark_carries_its_ac_id_in_its_name() {
        assert_eq!(
            ac_id("ac_bench_01_leaf_props").as_deref(),
            Some("AC-BENCH-01")
        );
        assert_eq!(ac_id("ac_i18n_12_x").as_deref(), Some("AC-I18N-12"));
        assert_eq!(ac_id("ac_bench_01"), None);
        assert_eq!(ac_id("bench_01_leaf_props"), None);
        assert_eq!(ac_id("ac_bench_1_leaf_props"), None);
    }

    #[test]
    fn only_selects_by_ac_id_and_the_database_by_the_benchmarks_list() {
        let props = bench("ac_bench_01_leaf_props", BOTH);
        let list = bench("ac_bench_02_indexed_list", &[Db::Postgres]);
        let all = |db| Selection { db, only: None };
        let only = |id: &str| Selection {
            db: Db::Postgres,
            only: Some(id.to_owned()),
        };

        assert!(selected(&props, &all(Db::Sqlite)));
        assert!(!selected(&list, &all(Db::Sqlite)));
        assert!(selected(&list, &all(Db::Postgres)));
        assert!(selected(&props, &only("bench_01")));
        assert!(!selected(&list, &only("bench_01")));
        // `bench_0` is no prefix match for `bench_01`.
        assert!(!selected(&props, &only("bench_0")));
    }

    #[test]
    fn a_result_line_is_one_json_object_with_the_ten_members() {
        let measurement = Measurement {
            value: 3.412,
            rounds: vec![3.2, 3.412, 3.6],
            samples: 1000,
            extra: json!({}),
        };

        let (line, pass) = result_line(
            &bench("ac_bench_01_leaf_props", BOTH),
            Db::Sqlite,
            &measurement,
        );

        assert!(pass);
        assert!(!line.contains('\n'));
        assert_eq!(
            serde_json::from_str::<Value>(&line).expect("a JSON line"),
            json!({
                "ac": "AC-BENCH-01", "name": "ac_bench_01_leaf_props", "db": "sqlite", "unit": "ms",
                "value": 3.412, "threshold": 10.0, "pass": true, "rounds": [3.2, 3.412, 3.6],
                "samples": 1000, "extra": {}
            })
        );
        let members: Vec<String> = serde_json::from_str::<serde_json::Map<String, Value>>(&line)
            .expect("a JSON object")
            .keys()
            .cloned()
            .collect();
        assert_eq!(
            members,
            [
                "ac",
                "name",
                "db",
                "unit",
                "value",
                "threshold",
                "pass",
                "rounds",
                "samples",
                "extra"
            ]
        );
    }

    #[test]
    fn a_value_passes_only_under_its_threshold() {
        let at = |value| Measurement {
            value,
            rounds: vec![value],
            samples: 1,
            extra: json!({ "note": "x" }),
        };
        let memory = Bench {
            unit: Unit::MiB,
            threshold: 50.0,
            ..bench("ac_bench_05_idle_memory", BOTH)
        };

        assert!(result_line(&memory, Db::Postgres, &at(49.999)).1);
        let (line, pass) = result_line(&memory, Db::Postgres, &at(50.0));
        assert!(!pass);
        let line: Value = serde_json::from_str(&line).expect("a JSON line");
        assert_eq!(line["pass"], json!(false));
        assert_eq!(line["unit"], json!("MiB"));
        assert_eq!(line["db"], json!("postgres"));
        assert_eq!(line["extra"], json!({ "note": "x" }));
    }

    /// A benchmark that measures nothing: its value is 3 ms on SQLite and 61.2 ms on Postgres.
    fn measured(name: &'static str, threshold: f64, dbs: &'static [Db]) -> Bench {
        Bench {
            name,
            unit: Unit::Ms,
            threshold,
            dbs,
            run: |db| {
                Box::pin(async move {
                    let value = if db == Db::Sqlite { 3.0 } else { 61.2 };
                    Measurement {
                        value,
                        rounds: vec![value],
                        samples: 1,
                        extra: json!({ "db": db.name() }),
                    }
                })
            },
        }
    }

    /// Runs the registered benchmarks for a command line; returns the exit code and the lines.
    fn run_lines(line: &str, benches: &[Bench]) -> (i32, Vec<Value>) {
        let mut output = Vec::new();
        let code = run(&arguments(line), || Db::Sqlite, benches, &mut output);
        let lines = String::from_utf8(output)
            .expect("text")
            .lines()
            .map(|line| serde_json::from_str(line).expect("a JSON line"))
            .collect();
        (code, lines)
    }

    #[test]
    fn the_runner_prints_one_line_per_selected_benchmark_and_exits_1_when_one_is_over() {
        let benches = [
            measured("ac_bench_01_leaf_props", 10.0, BOTH),
            measured("ac_bench_03_admin_save", 50.0, BOTH),
            measured("ac_bench_09_postgres_only", 100.0, &[Db::Postgres]),
        ];
        let names = |lines: &[Value]| -> Vec<String> {
            lines
                .iter()
                .map(|line| line["name"].as_str().expect("a name").to_owned())
                .collect()
        };

        // On SQLite both benchmarks for that database pass; the third is not for it.
        let (code, lines) = run_lines("--db sqlite --bench", &benches);
        assert_eq!(code, 0);
        assert_eq!(
            names(&lines),
            ["ac_bench_01_leaf_props", "ac_bench_03_admin_save"]
        );
        assert!(lines.iter().all(|line| line["pass"] == json!(true)));
        assert_eq!(lines[0]["extra"], json!({ "db": "sqlite" }));

        // On Postgres 61.2 ms is over 10 and over 50, and under 100: in registration order.
        let (code, lines) = run_lines("--db postgres", &benches);
        assert_eq!(code, 1);
        assert_eq!(
            lines
                .iter()
                .map(|line| (
                    line["ac"].as_str().expect("an ID"),
                    line["db"].as_str().expect("a database"),
                    line["pass"].as_bool().expect("a verdict")
                ))
                .collect::<Vec<_>>(),
            [
                ("AC-BENCH-01", "postgres", false),
                ("AC-BENCH-03", "postgres", false),
                ("AC-BENCH-09", "postgres", true),
            ]
        );
        assert_eq!(lines[1]["value"], json!(61.2));
        assert_eq!(lines[1]["threshold"], json!(50.0));

        // `--only` narrows to one AC; a benchmark that is not run cannot fail the run.
        let (code, lines) = run_lines("--db postgres --only AC-BENCH-09", &benches);
        assert_eq!(code, 0);
        assert_eq!(names(&lines), ["ac_bench_09_postgres_only"]);

        // Without `--db`: the database of the process (SQLite in this test).
        let (code, lines) = run_lines("", &benches);
        assert_eq!(code, 0);
        assert_eq!(lines.len(), 2);

        // No registered benchmark: nothing to print, nothing failed.
        assert_eq!(run_lines("--db sqlite", &[]), (0, Vec::new()));
    }

    #[test]
    fn a_wrong_command_line_or_a_benchmark_without_an_ac_id_exits_2_and_runs_nothing() {
        let benches = [measured("ac_bench_01_leaf_props", 10.0, BOTH)];

        assert_eq!(run_lines("--db mysql", &benches), (2, Vec::new()));
        assert_eq!(run_lines("--compare old", &benches), (2, Vec::new()));
        assert_eq!(
            run_lines("--db sqlite", &[measured("leaf_props", 10.0, BOTH)]),
            (2, Vec::new())
        );
    }

    #[test]
    fn a_server_origin_moves_to_its_port() {
        assert_eq!(
            on_port("http://localhost:8000", 51234),
            "http://localhost:51234"
        );
        assert_eq!(
            on_port("http://brand-b.localhost:8000/x", 51234),
            "http://brand-b.localhost:51234/x"
        );
        assert_eq!(on_port("http://localhost", 51234), "http://localhost:51234");
        assert_eq!(on_port("not a url", 51234), "not a url");
    }

    #[test]
    fn the_median_of_an_even_number_of_rounds_is_the_mean_of_the_two_in_the_middle() {
        assert_eq!(median(&[4.0, 1.0, 3.0]), 3.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
        assert_eq!(median(&[7.0]), 7.0);
    }

    #[test]
    fn times_are_milliseconds_with_three_decimals() {
        assert_eq!(
            milliseconds(std::time::Duration::from_nanos(3_412_499)),
            3.412
        );
        assert_eq!(
            milliseconds(std::time::Duration::from_nanos(3_412_500)),
            3.413
        );
        assert_eq!(milliseconds(std::time::Duration::from_secs(2)), 2000.0);
    }
}
