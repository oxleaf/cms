//! One database per test.
//!
//! The first test of a test binary that asks for a seed builds a template: a database with every
//! migration run and the seed loaded. Later tests copy it. A template is identified by
//! `<seed>_<key>`; the key changes whenever the test binary is rebuilt. An app without a seed
//! copies the template `empty_<key>`, an app built from `Fixture::Ux` the template `ux_<key>`, one
//! built from `Fixture::Bench10k` the template `bench_10k_<key>`.
//!
//! Each test copies its seed's assets from `target/harness/templates/<seed>_<key>.assets/<db>/`.
//! Apps without a seed start with an empty asset directory.
//!
//! | | Template | One test's database | A benchmark's database |
//! |---|---|---|---|
//! | SQLite | `target/harness/templates/<seed>_<key>.sqlite` | `target/harness/db/t_<12 hex>.sqlite` | `target/harness/db/bench_<12 hex>.sqlite` |
//! | Postgres | the database `oxleaf_tpl_<seed>_<key>` | the database `oxleaf_t_<12 hex>` | the database `oxleaf_bench_<12 hex>` |

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use laravel::config::database::{ConnectionConfig, Database as DatabaseConfig};
use laravel::db::{Connection, DatabaseError, DatabaseManager};

use super::{Db, Fixture, paths};
use crate::storage::KitStatement;

/// The variable that holds the URL of the harness's Postgres cluster.
pub(super) const PG_URL_VARIABLE: &str = "OXLEAF_TEST_PG_URL";

/// The advisory lock the kit holds on the maintenance database around every statement that
/// creates, renames or drops a template: Postgres refuses two concurrent copies of one template.
const ADVISORY_LOCK: i64 = 7301;

/// The seed name of the template without content.
const EMPTY_SEED: &str = "empty";

/// What a database name of one test starts with, a template's, and a benchmark's.
const TEST_PREFIX: &str = "oxleaf_t_";
const TEMPLATE_PREFIX: &str = "oxleaf_tpl_";
const BENCH_PREFIX: &str = "oxleaf_bench_";

/// Whom an app's database serves: one test, or one benchmark run. It decides the database's name,
/// so the harness's cleanup tells a leftover benchmark database from a test's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Purpose {
    Test,
    Bench,
}

impl Purpose {
    /// What the name of a SQLite copy starts with: `t_` or `bench_`.
    const fn file_prefix(self) -> &'static str {
        match self {
            Purpose::Test => "t_",
            Purpose::Bench => "bench_",
        }
    }

    /// What the name of a Postgres copy starts with.
    const fn database_prefix(self) -> &'static str {
        match self {
            Purpose::Test => TEST_PREFIX,
            Purpose::Bench => BENCH_PREFIX,
        }
    }
}

/// The length of a template key and of a test database's random name.
const KEY_LENGTH: usize = 12;

/// The database of one app. Dropping the value removes the database.
pub(crate) struct TestDb {
    db: Db,
    id: String,
    place: Place,
    /// The asset directory of this database's template, or `None` without a seed.
    assets: Option<PathBuf>,
}

enum Place {
    Sqlite { path: PathBuf, purpose: Purpose },
    Postgres { name: String, maintenance: String },
}

impl TestDb {
    /// A new database for one app: a copy of the template of `seed` (`empty_<key>` without a
    /// seed, `ux_<key>` for the UX fixture), which is built first when this test binary has
    /// none yet, named for its `purpose`.
    ///
    /// # Panics
    ///
    /// Panics with `OXLEAF_TEST_PG_URL is not set; run: pnpm harness pg start` when a Postgres
    /// database is asked for and the variable is not set, and when the database cannot be
    /// reached or the template cannot be built.
    pub(crate) async fn create(db: Db, seed: Option<Fixture>, purpose: Purpose) -> Self {
        let key = paths::template_key();
        let name = seed.map_or(EMPTY_SEED, Fixture::template_name);
        let assets = seed.map(|_| assets_template(db, name, key));
        match db {
            Db::Sqlite => {
                report_version(db, sqlite_version).await;
                let (id, path) = copy_sqlite_template(name, seed, key, purpose).await;
                Self {
                    db,
                    id,
                    place: Place::Sqlite { path, purpose },
                    assets,
                }
            }
            Db::Postgres => {
                let maintenance = std::env::var(PG_URL_VARIABLE).unwrap_or_else(|_| {
                    panic!("OXLEAF_TEST_PG_URL is not set; run: pnpm harness pg start")
                });
                let connection = database_connection(&maintenance);
                report_version(db, async || postgres_version(&connection).await).await;
                let id = paths::random_hex();
                let database = format!("{}{id}", purpose.database_prefix());
                copy_postgres_template(&connection, &maintenance, (name, seed), key, &database)
                    .await;
                connection.close().await;
                Self {
                    db,
                    id,
                    place: Place::Postgres {
                        name: database,
                        maintenance,
                    },
                    assets,
                }
            }
        }
    }

    pub(crate) const fn db(&self) -> Db {
        self.db
    }

    /// The random part of the database's name; the app's other directories carry it too.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// The asset disk content of the seed's template, which the app's asset directory starts as a
    /// copy of; `None` without a seed.
    pub(crate) fn assets_template(&self) -> Option<&Path> {
        self.assets.as_deref()
    }

