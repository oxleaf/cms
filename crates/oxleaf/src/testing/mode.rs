//! Test mode: the state an app keeps when it runs with the cargo feature `testing` and
//! `OXLEAF_TEST_MODE=1`, and the operations that the test-mode endpoints and the test kit share.
//!
//! Whether test mode is on is the provider's to read from test mode's own section
//! (`TestModeConfig`, [`is_on`]), which no app can change. Test mode's registrations sit behind one
//! entry point, [`register`], which the provider calls once with the cargo feature `testing`: the
//! fixture commands in every such app, and in test mode the test clock, the mailbox, the
//! [`FaultRegistry`], the asset disk's `Faults`, the recorded queue jobs ([`QueuedJobs`]),
//! [`TestMode`] and the endpoints of `endpoints.rs`. Each is an explicit registration, never a
//! discovered `#[singleton]`, `#[command]` or `#[listener]`: `app.discover` would register those
//! whatever `OXLEAF_TEST_MODE` says. Its one other hook is [`configure`], in the provider's `config`
//! phase, for what only that phase can change. None of the operations is an action: no audit
//! entry, no write-log entry, no event.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use laravel::config::Config;
use laravel::config::filesystems::DiskConfig;
use laravel::container::Registrar;
use laravel::time::Timestamp;

use super::Fixture;
use super::faults::FaultRegistry;
use super::mail::Mailbox;
use super::seed::{AppSeeds, RegisteredSeed};
use crate::Oxleaf;
use crate::action::{CatchUnwind, Observer, WriteLog};
use crate::asset::GenerateTransforms;
use crate::auth::{SessionStarted, UserStatus};
use crate::clock::{Clock, TestClock};
use crate::embed::CopyEmbedPoster;
use crate::install::TestModeConfig;
use crate::storage::Storage;

/// What the test kit hands the provider: its event observers, the seed it loaded, and what a reset
/// empties outside the container; and the registration of the fixture `OXLEAF_FIXTURE` names, which
/// the provider fills in its `config` phase.
#[derive(Default)]
pub(crate) struct Kit {
    /// The test kit's capture of `TestApp::events` and its listeners.
    pub(crate) observers: Vec<Observer>,
    /// The seed the test kit loaded into the app's database.
    pub(crate) seed: Option<Fixture>,
    /// The test kit's captured events.
    pub(crate) reset_hooks: Vec<ResetHook>,
    /// The registration of the fixture `OXLEAF_FIXTURE` names; it takes the place of the app's own.
    pub(crate) fixture_registration: OnceLock<Oxleaf>,
    /// The admin bundle the app serves instead of the embedded one.
    pub(crate) admin_bundle: Option<crate::admin::AdminBundle>,
}

/// Something to empty on a reset that lives outside the app's container: the test kit's
/// captured events.
pub(crate) type ResetHook = Arc<dyn Fn() + Send + Sync>;

/// What test mode knows about the app beyond its container: the seed it serves and what else a
/// reset empties.
pub(crate) struct TestMode {
    /// The seed whose content the app's database was loaded with: the test kit's, or the one
    /// `OXLEAF_FIXTURE` names.
    seed: Option<Fixture>,
    /// Where the test clock started: where a reset puts it when there is no seed.
    start: Timestamp,
    hooks: Vec<ResetHook>,
}

impl TestMode {
    /// The seed the app serves, if any.
    pub(crate) const fn seed(&self) -> Option<Fixture> {
        self.seed
    }

    /// The time a reset sets the clock to: the seed's now, else where the clock started.
    fn now_after_reset(&self) -> Timestamp {
        self.seed.map_or(self.start, Fixture::now)
    }
}

/// The queue jobs an app the test kit built records instead of pushing them: the framework's queue
/// fake for image transforms and video posters, installed at boot, and how many of its recorded
/// jobs the test has run. `TestApp::run_queue` runs the others; a test-mode reset forgets them.
#[derive(Default)]
pub(crate) struct QueuedJobs {
    state: Mutex<Recorded>,
}

