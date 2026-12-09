//! The benchmark gates of the beta, measured on the `bench-10k` seed on SQLite and on Postgres.
//!
//! Run through `pnpm harness bench`, which calls
//! `cargo bench --locked --workspace --features <HARNESS_FEATURES> -- --db <db>` once per
//! database. A gate is registered here, in the order of the gate table, once the module it
//! measures exists. Every benchmark runs on the app `bench::app` builds and drops it before it
//! returns, so its copy of the seed's template is removed.
//!
//! The three latency gates measure in process. Boot and idle memory start the `starter` release
//! binary against the benchmark app's database, so `pnpm harness fixture build starter` builds it
//! first.
//!
//! Beside the five gates, revision growth is registered here as a measurement without a
//! threshold: what keeping every revision costs on the same seed, recorded in the report. The
//! test-mode reset is measured here too, on the `ux` seed and on SQLite only: the end-to-end tests
//! reset the app before every test.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxleaf::Leaf;
use oxleaf::action::Handle;
use oxleaf::editorial::{PublishLeaf, UpdateLeaf};
use oxleaf::id::LeafId;
use oxleaf::storage::{Backend, DocStats, Storage, StorageStats, Version};
use oxleaf::testing::bench::{self, Bench, BoxFuture, Measurement, Unit};
use oxleaf::testing::ux::Article;
use oxleaf::testing::{Db, Fixture, TestApp};
use serde_json::{Map, Value, json};

/// Both databases.
const BOTH: &[Db] = &[Db::Sqlite, Db::Postgres];

/// The registered benchmarks, in the order of the gate table.
const BENCHES: &[Bench] = &[
    Bench {
        name: "ac_bench_01_leaf_props",
        unit: Unit::Ms,
        threshold: 10.0,
        dbs: BOTH,
        run: leaf_props,
    },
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
    Bench {
        name: "ac_bench_04_boot",
        unit: Unit::Ms,
        threshold: 1000.0,
        dbs: BOTH,
        run: boot,
    },
    Bench {
        name: "ac_bench_05_idle_memory",
        unit: Unit::MiB,
        threshold: 50.0,
        dbs: BOTH,
        run: idle_memory,
    },
    Bench {
        name: "ac_bench_06_revision_growth",
        unit: Unit::Ms,
        threshold: NO_THRESHOLD,
        dbs: BOTH,
        run: revision_growth,
    },
    Bench {
        name: "ac_tmode_09_test_mode_reset",
        unit: Unit::Ms,
        threshold: 300.0,
        dbs: &[Db::Sqlite],
        run: test_mode_reset,
    },
];

/// The threshold of a measurement that is not a gate: every finite value is under it.
const NO_THRESHOLD: f64 = f64::MAX;

/// The leaves of the seed: the 10,000 generated ones and the 44 of the UX seed.
const SEED_LEAVES: u64 = 10_044;

/// The generated articles the leaf props visit: `9k+1` for `k` = 0 to 899.
const PROPS_ARTICLES: u32 = 900;

/// The URL paths the leaf props visit on `demo-en`, in sample order: the articles `9k+1` for `k` =
/// 0 to 899, then the 100 pages `/bench/s1/t{0..9}/p{0..9}`.
fn props_targets() -> Vec<String> {
    let articles = (0..PROPS_ARTICLES).map(|k| format!("/news/bench-article-{:05}", 9 * k + 1));
    let pages = (0..10).flat_map(|t| (0..10).map(move |p| format!("/bench/s1/t{t}/p{p}")));
    articles.chain(pages).collect()
}