    /// The value of `DATABASE_URL` for the app.
    pub(crate) fn url(&self) -> String {
        match &self.place {
            Place::Sqlite { path, purpose } => database_url_of(path, *purpose),
            Place::Postgres { name, maintenance } => database_url(maintenance, name),
        }
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        match &self.place {
            Place::Sqlite { path, .. } => {
                remove_sqlite_files(path);
                remove_sqlite_files(&super::snapshot::beside(path));
            }
            Place::Postgres { name, maintenance } => {
                let (name, maintenance) = (name.clone(), maintenance.clone());
                // On a thread of its own, with its own runtime: `drop` cannot wait for a future
                // on the test's runtime. What a crashed test leaves behind is removed by
                // `pnpm harness pg sweep`.
                let _ = std::thread::spawn(move || {
                    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        return;
                    };
                    runtime.block_on(async {
                        let connection = database_connection(&maintenance);
                        let _ = drop_database(&connection, &name).await;
                        connection.close().await;
                    });
                })
                .join();
            }
        }
    }
}

/// Writes the version of the database this process uses to
/// `target/harness/reports/database-version-<db>.txt`, once per process. The Rust gates copy it
/// into their report (`summary.database_version`).
async fn report_version(db: Db, version: impl AsyncFnOnce() -> String) {
    static REPORTED: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
    if REPORTED[db as usize].swap(true, Ordering::Relaxed) {
        return;
    }
    let reports = paths::harness_subdirectory("reports");
    let file = reports.join(format!("database-version-{}.txt", db.name()));
    // Many test processes write the same text; each replaces the file in one step.
    let scratch = reports.join(format!(
        "database-version-{}.txt.{}.tmp",
        db.name(),
        paths::random_hex()
    ));
    if std::fs::write(&scratch, format!("{}\n", version().await)).is_ok() {
        let _ = std::fs::rename(&scratch, &file);
    }
    let _ = std::fs::remove_file(&scratch);
}

/// A connection of the kit's own to the database `config` describes, with `base_path` for a
/// relative SQLite path. It sits on a `DatabaseManager` of its own, so no listener the app
/// registered with `db::listen` sees its statements; it has no reader, so a read never goes to a
/// replica; and it has one physical connection, which the pool hands out again for every
/// statement, so its statements run on one session (the framework has no public handle for one
/// session outside a transaction). It connects on its first statement.
///
/// # Panics
///
/// Panics when the configuration names a driver this build does not have.
pub(crate) fn kit_connection(mut config: ConnectionConfig, base_path: &Path) -> Connection {
    config.read = None;
    config.max_connections = 1;
    DatabaseManager::new(&DatabaseConfig::default(), base_path)
        .connect(config)
        .unwrap_or_else(|error| panic!("the test kit cannot open a database connection: {error:#}"))
}

/// A connection of the test kit's own to the database at `url`, such as the maintenance database
/// of the harness's Postgres cluster (`OXLEAF_TEST_PG_URL`). It sits on a `DatabaseManager` of its
/// own, so no listener an app registered with `db::listen` sees its statements, and has one
/// physical connection, so its statements share one session. It connects on its first statement;
/// close it (`close().await`) when done.
///
/// # Panics
///
/// Panics when the URL names a driver this build does not have.
#[must_use]
pub fn database_connection(url: &str) -> Connection {
    kit_connection(ConnectionConfig::new(url), &paths::harness_dir())
}

/// A kit connection (see [`kit_connection`]) to the database of an app's connection.
pub(crate) fn connection_beside(app: &Connection, base_path: &Path) -> Connection {
    kit_connection(app.configuration().clone(), base_path)
}

/// The first column of the first row a statement of the kit returns, as text.
async fn text_of(connection: &Connection, sql: &str) -> laravel::Result<String> {
    let rows = KitStatement::Connection(connection)
        .rows(sql, Vec::new())
        .await?;
    match rows.first() {
        Some(row) => row.try_get::<String>(0),
        None => Err(laravel::Error::msg(format!("{sql} returned no row"))),
    }
}

async fn sqlite_version() -> String {
    let connection = database_connection("sqlite::memory:");
    let version = text_of(&connection, "SELECT sqlite_version()")
        .await
        .unwrap_or_else(|error| panic!("cannot read the SQLite version: {error:#}"));
    connection.close().await;
    version
}

async fn postgres_version(connection: &Connection) -> String {
    text_of(connection, "SHOW server_version")
        .await
        .unwrap_or_else(|error| {
            panic!(
                "cannot read the Postgres version of the cluster of {PG_URL_VARIABLE}: {error:#}; run: pnpm harness pg start"
            )
        })
}

/// The exclusive file lock that guards building a template:
/// `target/harness/templates/<seed>_<key>.lock`. nextest runs every test in its own process, so
/// the processes of one test binary meet here.
///
/// The file's first line is the path of the test executable the key belongs to. It tells a
/// stale template (the executable was rebuilt or is gone) from the template of another test
/// binary that is in use right now.
struct TemplateLock {
    _file: File,
}

impl TemplateLock {
    fn acquire(templates: &Path, seed: &str, key: &str) -> Self {
        let path = lock_path(templates, seed, key);
        let file = open_lock_file(&path)
            .unwrap_or_else(|error| panic!("cannot open {}: {error}", path.display()));
        file.lock()
            .unwrap_or_else(|error| panic!("cannot lock {}: {error}", path.display()));
        Self { _file: file }
    }
}