#[derive(Default)]
struct Recorded {
    /// The fake; `None` until the kit installs it (never in a served binary).
    fake: Option<laravel::queue::QueueFake>,
    /// The recorded jobs, oldest first, that ran or were forgotten.
    done: usize,
    posters_done: usize,
}

pub(crate) enum RecordedJob {
    Transform(GenerateTransforms),
    Poster(CopyEmbedPoster),
}

impl QueuedJobs {
    /// Keeps the app's queue fake, which stays active while this value lives.
    pub(crate) fn install(&self, fake: laravel::queue::QueueFake) {
        let mut state = self.lock();
        state.fake = Some(fake);
        state.done = 0;
        state.posters_done = 0;
    }

    /// Drain image transforms before the next poster, which can enqueue further transforms.
    pub(crate) fn next(&self) -> Option<RecordedJob> {
        let mut state = self.lock();
        let fake = state.fake.as_ref()?;
        if let Some(record) = fake.pushed::<GenerateTransforms>().get(state.done) {
            let job = *record.job();
            state.done += 1;
            return Some(RecordedJob::Transform(job));
        }
        let posters = fake.pushed::<CopyEmbedPoster>();
        let job = posters.get(state.posters_done)?.job().clone();
        state.posters_done += 1;
        Some(RecordedJob::Poster(job))
    }

    /// Forgets every job recorded so far: the queue holds none afterwards.
    pub(crate) fn forget(&self) {
        let mut state = self.lock();
        let recorded = state
            .fake
            .as_ref()
            .map_or(0, |fake| fake.pushed::<GenerateTransforms>().len());
        state.done = recorded;
        state.posters_done = state
            .fake
            .as_ref()
            .map_or(0, |fake| fake.pushed::<CopyEmbedPoster>().len());
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Recorded> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether test mode is on in the app of `config`: the cargo feature `testing` and
/// `OXLEAF_TEST_MODE=1`.
pub(crate) fn is_on(config: &Config) -> bool {
    config
        .get::<TestModeConfig>()
        .is_some_and(|section| section.on)
}

/// The `config` phase of test mode: the test kit's mailbox becomes the app's default mailer,
/// whatever `MAIL_MAILER` says, so every mail is captured and none leaves the process. Returns the
/// fixture whose registration takes the place of the app's own.
pub(crate) fn configure(config: &mut Config) -> Option<super::FixtureRegistration> {
    let section = config.section::<TestModeConfig>();
    let (on, fixture) = (section.on, section.fixture);
    if on {
        super::mail::configure(config);
    }
    fixture
}

/// The one entry point of test mode's registrations: the fixture commands; and in test mode one
/// `TestClock` under its own type and as `Arc<dyn Clock>`, replacing the system clock, so the test
/// kit and the endpoints move the clock every module reads; the mailbox; the fault registry, the
/// recorded queue jobs, the asset disk's `Faults`, [`TestMode`] and the seeds the registration
/// registered ([`AppSeeds`]) as finished instances, one of each per app; and the test-mode
/// endpoints.
pub(crate) fn register(app: &mut Registrar, kit: &Kit, seeds: &[RegisteredSeed]) {
    crate::cli::register_fixture_commands(app.commands());
    let section = app.config().section::<TestModeConfig>().clone();
    if !section.on {
        return;
    }
    let clock = Arc::new(TestClock::new(section.now));
    app.instance_as::<TestClock>(Arc::clone(&clock));
    app.instance_as::<dyn Clock>(clock);
    super::mail::register(app);
    app.instance_as::<FaultRegistry>(Arc::new(FaultRegistry::default()));
    app.instance(crate::asset::testing::Faults::default());
    app.instance_as::<QueuedJobs>(Arc::new(QueuedJobs::default()));
    app.instance(AppSeeds(seeds.to_vec()));
    app.instance_as::<TestMode>(Arc::new(TestMode {
        seed: kit
            .seed
            .or(section.fixture.map(super::FixtureRegistration::seed)),
        start: section.now,
        hooks: kit.reset_hooks.clone(),
    }));
    let admin_origin = app
        .config()
        .section::<crate::install::OxleafConfig>()
        .admin_origin()
        .to_owned();
    app.routing().routes(move |router| {
        crate::site::admin_routes(router, &admin_origin, super::endpoints::routes);
    });
}

/// A service of the running app's container.
async fn service<T: ?Sized + Send + Sync + 'static>() -> Result<Arc<T>, laravel::Error> {
    Ok(laravel::resolve::<T>().await?.into())
}

/// The test-mode login: for an active user with this email, compared as sign-in compares it, a
/// session started exactly as a successful `sign_in` starts one, without the password check and the
/// rate limit. `None` for an unknown email and a user who is not active; nothing is stored then.
pub(crate) async fn login(email: &str) -> Result<Option<SessionStarted>, laravel::Error> {
    let storage = service::<dyn Storage>().await?;
    let email_key = crate::auth::store::email_key(email);
    let mut tx = storage.begin().await?;
    let user = crate::auth::store::find_user_by_email_key(&mut tx, &email_key)
        .await
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    match user {
        Some(user) if user.status == UserStatus::Active => {
            let started = crate::auth::session::start_session(&mut tx, user.id, &email_key)
                .await
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
            tx.commit().await?;
            Ok(Some(started))
        }
        _ => {
            tx.rollback().await?;
            Ok(None)
        }
    }
}

/// Why a reset did not happen.
pub(crate) enum ResetFailure {
    /// No fixture snapshot has been written.
    NoSnapshot,
    Failed(laravel::Error),
}

/// Restores the app to its fixture snapshot: every table, in one transaction; the asset disk; then
/// the mailbox, the faults, the write log, the recorded queue jobs and what the reset hooks hold
/// are emptied, the default cache store is flushed (which empties the `/mcp` rate-limit buckets),
/// the catch-up forgets its kept read, and the clock goes to the seed's now.
pub(crate) async fn reset() -> Result<(), ResetFailure> {
    match restore().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(ResetFailure::NoSnapshot),
        Err(error) => Err(ResetFailure::Failed(error)),
    }
}