/// The leaf props: an Inertia visit for the URL of a published generated leaf on `demo-en`,
/// through the app's whole HTTP layer, until the complete JSON page object is received. The app
/// renders with the Inertia renderer and the layout leaves `main_menu` and `settings`. Sample `j`
/// asks for target `j mod 1000`. The visits carry the asset version the app's Inertia middleware
/// answers, read before the timing, so no visit is refused as outdated. A status other than 200,
/// or an answer that is not an Inertia page object, fails the benchmark.
#[cfg(feature = "inertia")]
fn leaf_props(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        let app =
            bench::app_with(db, |app| app.renderer(oxleaf::render::inertia::renderer())).await;
        let targets = props_targets();
        assert_eq!(targets.len(), 1_000, "the targets of the leaf props");

        // The asset version, and one page object, before the timing.
        let first = app
            .request("GET", &targets[0])
            .site("demo-en")
            .inertia()
            .send()
            .await;
        assert_eq!(first.status, 200, "the Inertia visit of {}", targets[0]);
        let page = first.json();
        assert_eq!(
            page["props"]["oxleaf"]["leaf"]["title"],
            json!("Bench article 00001"),
            "the page object of {}",
            targets[0]
        );
        let version = page["version"].as_str().unwrap_or_default().to_owned();

        let measurement = bench::p95(100, 1_000, 3, |j| {
            let path = &targets[j as usize % targets.len()];
            let visit = app
                .request("GET", path)
                .site("demo-en")
                .header("x-inertia", "true")
                .header("x-inertia-version", &version);
            async move {
                let response = visit.send().await;
                assert_eq!(response.status, 200, "sample {j}: the visit of {path}");
                assert_eq!(
                    response.header("x-inertia"),
                    Some("true"),
                    "sample {j}: the answer to {path} is an Inertia page object"
                );
            }
        })
        .await;

        // The process ends without destructors: the app and its database go here.
        drop(app);
        measurement
    })
}

/// Without the Inertia renderer the leaf props cannot be measured; `pnpm harness bench` enables it.
#[cfg(not(feature = "inertia"))]
fn leaf_props(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        panic!(
            "ac_bench_01_leaf_props on {} needs the feature inertia; run it through pnpm harness bench",
            db.name()
        )
    })
}

/// The release binary that boot and idle memory start.
const SERVER_BINARY: &str = "starter";

/// The timed starts of the boot benchmark, after one untimed start.
const BOOT_STARTS: u32 = 10;

/// How often a starting server is asked for `GET /up`.
const UP_POLL: Duration = Duration::from_millis(2);

/// How long a start may take before the benchmark gives up on it: far above the threshold, so a
/// slow start is measured, and a server that never comes up fails the benchmark.
const UP_LIMIT: Duration = Duration::from_secs(30);

/// A port of the loopback address that is free at the moment of the call.
fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .unwrap_or_else(|error| panic!("no free port on the loopback address: {error}"))
}

/// The answer to one HTTP request: its status and headers (names in lower case).
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(existing, _)| existing == name)
            .map(|(_, value)| value.as_str())
    }
}

/// `GET <path>` on `127.0.0.1:<port>` with `Host: localhost:<port>` and further headers, over a
/// connection of its own that the server closes after the answer, read to its end. `None` when no
/// server accepts the connection yet or the answer is cut off.
fn get(port: u16, path: &str, headers: &[(&str, &str)]) -> Option<Answer> {
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), UP_LIMIT)
            .ok()?;
    stream.set_read_timeout(Some(UP_LIMIT)).ok()?;
    let mut request =
        format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let head = text.split("\r\n\r\n").next()?;
    let mut lines = head.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Some(Answer { status, headers })
}

/// A server started from the `starter` binary, killed when the value is dropped.
struct Server {
    child: Child,
    port: u16,
    /// Where the server's standard error goes; removed when the value is dropped.
    log: std::path::PathBuf,
}

impl Server {
    /// Starts the binary against `app`'s database on a free port; returns the server and the
    /// instant just before the process started.
    fn start(app: &oxleaf::testing::TestApp) -> (Server, Instant) {
        let port = free_port();
        let log = std::env::temp_dir().join(format!("oxleaf-bench-server-{port}.log"));
        let file = std::fs::File::create(&log)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", log.display()));
        let mut command = bench::server_command(app, SERVER_BINARY, port, Stdio::from(file));
        let started = Instant::now();
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("{SERVER_BINARY} cannot start: {error}"));
        (Server { child, port, log }, started)
    }

    /// Asks for `GET /up` every 2 ms until it answers 200; returns how long that took from
    /// `started`.
    ///
    /// # Panics
    ///
    /// When the process exits first, or no 200 arrives within 30 seconds.
    fn wait_until_up(&mut self, started: Instant) -> Duration {
        loop {
            if get(self.port, "/up", &[]).is_some_and(|answer| answer.status == 200) {
                return started.elapsed();
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                panic!(
                    "{SERVER_BINARY} exited with {status} before GET /up answered 200: {}",
                    std::fs::read_to_string(&self.log).unwrap_or_default()
                );
            }
            assert!(
                started.elapsed() < UP_LIMIT,
                "{SERVER_BINARY} did not answer GET /up with 200 within {UP_LIMIT:?}: {}",
                std::fs::read_to_string(&self.log).unwrap_or_default()
            );
            std::thread::sleep(UP_POLL);
        }
    }

    /// The resident set size in KiB, as `ps -o rss=` reports it.
    fn resident_kib(&self) -> u64 {
        let output = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &self.child.id().to_string()])
            .output()
            .unwrap_or_else(|error| panic!("ps cannot run: {error}"));
        let text = String::from_utf8_lossy(&output.stdout);
        text.trim()
            .parse()
            .unwrap_or_else(|_| panic!("ps -o rss= printed no size: {text:?}"))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.log);
    }
}