fn lock_path(templates: &Path, seed: &str, key: &str) -> PathBuf {
    templates.join(format!("{seed}_{key}.lock"))
}

/// Opens the lock file, creating it with its owner line in one step: the file is written under
/// another name and linked into place, so no process ever sees it without that line.
fn open_lock_file(path: &Path) -> std::io::Result<File> {
    let open = || OpenOptions::new().read(true).write(true).open(path);
    if let Ok(file) = open() {
        return Ok(file);
    }
    let executable = std::env::current_exe()?;
    let scratch = path.with_extension(format!("lock.{}.tmp", paths::random_hex()));
    File::create(&scratch)?.write_all(format!("{}\n", executable.display()).as_bytes())?;
    // Fails when another process linked its file first; that file is as good as this one.
    let _ = std::fs::hard_link(&scratch, path);
    let _ = std::fs::remove_file(&scratch);
    open()
}

/// Decides whether the templates of another key may be removed.
///
/// `None`: they are in use. A test binary is building them right now, or the test executable
/// the key belongs to still exists unchanged, so its tests will copy them again. `Some`: they
/// are stale; the value holds that key's lock, when it has a lock file, while the caller removes
/// them.
fn claim_stale(templates: &Path, seed: &str, other_key: &str) -> Option<Option<File>> {
    let path = lock_path(templates, seed, other_key);
    let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&path) else {
        // Nothing says whose templates these are.
        return Some(None);
    };
    if file.try_lock().is_err() {
        return None;
    }
    let mut owner = String::new();
    let _ = file.read_to_string(&mut owner);
    let executable = owner.lines().next().unwrap_or_default();
    if paths::key_of(Path::new(executable)).as_deref() == Some(other_key) {
        None
    } else {
        Some(Some(file))
    }
}

/// The key in the rest of a template's name after `<seed>_`: twelve lower-case hex characters,
/// followed by nothing or by `separator`.
fn key_in(rest: &str, separator: char) -> Option<&str> {
    let key = rest.get(..KEY_LENGTH)?;
    let is_key = key
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    let ends = rest[KEY_LENGTH..]
        .chars()
        .next()
        .is_none_or(|next| next == separator);
    (is_key && ends).then_some(key)
}

/// Removes the SQLite templates, asset templates and lock files of `seed` with another key than
/// `own`, unless they are in use.
fn remove_stale_files(templates: &Path, seed: &str, own: &str) {
    let prefix = format!("{seed}_");
    let keys: BTreeSet<String> = std::fs::read_dir(templates)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let key = key_in(name.to_str()?.strip_prefix(&prefix)?, '.')?;
            (key != own).then(|| key.to_owned())
        })
        .collect();
    for other in keys {
        let Some(_claim) = claim_stale(templates, seed, &other) else {
            continue;
        };
        let stem = format!("{seed}_{other}");
        remove_sqlite_files(&templates.join(format!("{stem}.sqlite")));
        remove_sqlite_files(&templates.join(format!("{stem}.sqlite.build")));
        let _ = std::fs::remove_dir_all(templates.join(format!("{stem}.assets")));
        // Last: without its lock file, what is left of this key anywhere counts as stale.
        let _ = std::fs::remove_file(lock_path(templates, seed, &other));
    }
}

/// Drops the template databases of `seed` with another key than `own`, unless they are in use.
async fn remove_stale_databases(connection: &Connection, templates: &Path, seed: &str, own: &str) {
    let prefix = format!("{TEMPLATE_PREFIX}{seed}_");
    let names: Vec<String> = KitStatement::Connection(connection)
        .rows(
            "SELECT datname::text AS name FROM pg_database ORDER BY datname",
            Vec::new(),
        )
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(|row| row.try_get::<String>("name").ok())
        .collect();
    for name in names {
        let Some(other) = name
            .strip_prefix(&prefix)
            .and_then(|rest| key_in(rest, '_'))
        else {
            continue;
        };
        if other == own {
            continue;
        }
        let Some(_claim) = claim_stale(templates, seed, other) else {
            continue;
        };
        let _ = with_advisory_lock(connection, &drop_statement(&name)).await;
        let _ = std::fs::remove_file(lock_path(templates, seed, other));
    }
}

/// A parity test can build the SQLite template while another test copies the Postgres assets.
fn assets_template(db: Db, seed: &str, key: &str) -> PathBuf {
    paths::harness_subdirectory("templates")
        .join(format!("{seed}_{key}.assets"))
        .join(db.name())
}

/// Runs the migrations and loads the seed. Publish the assets before the database so a test
/// that finds the completed database can copy its assets immediately.
async fn build_template(db: Db, url: &str, seed: Option<Fixture>, name: &str, key: &str) {
    super::app::migrate(db, url).await;
    if let Some(seed) = seed {
        let assets = assets_template(db, name, key);
        let building = assets.with_extension("build");
        let _ = std::fs::remove_dir_all(&building);
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&building)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", building.display()));
        super::app::load_seed(db, url, seed, &building).await;
        std::fs::rename(&building, &assets).unwrap_or_else(|error| {
            panic!(
                "cannot move the template's assets to {}: {error}",
                assets.display()
            )
        });
    }
}

/// `sqlite://<absolute path>?mode=rwc`, the form the framework's `DATABASE_URL` takes. A
/// benchmark's database also sets `synchronous=full`, the setting of a production database, which
/// the benchmarks measure; the framework's default is `NORMAL`.
fn database_url_of(path: &Path, purpose: Purpose) -> String {
    match purpose {
        Purpose::Test => sqlite_url(path),
        Purpose::Bench => format!("{}&synchronous=full", sqlite_url(path)),
    }
}