/// The reset; `false` when there is no snapshot, and nothing changed.
async fn restore() -> Result<bool, laravel::Error> {
    let storage = service::<dyn Storage>().await?;
    let manager = service::<laravel::db::DatabaseManager>().await?;
    let connection = manager.default_connection()?;
    if !super::snapshot::restore_database(storage.backend(), &connection, &base_path()).await? {
        return Ok(false);
    }
    if let Some(root) = local_asset_root() {
        super::snapshot::restore_directory(&root)?;
    }
    service::<Mailbox>().await?.clear();
    service::<FaultRegistry>().await?.clear();
    service::<WriteLog>().await?.clear();
    service::<QueuedJobs>().await?.forget();
    let mode = service::<TestMode>().await?;
    for hook in &mode.hooks {
        hook();
    }
    laravel::cache::flush().await?;
    if let Ok(runner) = laravel::resolve::<crate::editorial::SchedulerRunner>().await {
        runner.reset_wake_hour().await;
    }
    service::<TestClock>().await?.set(mode.now_after_reset());
    Ok(true)
}

/// Writes the fixture snapshot of the app's current state: every table and the asset disk. A newer
/// snapshot replaces an older one.
pub(crate) async fn write_snapshot() -> Result<(), laravel::Error> {
    let storage = service::<dyn Storage>().await?;
    let manager = service::<laravel::db::DatabaseManager>().await?;
    let connection = manager.default_connection()?;
    super::snapshot::write_database(storage.backend(), &connection, &base_path()).await?;
    if let Some(root) = local_asset_root() {
        super::snapshot::write_directory(&root)?;
    }
    Ok(())
}

/// The app's base path, against which a relative SQLite path resolves.
fn base_path() -> PathBuf {
    laravel::config().app.base_path.clone()
}