/// Milliseconds with three decimals.
fn milliseconds(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 1_000_000.0).round() / 1_000.0
}

/// Boot: starting the `starter` release binary (feature `testing`, `OXLEAF_FIXTURE=bench-10k`,
/// `INERTIA_SSR=false`) against the benchmark database, from the process start to the first 200
/// answer of `GET /up`, polled every 2 ms. One untimed start, then 10 timed starts, one after
/// another; the value is the slowest. The rounds are the 10 starts in order.
fn boot(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        let app = bench::app(db).await;
        let mut starts = Vec::new();
        for start in 0..=BOOT_STARTS {
            let (mut server, started) = Server::start(&app);
            let took = server.wait_until_up(started);
            drop(server);
            if start > 0 {
                starts.push(milliseconds(took));
            }
        }
        let slowest = starts.iter().copied().fold(0.0, f64::max);

        drop(app);
        Measurement {
            value: slowest,
            rounds: starts,
            samples: 1,
            extra: json!({}),
        }
    })
}

/// The Inertia visits idle memory sends before it waits.
const MEMORY_VISITS: u32 = 10;

/// The page idle memory visits.
const MEMORY_PATH: &str = "/news/bench-article-00001";

/// How long idle memory waits without requests before the first reading.
const IDLE: Duration = Duration::from_secs(5);

/// The readings of the resident set size, one second apart.
const READINGS: u32 = 5;

/// Idle memory: the `starter` binary as boot starts it; after `GET /up` answers, 10 Inertia
/// visits for `/news/bench-article-00001`, then 5 seconds without requests, then the resident set
/// size read 5 times, 1 second apart, with `ps -o rss=` (KiB). The value is the highest reading in
/// MiB (2^20 bytes); the rounds are the readings in order.
///
/// The visits carry the asset version the server answers: a visit without one first is refused
/// with the `409` of an outdated client, which names the current version and loads no page. A
/// visit answered with another status than 200 fails the benchmark.
fn idle_memory(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        let app = bench::app(db).await;
        let (mut server, started) = Server::start(&app);
        server.wait_until_up(started);

        let probe = get(server.port, MEMORY_PATH, &[("x-inertia", "true")])
            .unwrap_or_else(|| panic!("no answer to the Inertia visit of {MEMORY_PATH}"));
        let version = match probe.status {
            409 => probe
                .header("x-inertia-version")
                .unwrap_or_default()
                .to_owned(),
            _ => String::new(),
        };
        for visit in 0..MEMORY_VISITS {
            let answer = get(
                server.port,
                MEMORY_PATH,
                &[("x-inertia", "true"), ("x-inertia-version", &version)],
            )
            .unwrap_or_else(|| panic!("visit {visit}: no answer for {MEMORY_PATH}"));
            assert_eq!(
                answer.status, 200,
                "visit {visit}: the Inertia visit of {MEMORY_PATH}"
            );
            assert_eq!(
                answer.header("x-inertia"),
                Some("true"),
                "visit {visit}: the answer is an Inertia page object"
            );
        }

        std::thread::sleep(IDLE);
        let mut readings = Vec::new();
        for reading in 0..READINGS {
            if reading > 0 {
                std::thread::sleep(Duration::from_secs(1));
            }
            let mib = server.resident_kib() as f64 / 1024.0;
            readings.push((mib * 1_000.0).round() / 1_000.0);
        }
        let highest = readings.iter().copied().fold(0.0, f64::max);

        drop(server);
        drop(app);
        Measurement {
            value: highest,
            rounds: readings,
            samples: 1,
            extra: json!({}),
        }
    })
}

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

/// The articles the revision growth workload edits: 1 to 1,000.
const GROWTH_ARTICLES: u32 = 1_000;

/// The saves of one article before its publish.
const GROWTH_SAVES: u32 = 10;