/// `sqlite://<absolute path>?mode=rwc`, the form the framework's `DATABASE_URL` takes.
fn sqlite_url(path: &Path) -> String {
    let mut encoded = String::new();
    for character in path.to_string_lossy().chars() {
        match character {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3F"),
            '#' => encoded.push_str("%23"),
            ' ' => encoded.push_str("%20"),
            other => encoded.push(other),
        }
    }
    format!("sqlite://{encoded}?mode=rwc")
}

/// Removes a SQLite database file and what SQLite may have left beside it.
fn remove_sqlite_files(path: &Path) {
    let _ = std::fs::remove_file(path);
    remove_sidecars(path);
}

/// The file SQLite keeps beside the database at `path` with `suffix` (`-wal`, `-shm`, `-journal`).
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut beside = path.as_os_str().to_owned();
    beside.push(suffix);
    PathBuf::from(beside)
}

/// Removes the files SQLite may have left beside the database at `path`: before a file is
/// renamed, copied or linked to `path`, a stale `-wal` of an earlier file there would otherwise be
/// read as part of the new one.
fn remove_sidecars(path: &Path) {
    for suffix in ["-journal", "-wal", "-shm"] {
        let _ = std::fs::remove_file(sidecar(path, suffix));
    }
}

/// Panics when committed rows of the SQLite file at `path` may still sit in its `-wal` file. The
/// framework opens SQLite files in WAL mode, and the last connection that closes moves the
/// `-wal` file into the database and removes it; a `-wal` file with content means a connection to
/// the file is still open, and a rename or copy of the file alone would lose those rows.
fn assert_closed(path: &Path) {
    let wal = sidecar(path, "-wal");
    let pending = std::fs::metadata(&wal).is_ok_and(|metadata| metadata.len() > 0);
    assert!(
        !pending,
        "{} still has a connection open: its -wal file holds rows the file does not",
        path.display()
    );
}

/// Builds the SQLite template `<seed>_<key>` of this test binary when it is missing, and returns
/// its path. `fixture` is the seed whose content it holds (none for `empty`).
async fn sqlite_template(seed: &str, fixture: Option<Fixture>, key: &str) -> PathBuf {
    let templates = paths::harness_subdirectory("templates");
    let template = templates.join(format!("{seed}_{key}.sqlite"));
    if template.is_file() {
        return template;
    }
    let _lock = TemplateLock::acquire(&templates, seed, key);
    if template.is_file() {
        // Another test of this binary built it while this one waited for the lock.
        return template;
    }
    // The key is new: the templates an older build of this binary left are of no use any more.
    remove_stale_files(&templates, seed, key);
    // Built under another name and renamed, so a template that exists is always complete.
    let building = templates.join(format!("{seed}_{key}.sqlite.build"));
    remove_sqlite_files(&building);
    // Every connection of the apps that build it is closed when this returns.
    build_template(Db::Sqlite, &sqlite_url(&building), fixture, seed, key).await;
    assert_closed(&building);
    remove_sidecars(&template);
    std::fs::rename(&building, &template).unwrap_or_else(|error| {
        panic!(
            "cannot move the template to {}: {error}",
            template.display()
        )
    });
    template
}

/// Copies the template to `target/harness/db/t_<12 random hex>.sqlite`, or `bench_<…>.sqlite` for a
/// benchmark.
async fn copy_sqlite_template(
    seed: &str,
    fixture: Option<Fixture>,
    key: &str,
    purpose: Purpose,
) -> (String, PathBuf) {
    let databases = paths::harness_subdirectory("db");
    let mut attempts = 0;
    loop {
        attempts += 1;
        let template = sqlite_template(seed, fixture, key).await;
        let id = paths::random_hex();
        let path = databases.join(format!("{}{id}.sqlite", purpose.file_prefix()));
        if path.exists() {
            continue;
        }
        // No connection to a template is open: the apps that built it closed theirs before it
        // was renamed into place, and no test opens it.
        remove_sidecars(&path);
        match std::fs::copy(&template, &path) {
            Ok(_) => {
                if fixture.is_some() {
                    snapshot_of_seed(&template, &path);
                }
                return (id, path);
            }
            // The template went away between the check and the copy; build it again, once.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && attempts < 2 => {}
            Err(error) => panic!(
                "cannot copy the template {} to {}: {error}",
                template.display(),
                path.display()
            ),
        }
    }
}

/// Gives the copy of a seed's template its fixture snapshot: the template holds exactly the state
/// right after the seed was loaded, so it is the snapshot. A hard link costs no space; the snapshot
/// is only read, and a newer snapshot replaces the file instead of writing into it.
fn snapshot_of_seed(template: &Path, copy: &Path) {
    let snapshot = super::snapshot::beside(copy);
    remove_sidecars(&snapshot);
    if std::fs::hard_link(template, &snapshot).is_err() {
        std::fs::copy(template, &snapshot).unwrap_or_else(|error| {
            panic!(
                "cannot write the fixture snapshot {}: {error}",
                snapshot.display()
            )
        });
    }
}