/// The directory of the app's asset disk when that disk is local: the default the provider adds, or
/// a local disk of the app's own. A relative root is relative to the app's base path, as the
/// framework resolves it.
fn local_asset_root() -> Option<PathBuf> {
    let config = laravel::config();
    match config.filesystems.disks.get(crate::install::ASSET_DISK)? {
        DiskConfig::Local(disk) => Some(config.app.base_path.join(&disk.root)),
        _ => None,
    }
}

/// What `oxleaf:fixture:load` stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Loaded {
    pub(crate) leaves: u64,
    pub(crate) assets: u64,
    pub(crate) users: u64,
}

/// Why `oxleaf:fixture:load` stored nothing.
pub(crate) enum LoadFailure {
    /// No seed of this name: exit 2.
    UnknownSeed,
    /// Oxleaf's tables do not exist: exit 10.
    NotMigrated,
    /// The database holds a leaf or a user: exit 11.
    NotEmpty,
    /// A write of the seed failed, so the seed does not fit the app's schema: exit 12. The text
    /// is the first problem.
    DoesNotFit(String),
    Failed(laravel::Error),
}

/// A seed `oxleaf:fixture:load` knows: one of the crate, or one the app registered.
#[derive(Clone, Copy)]
enum Seed {
    Crate(Fixture),
    App(RegisteredSeed),
}

/// Loads a seed into the app's database, whose migrations have run and which holds no leaf, user or
/// asset, then writes the fixture snapshot. A seed that does not fit the app's schema leaves
/// nothing stored: the empty state is snapshotted first and restored.
pub(crate) async fn load(seed: &str) -> Result<Loaded, LoadFailure> {
    let fixture = match Fixture::from_name(seed) {
        Some(fixture) => Seed::Crate(fixture),
        None => service::<AppSeeds>()
            .await
            .map_err(LoadFailure::Failed)?
            .get(seed)
            .map(Seed::App)
            .ok_or(LoadFailure::UnknownSeed)?,
    };
    let storage = service::<dyn Storage>()
        .await
        .map_err(LoadFailure::Failed)?;
    let before = stored(&*storage)
        .await
        .map_err(|_| LoadFailure::NotMigrated)?;
    if before.leaves > 0 || before.users > 0 || before.assets > 0 {
        return Err(LoadFailure::NotEmpty);
    }
    write_snapshot().await.map_err(LoadFailure::Failed)?;

    // The seed writer panics at the first write that does not fit; the load runs in this task,
    // where the panic is caught.
    match CatchUnwind(Box::pin(load_into(fixture))).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Err(LoadFailure::Failed(error)),
        Err(panic) => {
            let problem = panic
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a write of the seed failed".to_owned());
            restore_empty().await.map_err(LoadFailure::Failed)?;
            return Err(LoadFailure::DoesNotFit(problem));
        }
    }
    write_snapshot().await.map_err(LoadFailure::Failed)?;
    stored(&*storage)
        .await
        .map_err(|error| LoadFailure::Failed(laravel::Error::msg(error.to_string())))
}

/// Writes the seed through the seed writer, over the app's services. A registered seed leaves the
/// clock at its now.
async fn load_into(fixture: Seed) -> Result<(), laravel::Error> {
    let clock = service::<TestClock>().await?;
    let names = super::seed::Names::default();
    let writer = super::seed::SeedWriter::new(
        super::seed::Target {
            storage: service::<dyn Storage>().await?,
            clock: &clock,
            app: None,
            schema: service::<crate::schema::SchemaDescription>().await?,
            sites: service::<crate::site::SiteRegistry>().await?,
            audit: service::<crate::audit::AuditLog>().await?,
        },
        &names,
    );
    match fixture {
        Seed::Crate(fixture) => {
            let mut writer = writer;
            fixture.load(&mut writer).await;
        }
        Seed::App(seed) => {
            (seed.load)(writer).await;
            clock.set(seed.now);
        }
    }
    Ok(())
}