/// The revisions the workload adds: one per save and one per publish.
const GROWTH_REVISIONS: u32 = 11_000;

/// The members of a stored-copy count in a measurement.
fn doc_stats(stats: DocStats) -> Value {
    json!({ "count": stats.count, "bytes": stats.bytes })
}

/// The storage statistics as the report records them, with the keys of `oxleaf:storage:stats`.
fn stats_json(stats: &StorageStats) -> Value {
    json!({
        "backend": match stats.backend {
            Backend::Postgres => "postgres",
            Backend::Sqlite => "sqlite",
        },
        "leaves": stats.leaves,
        "leaves_in_trash": stats.leaves_in_trash,
        "localizations": stats.localizations,
        "placeholders": stats.placeholders,
        "drafts": doc_stats(stats.drafts),
        "live": doc_stats(stats.live),
        "scheduled": doc_stats(stats.scheduled),
        "revisions": doc_stats(stats.revisions),
        "relation_rows": stats.relation_rows,
        "index_rows": stats.index_rows,
        "search_docs": stats.search_docs,
        "database_bytes": stats.database_bytes,
    })
}

/// A ratio rounded to six decimals; 0 when there is nothing to divide by.
#[allow(clippy::cast_precision_loss)]
fn ratio(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    (part as f64 / whole as f64 * 1_000_000.0).round() / 1_000_000.0
}