/// The cluster's URL with another database name.
fn database_url(maintenance: &str, name: &str) -> String {
    let (base, query) = match maintenance.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (maintenance, None),
    };
    let authority_end = base.find("://").map_or(0, |at| at + 3);
    let server = match base[authority_end..].find('/') {
        Some(slash) => &base[..authority_end + slash],
        None => base,
    };
    match query {
        Some(query) => format!("{server}/{name}?{query}"),
        None => format!("{server}/{name}"),
    }
}

/// A database name as an SQL identifier.
fn identifier(name: &str) -> String {
    assert!(
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'),
        "{name:?} is not a database name of the test kit"
    );
    format!("\"{name}\"")
}

fn drop_statement(name: &str) -> String {
    // A database a pool still holds sessions on is dropped all the same.
    format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", identifier(name))
}

async fn drop_database(connection: &Connection, name: &str) -> laravel::Result<()> {
    KitStatement::Connection(connection)
        .unprepared(&drop_statement(name))
        .await
}

/// Runs one statement while holding `pg_advisory_lock(7301)` on the maintenance database. The lock
/// belongs to a session, so the lock, the statement and the unlock run on the one physical
/// connection of a kit connection (see [`kit_connection`]).
async fn with_advisory_lock(connection: &Connection, statement: &str) -> laravel::Result<()> {
    let mut maintenance = KitStatement::Connection(connection);
    maintenance
        .execute("SELECT pg_advisory_lock($1)", vec![ADVISORY_LOCK.into()])
        .await?;
    let result = maintenance.unprepared(statement).await;
    let unlocked = maintenance
        .execute("SELECT pg_advisory_unlock($1)", vec![ADVISORY_LOCK.into()])
        .await
        .map(drop);
    result.and(unlocked)
}

async fn database_exists(connection: &Connection, name: &str) -> bool {
    !KitStatement::Connection(connection)
        .rows(
            "SELECT 1 AS found FROM pg_database WHERE datname = $1",
            vec![name.into()],
        )
        .await
        .unwrap_or_else(|error| {
            panic!(
                "cannot list the databases of the Postgres cluster of {PG_URL_VARIABLE}: {error:#}; run: pnpm harness pg start"
            )
        })
        .is_empty()
}

/// Whether `error` is Postgres's "the database does not exist" (`3D000`).
fn is_missing_database(error: &laravel::Error) -> bool {
    error
        .downcast_ref::<DatabaseError>()
        .and_then(DatabaseError::as_server_error)
        .is_some_and(|server| server.code.as_deref() == Some("3D000"))
}

/// Builds the Postgres template `oxleaf_tpl_<seed>_<key>` of this test binary when it is
/// missing, and returns its name. `fixture` is the seed whose content it holds (none for
/// `empty`).
async fn postgres_template(
    connection: &Connection,
    maintenance: &str,
    (seed, fixture): (&str, Option<Fixture>),
    key: &str,
) -> String {
    let template = format!("{TEMPLATE_PREFIX}{seed}_{key}");
    if database_exists(connection, &template).await {
        return template;
    }
    let templates = paths::harness_subdirectory("templates");
    let _lock = TemplateLock::acquire(&templates, seed, key);
    if database_exists(connection, &template).await {
        // Another test of this binary built it while this one waited for the lock.
        return template;
    }
    // The key is new: the templates an older build of this binary left are of no use any more.
    remove_stale_databases(connection, &templates, seed, key).await;
    // Built under another name and renamed, so a template that exists is always complete.
    let building = format!("{template}_build");
    let built = async {
        with_advisory_lock(connection, &drop_statement(&building)).await?;
        with_advisory_lock(
            connection,
            &format!("CREATE DATABASE {}", identifier(&building)),
        )
        .await
    }
    .await;
    if let Err(error) = built {
        panic!("cannot create the template database {building}: {error}");
    }
    build_template(
        Db::Postgres,
        &database_url(maintenance, &building),
        fixture,
        seed,
        key,
    )
    .await;
    let rename = format!(
        "ALTER DATABASE {} RENAME TO {}",
        identifier(&building),
        identifier(&template)
    );
    if let Err(error) = with_advisory_lock(connection, &rename).await {
        panic!("cannot rename the template database {building}: {error}");
    }
    template
}