/// Puts the snapshot of the empty state back after a load that did not fit.
async fn restore_empty() -> Result<(), laravel::Error> {
    let storage = service::<dyn Storage>().await?;
    let manager = service::<laravel::db::DatabaseManager>().await?;
    let connection = manager.default_connection()?;
    super::snapshot::restore_database(storage.backend(), &connection, &base_path()).await?;
    if let Some(root) = local_asset_root() {
        super::snapshot::restore_directory(&root)?;
    }
    Ok(())
}

/// The number of rows of a table.
async fn count_rows(
    tx: &mut crate::storage::Tx,
    table: &str,
) -> Result<u64, crate::storage::StorageError> {
    let n = tx
        .framework()
        .fetch_optional::<i64>(&format!("SELECT COUNT(*) AS n FROM {table}"), Vec::new())
        .await?;
    Ok(n.and_then(|n| u64::try_from(n).ok()).unwrap_or(0))
}

/// The leaves, assets and users stored; an error when Oxleaf's tables do not exist.
async fn stored(storage: &dyn Storage) -> Result<Loaded, crate::storage::StorageError> {
    let mut tx = storage.begin().await?;
    let leaves = count_rows(&mut tx, "oxleaf_leaves").await;
    let users = match leaves {
        Ok(_) => count_rows(&mut tx, "oxleaf_users").await,
        Err(_) => Ok(0),
    };
    let assets = match leaves {
        Ok(_) => count_rows(&mut tx, "oxleaf_assets").await,
        Err(_) => Ok(0),
    };
    let _ = tx.rollback().await;
    Ok(Loaded {
        leaves: leaves?,
        assets: assets?,
        users: users?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestApp;

    fn one_site(ox: &mut crate::Oxleaf) {
        ox.site_group("unit", |group| {
            group.site("unit-en", |site| site.locale("en"));
        });
        ox.role(crate::auth::Role::test_admin());
    }

    #[laravel::test]
    async fn a_written_snapshot_brings_every_table_and_the_asset_disk_back() {
        let app = TestApp::builder().configure(one_site).build().await;
        std::fs::write(app.asset_root().join("kept.txt"), b"kept").expect("a file");
        app.scope(async || write_snapshot().await)
            .await
            .expect("the snapshot is written");
        if app.db() == crate::testing::Db::Sqlite {
            let rows = app
                .database()
                .query(
                    "SELECT file FROM pragma_database_list WHERE name = 'main'",
                    &[],
                )
                .await;
            let file = rows[0]["file"].as_str().expect("the database file");
            assert!(
                super::super::snapshot::beside(std::path::Path::new(file)).is_file(),
                "{file}.snapshot"
            );
        }

        // A throttle row and a further file after the snapshot.
        let storage = app.storage();
        let mut tx = storage.begin().await.expect("a transaction");
        crate::testing::framework_execute(
            &mut tx,
            "INSERT INTO oxleaf_throttles (\"key\", window_started_at, \"count\") VALUES ($1, $2, 1)",
            &[
                serde_json::json!("sign_in:x@unit.test"),
                serde_json::json!("2026-12-01T12:00:00.000Z"),
            ],
        )
        .await;
        tx.commit().await.expect("committed");
        std::fs::write(app.asset_root().join("new.txt"), b"new").expect("a file");
        std::fs::write(app.asset_root().join("kept.txt"), b"changed").expect("a file");
        app.clock()
            .set("2027-01-01T00:00:00Z".parse().expect("a time"));

        let response = app.request("POST", "/__oxleaf/test/reset").send().await;

        assert_eq!(response.status, 204, "{}", response.text());
        assert_eq!(app.database().count("oxleaf_throttles").await, 0);
        assert!(!app.asset_root().join("new.txt").exists());
        assert_eq!(
            std::fs::read(app.asset_root().join("kept.txt")).expect("the file"),
            b"kept"
        );
        // Without a seed the clock goes back to where it started.
        assert_eq!(
            crate::clock::Clock::now(app.clock()),
            crate::clock::fixture_now()
        );
    }
}