/// Revision growth, a measurement and not a gate: on a fresh copy of the seed, for each article
/// `i` from 1 to 1,000, ten `UpdateLeaf` saves by `eddie` on `demo-en`, each setting `summary` to
/// 20 new words and replacing the first paragraph of `body` with 40 new words, then one
/// `PublishLeaf` by `paula`. The words of save `s` (counted from 0 over the whole workload) come
/// from SplitMix64 seeded with `s`: the summary first, then the paragraph. The storage statistics
/// are read before and after.
///
/// The value is the workload's duration in milliseconds, its one round; the threshold is none.
/// The measurement travels in `extra.revision_growth`. The benchmark fails when a save or a
/// publish fails, when the workload did not add exactly 11,000 revisions or no revision bytes, or
/// when it changed the number of working drafts or leaves. That the revision bytes are equal on
/// both databases is checked by `pnpm harness bench`, which sees the results of both.
fn revision_growth(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        let app = bench::app(db).await;
        let storage: Arc<dyn Storage> = app.storage();
        let eddie = app.as_user("eddie");
        let paula = app.as_user("paula");
        let site = Handle::new("demo-en").expect("a site handle");

        let before = storage
            .stats()
            .await
            .expect("the storage statistics before");
        let started = Instant::now();
        for i in 1..=GROWTH_ARTICLES {
            let leaf =
                LeafId::from_uuid(app.id(&article_name(i))).expect("a fixture id is never nil");
            let detail = eddie
                .read_json(
                    "leaf_get",
                    json!({ "leaf": leaf.to_string(), "site": "demo-en" }),
                )
                .await
                .unwrap_or_else(|error| panic!("eddie reads article {i}: {error}"));
            let mut version =
                Version::new(detail["version"].as_u64().expect("a version")).expect("at least 1");
            let mut body = detail["fields"]["body"].clone();
            assert!(
                body["content"]
                    .as_array()
                    .is_some_and(|content| !content.is_empty()),
                "article {i} has a body with paragraphs: {body}"
            );
            for k in 0..GROWTH_SAVES {
                let save = (i - 1) * GROWTH_SAVES + k;
                let mut words = bench::words(u64::from(save));
                let mut next =
                    |count: usize| words.by_ref().take(count).collect::<Vec<_>>().join(" ");
                let summary = next(20);
                body["content"][0] = json!({
                    "type": "paragraph",
                    "content": [ { "type": "text", "text": next(40) } ],
                });
                let mut fields = Map::new();
                fields.insert("summary".to_owned(), Value::from(summary));
                fields.insert("body".to_owned(), body.clone());
                let saved = eddie
                    .dispatch(UpdateLeaf {
                        leaf,
                        site: site.clone(),
                        base_version: version,
                        fields: Some(fields),
                        slug: None,
                        autosave_run: None,
                    })
                    .await
                    .unwrap_or_else(|error| panic!("save {k} of article {i} failed: {error}"));
                version = saved.version;
            }
            paula
                .dispatch(PublishLeaf {
                    leaf,
                    site: site.clone(),
                    base_version: version,
                })
                .await
                .unwrap_or_else(|error| panic!("the publish of article {i} failed: {error}"));
        }
        let took = milliseconds(started.elapsed());
        let after = storage.stats().await.expect("the storage statistics after");

        let revisions_added = after.revisions.count - before.revisions.count;
        let revision_bytes_added = after.revisions.bytes.saturating_sub(before.revisions.bytes);
        let content_bytes =
            after.drafts.bytes + after.live.bytes + after.scheduled.bytes + after.revisions.bytes;
        let growth = json!({
            "before": stats_json(&before),
            "after": stats_json(&after),
            "revisions_added": revisions_added,
            "revision_bytes_added": revision_bytes_added,
            "bytes_per_added_revision": ratio(revision_bytes_added, revisions_added),
            "revisions_per_localization": ratio(after.revisions.count, after.localizations),
            "revisions_share": ratio(after.revisions.bytes, content_bytes),
            "database_bytes_before": before.database_bytes,
            "database_bytes_after": after.database_bytes,
        });
        assert_eq!(
            revisions_added,
            u64::from(GROWTH_REVISIONS),
            "the revisions the workload added on {}: {growth}",
            db.name()
        );
        assert!(
            revision_bytes_added > 0,
            "the workload added no revision bytes on {}: {growth}",
            db.name()
        );
        assert_eq!(
            (after.drafts.count, after.leaves),
            (before.drafts.count, before.leaves),
            "the workload changed the working drafts or the leaves on {}: {growth}",
            db.name()
        );

        // The process ends without destructors: the app and its database go here.
        drop((eddie, paula, storage));
        drop(app);
        Measurement {
            value: took,
            rounds: vec![took],
            samples: GROWTH_REVISIONS,
            extra: json!({ "revision_growth": growth }),
        }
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

/// The warm-up resets of the test-mode reset, and its timed ones.
const RESET_WARMUPS: u32 = 5;
const RESET_SAMPLES: u32 = 50;

/// The saves before every reset.
const SAVES_BEFORE_RESET: u32 = 20;

/// The test-mode reset: the `ux` seed served in process; before every sample, untimed, 20
/// `UpdateLeaf` dispatches by `eddie` on `leaf.contact` (`demo-en`), each on the version the one
/// before returned; then `POST /__oxleaf/test/reset`, timed from the request to its answer. The
/// value is the nearest-rank p95 of the 50 timed resets after 5 warm-ups, which are one round. An
/// answer other than 204 fails the benchmark.
fn test_mode_reset(db: Db) -> BoxFuture<'static, Measurement> {
    Box::pin(async move {
        let app = TestApp::builder().fixture(Fixture::Ux).db(db).build().await;
        let contact = app.id("leaf.contact").to_string();
        let eddie = app.as_user("eddie");
        let mut times = Vec::with_capacity(RESET_SAMPLES as usize);
        for sample in 0..RESET_WARMUPS + RESET_SAMPLES {
            let detail = eddie
                .read_json("leaf_get", json!({ "leaf": contact, "site": "demo-en" }))
                .await
                .unwrap_or_else(|error| panic!("sample {sample}: eddie reads contact: {error}"));
            let mut version = detail["version"].clone();
            for save in 0..SAVES_BEFORE_RESET {
                let saved = eddie
                    .dispatch_json(
                        "leaf_update",
                        json!({
                            "leaf": contact,
                            "site": "demo-en",
                            "base_version": version,
                            "fields": { "title": format!("Contact {sample}.{save}") },
                        }),
                    )
                    .await
                    .unwrap_or_else(|error| panic!("sample {sample}: save {save}: {error}"));
                version = saved["version"].clone();
            }

            let request = app.request("POST", "/__oxleaf/test/reset");
            let started = Instant::now();
            let response = request.send().await;
            let elapsed = started.elapsed();

            assert_eq!(response.status, 204, "sample {sample}: {}", response.text());
            if sample >= RESET_WARMUPS {
                times.push(milliseconds(elapsed));
            }
        }
        times.sort_by(f64::total_cmp);
        let value = bench::nearest_rank_p95(&times);

        // The process ends without destructors: the app and its database go here.
        drop(app);
        Measurement {
            value,
            rounds: vec![value],
            samples: RESET_SAMPLES,
            extra: json!({}),
        }
    })
}

fn main() {
    bench::main(BENCHES);
}