/// Creates the database `name` as a copy of the template.
async fn copy_postgres_template(
    connection: &Connection,
    maintenance: &str,
    seed: (&str, Option<Fixture>),
    key: &str,
    name: &str,
) {
    let mut attempts = 0;
    loop {
        attempts += 1;
        let template = postgres_template(connection, maintenance, seed, key).await;
        let copy = format!(
            "CREATE DATABASE {} TEMPLATE {}",
            identifier(name),
            identifier(&template)
        );
        match with_advisory_lock(connection, &copy).await {
            Ok(()) => return,
            // The template went away between the check and the copy (`pg sweep`); build it
            // again, once. `3D000` is "the database does not exist".
            Err(error) if is_missing_database(&error) && attempts < 2 => {}
            Err(error) => {
                panic!("cannot create the database {name} from the template {template}: {error}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_url_keeps_the_server_and_the_options_and_names_another_database() {
        assert_eq!(
            database_url(
                "postgres://oxleaf@127.0.0.1:54329/postgres",
                "oxleaf_t_0123456789ab"
            ),
            "postgres://oxleaf@127.0.0.1:54329/oxleaf_t_0123456789ab"
        );
        assert_eq!(
            database_url(
                "postgres://oxleaf@127.0.0.1:54419/postgres?sslmode=disable",
                "x"
            ),
            "postgres://oxleaf@127.0.0.1:54419/x?sslmode=disable"
        );
        assert_eq!(
            database_url("postgres://oxleaf@127.0.0.1:54329", "x"),
            "postgres://oxleaf@127.0.0.1:54329/x"
        );
    }

    #[test]
    fn a_sqlite_url_escapes_what_would_end_the_path() {
        assert_eq!(
            sqlite_url(Path::new("/tmp/a b/t_1?#%.sqlite")),
            "sqlite:///tmp/a%20b/t_1%3F%23%25.sqlite?mode=rwc"
        );
        assert_eq!(
            database_url_of(Path::new("/tmp/t_1.sqlite"), Purpose::Test),
            "sqlite:///tmp/t_1.sqlite?mode=rwc"
        );
        assert_eq!(
            database_url_of(Path::new("/tmp/bench_1.sqlite"), Purpose::Bench),
            "sqlite:///tmp/bench_1.sqlite?mode=rwc&synchronous=full"
        );
    }

    #[test]
    fn a_sqlite_file_with_rows_in_its_wal_file_is_not_closed() {
        let scratch = Scratch::new();
        let path = scratch.0.join("t.sqlite");
        std::fs::write(&path, "db").expect("a file");
        assert_closed(&path);
        std::fs::write(sidecar(&path, "-wal"), "").expect("an empty wal file");
        assert_closed(&path);
        std::fs::write(sidecar(&path, "-wal"), "rows").expect("a wal file");
        let open = std::panic::catch_unwind(|| assert_closed(&path));
        assert!(open.is_err(), "a -wal file with content passed");
        remove_sidecars(&path);
        assert_eq!(scratch.names(), ["t.sqlite"]);
    }

    #[test]
    fn a_key_is_twelve_lower_case_hex_characters_before_the_separator() {
        assert_eq!(key_in("0123456789ab.sqlite", '.'), Some("0123456789ab"));
        assert_eq!(key_in("0123456789ab", '_'), Some("0123456789ab"));
        assert_eq!(key_in("0123456789ab_build", '_'), Some("0123456789ab"));
        assert_eq!(key_in("0123456789abc.sqlite", '.'), None);
        assert_eq!(key_in("0123456789AB.sqlite", '.'), None);
        assert_eq!(key_in("big_0123456789ab.sqlite", '.'), None);
        assert_eq!(key_in("0123", '.'), None);
    }

    #[test]
    #[should_panic(expected = "is not a database name of the test kit")]
    fn a_name_with_a_quote_is_no_identifier() {
        let _ = identifier("x\"; DROP DATABASE postgres; --");
    }

    /// A directory under `target/harness/tmp`, removed when the value is dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let directory = paths::harness_subdirectory("tmp")
                .join(format!("templates_{}", paths::random_hex()));
            std::fs::create_dir_all(&directory).expect("a scratch directory");
            Self(directory)
        }

        fn write(&self, name: &str, content: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
            std::fs::write(path, content).expect("a file");
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .expect("the scratch directory")
                .map(|entry| {
                    entry
                        .expect("an entry")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn this_executable() -> String {
        std::env::current_exe()
            .expect("the test executable")
            .display()
            .to_string()
    }

    #[test]
    fn a_template_with_another_key_is_removed_unless_a_test_binary_still_uses_it() {
        let templates = Scratch::new();
        let own = "aaaaaaaaaaaa";
        let live = paths::template_key();
        assert_ne!(own, live);

        // This binary's own templates.
        templates.write("empty_aaaaaaaaaaaa.sqlite", "own");
        templates.write(
            "empty_aaaaaaaaaaaa.lock",
            &format!("{}\n", this_executable()),
        );
        // Nothing says whose these are.
        templates.write("empty_000000000000.sqlite", "stale");
        templates.write("empty_000000000000.sqlite-journal", "stale");
        templates.write("empty_000000000000.sqlite.build", "stale");
        templates.write("empty_000000000000.assets/a/b.txt", "stale");
        // The test executable is gone.
        templates.write("empty_111111111111.sqlite", "stale");
        templates.write("empty_111111111111.lock", "/no/such/test/executable\n");
        // The test executable was rebuilt: its key is another one now.
        templates.write("empty_222222222222.sqlite", "stale");
        templates.write(
            "empty_222222222222.lock",
            &format!("{}\n", this_executable()),
        );
        // Another test binary, unchanged since it built its template.
        templates.write(&format!("empty_{live}.sqlite"), "in use");
        templates.write(
            &format!("empty_{live}.lock"),
            &format!("{}\n", this_executable()),
        );
        // Another test binary that is building its template right now: it holds the lock.
        templates.write("empty_333333333333.sqlite.build", "in use");
        templates.write("empty_333333333333.lock", "/no/such/test/executable\n");
        let building =
            File::open(templates.0.join("empty_333333333333.lock")).expect("the lock file");
        building.lock().expect("the lock");
        // Other seeds, and a name that only looks like this seed's.
        templates.write("ux_000000000000.sqlite", "another seed");
        templates.write("empty_big_000000000000.sqlite", "another seed");
        templates.write("empty_notes.txt", "not a template");

        remove_stale_files(&templates.0, "empty", own);

        let mut expected = vec![
            "empty_333333333333.lock".to_owned(),
            "empty_333333333333.sqlite.build".to_owned(),
            "empty_aaaaaaaaaaaa.lock".to_owned(),
            "empty_aaaaaaaaaaaa.sqlite".to_owned(),
            "empty_big_000000000000.sqlite".to_owned(),
            "empty_notes.txt".to_owned(),
            format!("empty_{live}.lock"),
            format!("empty_{live}.sqlite"),
            "ux_000000000000.sqlite".to_owned(),
        ];
        expected.sort();
        assert_eq!(templates.names(), expected);

        // Once the build is over, that template is judged by its owner like any other.
        drop(building);
        remove_stale_files(&templates.0, "empty", own);
        assert!(
            !templates
                .names()
                .iter()
                .any(|name| name.starts_with("empty_333333333333"))
        );
    }

    #[test]
    fn a_lock_file_names_its_test_executable_from_the_moment_it_exists() {
        let templates = Scratch::new();

        let lock = TemplateLock::acquire(&templates.0, "empty", "aaaaaaaaaaaa");

        assert_eq!(templates.names(), ["empty_aaaaaaaaaaaa.lock"]);
        assert_eq!(
            std::fs::read_to_string(templates.0.join("empty_aaaaaaaaaaaa.lock"))
                .expect("the lock file"),
            format!("{}\n", this_executable())
        );
        // While it is held, nobody else can claim the key's templates.
        assert!(claim_stale(&templates.0, "empty", "aaaaaaaaaaaa").is_none());
        drop(lock);
        // Afterwards the owner decides: this executable has another key than `aaaaaaaaaaaa`.
        assert!(claim_stale(&templates.0, "empty", "aaaaaaaaaaaa").is_some());
        // And a key without a lock file belongs to nobody.
        assert!(matches!(
            claim_stale(&templates.0, "empty", "bbbbbbbbbbbb"),
            Some(None)
        ));
    }

    /// The migrations `OxleafServiceProvider` registers: the six storage files, the applied content
    /// migrations, the eight of the users, tokens, audit log, presence and schedules, and the six of
    /// the asset library. A template has run every one of them.
    const OXLEAF_MIGRATIONS: i64 = 23;

    /// The number of rows of the `migrations` table of the database at `url`, read on a kit
    /// connection that is closed again before this returns.
    async fn migrations_at(url: &str) -> i64 {
        let connection = database_connection(url);
        let rows = KitStatement::Connection(&connection)
            .rows("SELECT COUNT(*) AS n FROM migrations", Vec::new())
            .await
            .expect("the migrations table exists");
        connection.close().await;
        rows[0].try_get::<i64>("n").expect("a count")
    }

    /// The number of rows of the `migrations` table of a SQLite file.
    async fn migrations_in(path: &Path) -> i64 {
        migrations_at(&sqlite_url(path)).await
    }

    #[laravel::test]
    async fn a_new_key_builds_its_sqlite_template_once_and_removes_the_stale_one() {
        // A seed name of its own keeps this test apart from every other test's templates.
        let seed = format!("kit{}", paths::random_hex());
        let key = paths::template_key();
        let templates = paths::harness_subdirectory("templates");
        let stale = templates.join(format!("{seed}_000000000000.sqlite"));
        std::fs::write(&stale, "stale").expect("a stale template");

        // Two tests of one binary ask at the same time, each on its own thread and runtime.
        let builders: Vec<_> = (0..2)
            .map(|_| {
                let seed = seed.clone();
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a runtime")
                        .block_on(sqlite_template(&seed, None, key))
                })
            })
            .collect();
        let built: Vec<PathBuf> = builders
            .into_iter()
            .map(|builder| builder.join().expect("the template is built"))
            .collect();

        let template = templates.join(format!("{seed}_{key}.sqlite"));
        assert_eq!(built, [template.clone(), template.clone()]);
        assert!(!stale.exists(), "the stale template is still there");
        assert!(
            !templates
                .join(format!("{seed}_{key}.sqlite.build"))
                .exists()
        );
        assert_eq!(migrations_in(&template).await, OXLEAF_MIGRATIONS);

        // A later test finds the template and builds nothing.
        let before = std::fs::metadata(&template)
            .expect("the template")
            .modified()
            .expect("a time");
        assert_eq!(sqlite_template(&seed, None, key).await, template);
        let after = std::fs::metadata(&template)
            .expect("the template")
            .modified()
            .expect("a time");
        assert_eq!(before, after);

        // A test's database is a copy under target/harness/db.
        let (id, copy) = copy_sqlite_template(&seed, None, key, Purpose::Test).await;
        assert_eq!(
            copy,
            paths::harness_dir()
                .join("db")
                .join(format!("t_{id}.sqlite"))
        );
        assert_eq!(migrations_in(&copy).await, OXLEAF_MIGRATIONS);
        // A benchmark's database is a copy named `bench_<hex>`.
        let (bench_id, bench_copy) = copy_sqlite_template(&seed, None, key, Purpose::Bench).await;
        assert_eq!(
            bench_copy,
            paths::harness_dir()
                .join("db")
                .join(format!("bench_{bench_id}.sqlite"))
        );
        assert_eq!(migrations_in(&bench_copy).await, OXLEAF_MIGRATIONS);

        remove_sqlite_files(&bench_copy);
        remove_sqlite_files(&copy);
        remove_sqlite_files(&template);
        let _ = std::fs::remove_file(lock_path(&templates, &seed, key));
    }

    async fn names_like(connection: &Connection, prefix: &str) -> Vec<String> {
        KitStatement::Connection(connection)
            .rows(
                "SELECT datname::text AS name FROM pg_database \
                 WHERE starts_with(datname::text, CAST($1 AS text)) ORDER BY datname",
                vec![prefix.into()],
            )
            .await
            .expect("the databases are listed")
            .iter()
            .map(|row| row.try_get::<String>("name").expect("a name"))
            .collect()
    }

    #[laravel::test]
    async fn the_two_databases_keep_separate_assets_for_the_same_seed() {
        crate::testing::skip_unless_db!(Db::Postgres);
        let postgres = TestDb::create(Db::Postgres, Some(Fixture::Ux), Purpose::Test).await;
        let sqlite = TestDb::create(Db::Sqlite, Some(Fixture::Ux), Purpose::Test).await;

        let postgres = postgres.assets_template().expect("the Postgres assets");
        let sqlite = sqlite.assets_template().expect("the SQLite assets");
        assert_ne!(postgres, sqlite);
        let hero = crate::testing::fixture_id("asset.heroMountains");
        let original = format!("assets/{hero}/hero-mountains.jpg");
        assert!(postgres.join(&original).is_file());
        assert!(sqlite.join(&original).is_file());
    }

    #[laravel::test]
    async fn a_new_key_builds_its_postgres_template_and_drops_the_stale_one() {
        crate::testing::skip_unless_db!(Db::Postgres);
        let maintenance = std::env::var(PG_URL_VARIABLE).expect("the cluster's URL");
        let connection = database_connection(&maintenance);
        // A seed name of its own keeps this test apart from every other test's templates.
        let seed = format!("kit{}", paths::random_hex());
        let key = paths::template_key();
        let prefix = format!("{TEMPLATE_PREFIX}{seed}_");
        let scratch = Scratch::new();

        let create = async |connection: &Connection, key: &str| {
            let statement = format!("CREATE DATABASE {}", identifier(&format!("{prefix}{key}")));
            with_advisory_lock(connection, &statement)
                .await
                .expect("a template database");
        };

        // Nothing says whose the first is. The second is a half-built template of a test
        // executable that is gone. The third is in use: its lock file names an executable that
        // still has that key.
        create(&connection, "000000000000").await;
        create(&connection, "111111111111_build").await;
        create(&connection, key).await;
        scratch.write(
            &format!("{seed}_111111111111.lock"),
            "/no/such/test/executable\n",
        );
        scratch.write(
            &format!("{seed}_{key}.lock"),
            &format!("{}\n", this_executable()),
        );

        remove_stale_databases(&connection, &scratch.0, &seed, "aaaaaaaaaaaa").await;

        assert_eq!(
            names_like(&connection, &prefix).await,
            [format!("{prefix}{key}")]
        );
        assert_eq!(scratch.names(), [format!("{seed}_{key}.lock")]);

        // Now the real thing: this binary has no template of the seed yet, and one is stale.
        drop_database(&connection, &format!("{prefix}{key}"))
            .await
            .expect("the database is dropped");
        create(&connection, "000000000000").await;

        let template = postgres_template(&connection, &maintenance, (&seed, None), key).await;

        assert_eq!(template, format!("{prefix}{key}"));
        // Building it dropped the template without an owner and left no half-built database.
        assert_eq!(
            names_like(&connection, &prefix).await,
            std::slice::from_ref(&template)
        );

        // A test's database is a copy of it, with every migration run.
        let name = format!("{TEST_PREFIX}{}", paths::random_hex());
        copy_postgres_template(&connection, &maintenance, (&seed, None), key, &name).await;
        assert_eq!(
            migrations_at(&database_url(&maintenance, &name)).await,
            OXLEAF_MIGRATIONS
        );

        drop_database(&connection, &name)
            .await
            .expect("the copy is dropped");
        drop_database(&connection, &template)
            .await
            .expect("the template is dropped");
        assert!(names_like(&connection, &prefix).await.is_empty());
        assert!(!database_exists(&connection, &name).await);
        let _ = std::fs::remove_file(lock_path(
            &paths::harness_subdirectory("templates"),
            &seed,
            key,
        ));
        connection.close().await;
    }

    #[laravel::test]
    async fn a_copy_builds_the_postgres_template_again_when_it_was_swept() {
        crate::testing::skip_unless_db!(Db::Postgres);
        let maintenance = std::env::var(PG_URL_VARIABLE).expect("the cluster's URL");
        let connection = database_connection(&maintenance);
        let seed = format!("kit{}", paths::random_hex());
        let key = paths::template_key();
        let template = postgres_template(&connection, &maintenance, (&seed, None), key).await;

        // `pnpm harness pg sweep` drops templates between two runs.
        drop_database(&connection, &template)
            .await
            .expect("the template is dropped");
        let name = format!("{TEST_PREFIX}{}", paths::random_hex());
        copy_postgres_template(&connection, &maintenance, (&seed, None), key, &name).await;

        assert!(database_exists(&connection, &name).await);
        assert!(database_exists(&connection, &template).await);

        drop_database(&connection, &name)
            .await
            .expect("the copy is dropped");
        drop_database(&connection, &template)
            .await
            .expect("the template is dropped");
        let _ = std::fs::remove_file(lock_path(
            &paths::harness_subdirectory("templates"),
            &seed,
            key,
        ));
        connection.close().await;
    }
}
