//! The catch-up: a scheduled publish or unpublish whose time has come is executed before anybody
//! reads around it (editorial-access.md 6.6, D-COST-03).
//!
//! The framework tasks of the scheduler run at minutes 0 to 2 of every hour. Between two runs the
//! [`DueGate`] of the process runs the job `schedule.run_due` on the first request, generated
//! command or `oxleaf:mcp` tool call after a due time: the global middleware [`CatchUpSchedules`]
//! calls it for every HTTP request, the generated commands right before their dispatch or read,
//! and `oxleaf:mcp` before each `tools/call`. The dispatcher, the reads and the query API never
//! call it.
//!
//! What keeps it cheap: the gate keeps its last read of the next due time (or that nothing is
//! scheduled) with the app-clock time of that read, and reads again only after 60 seconds, when
//! the clock went back, or once that time has come and the job ran. So a request that finds
//! nothing due runs no statement. `forget` drops the kept read when a `ScheduleLeaf` of this
//! process commits; a generation number makes sure that a read in flight cannot bring the older
//! answer back, and a read is kept from an after-commit callback, so a read made inside a caller's
//! transaction is kept only when that transaction commits.
//!
//! The catch-up runs on the calling task and joins a transaction the caller has open there, like
//! every action (D-FIT-07). It never fails and never unwinds into its caller: a failed read, a
//! failed operation or a panic is reported, and the gate then reads and runs nothing for 60
//! seconds of the app clock. The job delivers its events to the app's listeners that are not
//! queued on that task, so it never waits for itself: a catch-up that one of them starts on the
//! same task returns at once, and one on another task waits for the job at most 5 seconds.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use laravel::http::{Middleware, Next, Request, Response};
use laravel::time::{SignedDuration, Timestamp};

use super::{due, store};
use crate::action::{CatchUnwind, Dispatcher};
use crate::clock::Clock;
use crate::editorial::{ExecutedJob, JobOutcome, SchedulerRunner};

/// How long a kept read decides alone: after it, the next catch-up reads again.
const KEPT_FOR: SignedDuration = SignedDuration::from_secs(60);

/// How long the gate reads and runs nothing after a failure.
const PAUSE_AFTER_FAILURE: SignedDuration = SignedDuration::from_secs(60);

/// How long a catch-up waits for the one that runs the job before it goes on without it: as long
/// as a second process waits for SQLite's lock (storage.md 5.5 rule 8).
const FLIGHT_WAIT: SignedDuration = SignedDuration::from_secs(5);

tokio::task_local! {
    /// Set on the task that runs the job, for as long as it runs: the job's events reach the
    /// app's listeners that are not queued on that task, and a catch-up that such a listener
    /// starts there (a generated command it runs in process) returns at once instead of waiting
    /// for the flight its own task holds. A task-local of its own, not the framework's context:
    /// a command run in process opens a context of its own (`laravel-rust-0.3.0/src/foundation/
    /// console.rs:109-112`).
    static RUNNING: ();
}

/// A boxed future the gate can poll inside `catch_unwind`.
type Boxed<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// The read of the next due time: the earliest pending time, or `None` without any schedule.
type ReadNext = Arc<dyn Fn() -> Boxed<Result<Option<Timestamp>, crate::Error>> + Send + Sync>;

/// The job the gate runs when something is due: `schedule.run_due`.
type RunJob = Arc<dyn Fn() -> Boxed<Vec<ExecutedJob>> + Send + Sync>;

/// The global middleware that runs the catch-up of editorial-access.md 6.6 before the request
/// goes on. `OxleafServiceProvider` appends it to the app's global middleware, so it runs after
/// `HostResolver`, which refuses an unknown host before it, on every request the app serves: site
/// pages, previews, the sitemap, the admin, `/mcp`, the asset endpoints and the app's own routes.
/// The framework answers a health check before any middleware.
#[derive(Clone, Copy, Debug, Default)]
pub struct CatchUpSchedules;

impl Middleware for CatchUpSchedules {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if let Some(gate) = DueGate::current().await
            && !gate.skips(request.path())
        {
            gate.catch_up().await;
        }
        Ok(next.run(request).await)
    }
}

/// The catch-up of one process: the kept read of the next due time, the generation number that
/// `forget` raises, single flight and the pause after a failure. A singleton of the app's
/// container, resolved at boot.
pub(crate) struct DueGate {
    clock: Arc<dyn Clock>,
    read_next: ReadNext,
    run_job: RunJob,
    /// Behind a lock that a catch-up with nothing due only reads.
    state: Arc<RwLock<State>>,
    /// At most one catch-up runs the job at a time; the others wait for it at most 5 seconds,
    /// then look again.
    flight: tokio::sync::Mutex<()>,
    /// Test mode: a request for a test-mode endpoint skips the catch-up (harness.md 5.5, 5.6).
    skips_test_endpoints: bool,
}

/// What the gate remembers between two catch-ups.
#[derive(Debug, Default)]
struct State {
    /// The last read that was kept.
    kept: Option<Kept>,
    /// Raised by every `forget`: a read is kept only when it is still the one it started with.
    generation: u64,
    /// The app-clock time of the last failure.
    failed_at: Option<Timestamp>,
}

/// A kept read: the next due time it found, or `None` when nothing was scheduled, and the
/// app-clock time of the read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kept {
    next: Option<Timestamp>,
    read_at: Timestamp,
}

/// What a catch-up does at a time, by what the gate remembers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Nothing is due, or the gate pauses after a failure: no statement.
    Nothing,
    /// The kept read is missing or too old: read again.
    Read,
    /// The kept read found a time that has come: run the job.
    Run,
}

/// The app's gate, built from its clock, its dispatcher's reader and its scheduler runner.
#[cfg(feature = "testing")]
#[laravel::container::singleton]
async fn due_gate(
    clock: Arc<dyn Clock>,
    dispatcher: Arc<Dispatcher>,
    runner: Arc<SchedulerRunner>,
    mode: laravel::config::Section<crate::install::TestModeConfig>,
) -> laravel::Result<DueGate> {
    Ok(DueGate::of_app(clock, dispatcher, runner, mode.on))
}

/// The app's gate, built from its clock, its dispatcher's reader and its scheduler runner.
#[cfg(not(feature = "testing"))]
#[laravel::container::singleton]
async fn due_gate(
    clock: Arc<dyn Clock>,
    dispatcher: Arc<Dispatcher>,
    runner: Arc<SchedulerRunner>,
) -> laravel::Result<DueGate> {
    Ok(DueGate::of_app(clock, dispatcher, runner, false))
}

impl DueGate {
    /// A gate that reads with `read_next` and runs `run_job`, with no kept read.
    fn new(
        clock: Arc<dyn Clock>,
        read_next: ReadNext,
        run_job: RunJob,
        skips_test_endpoints: bool,
    ) -> DueGate {
        DueGate {
            clock,
            read_next,
            run_job,
            state: Arc::default(),
            flight: tokio::sync::Mutex::new(()),
            skips_test_endpoints,
        }
    }

    /// The gate of an app: it reads `oxleaf_schedules` on the dispatcher's connection and runs the
    /// runner's job `schedule.run_due`.
    fn of_app(
        clock: Arc<dyn Clock>,
        dispatcher: Arc<Dispatcher>,
        runner: Arc<SchedulerRunner>,
        test_mode: bool,
    ) -> DueGate {
        let read_next: ReadNext = Arc::new(move || {
            let dispatcher = Arc::clone(&dispatcher);
            Box::pin(async move { store::next_due(&mut dispatcher.reader().exec()).await })
        });
        let run_job: RunJob = Arc::new(move || {
            let runner = Arc::clone(&runner);
            Box::pin(async move { runner.run_job(due::NAME).await })
        });
        DueGate::new(clock, read_next, run_job, test_mode)
    }

    /// The gate of the running app; `None` in an app without one, such as an app without a
    /// database connection.
    pub(crate) async fn current() -> Option<Arc<DueGate>> {
        laravel::resolve::<DueGate>().await.ok().map(Into::into)
    }

    /// Runs the catch-up of the running app, when it has a gate.
    pub(crate) async fn catch_up_current() {
        if let Some(gate) = DueGate::current().await {
            gate.catch_up().await;
        }
    }

    /// Whether a request for `path` skips the catch-up: in test mode, the paths of the test-mode
    /// endpoints, which move the clock and run the scheduler without effects of their own.
    #[cfg(feature = "testing")]
    fn skips(&self, path: &str) -> bool {
        self.skips_test_endpoints && crate::testing::endpoints::is_endpoint_path(path)
    }

    /// Whether a request for `path` skips the catch-up: never without test mode.
    #[cfg(not(feature = "testing"))]
    fn skips(&self, _path: &str) -> bool {
        false
    }

    /// Executes every scheduled publish and unpublish due at the app clock's now, unless the kept
    /// read says nothing is. Never fails and never unwinds: an error or a panic is reported, the
    /// gate pauses for 60 seconds, and the caller goes on.
    ///
    /// A catch-up on the task that runs the job (from a listener of the job's events) returns at
    /// once, and one that waits for another catch-up's job goes on after 5 seconds without
    /// catching up.
    pub(crate) async fn catch_up(&self) {
        if RUNNING.try_with(|&()| ()).is_ok() || self.step(self.clock.now()) == Step::Nothing {
            return;
        }
        let Ok(_flight) = laravel::task::timeout(FLIGHT_WAIT, self.flight.lock()).await else {
            tracing::warn!(
                target: "oxleaf",
                "oxleaf: went on without the catch-up of scheduled changes, whose job another task \
                 has been running for more than {} seconds",
                FLIGHT_WAIT.as_secs()
            );
            return;
        };
        // Another catch-up may have run the job while this one waited.
        let now = self.clock.now();
        let mut step = self.step(now);
        if step == Step::Read {
            step = match self.read(now).await {
                Some(Some(next)) if next <= now => Step::Run,
                _ => Step::Nothing,
            };
        }
        if step == Step::Run && RUNNING.scope((), self.run(now)).await {
            self.read(self.clock.now()).await;
        }
    }

    /// Forgets the kept read and raises the generation, so the next `catch_up` reads again and a
    /// read in flight is discarded.
    pub(crate) fn forget(&self) {
        let mut state = exclusive(&self.state);
        state.kept = None;
        state.generation = state.generation.wrapping_add(1);
    }

    /// What a catch-up does at `now`.
    fn step(&self, now: Timestamp) -> Step {
        let state = shared(&self.state);
        if let Some(failed_at) = state.failed_at
            && now >= failed_at
            && now.duration_since(failed_at) < PAUSE_AFTER_FAILURE
        {
            return Step::Nothing;
        }
        match state.kept {
            Some(kept) if now >= kept.read_at && now.duration_since(kept.read_at) < KEPT_FOR => {
                match kept.next {
                    Some(next) if next <= now => Step::Run,
                    _ => Step::Nothing,
                }
            }
            _ => Step::Read,
        }
    }

    /// Reads the next due time at `now` and keeps the read once what it read is committed, when no
    /// `forget` overtook it. `None` when the read failed.
    async fn read(&self, now: Timestamp) -> Option<Option<Timestamp>> {
        let generation = shared(&self.state).generation;
        let next = match CatchUnwind((self.read_next)()).await {
            Ok(Ok(next)) => next,
            Ok(Err(error)) => {
                self.fail(
                    now,
                    &format!("the read of the next due time failed: {error}"),
                );
                return None;
            }
            Err(panic) => {
                self.fail(
                    now,
                    &format!(
                        "the read of the next due time panicked: {}",
                        panic_message(&*panic)
                    ),
                );
                return None;
            }
        };
        // Runs at once without a transaction; inside a caller's transaction once the outermost one
        // has committed, and never after a rollback.
        let state = Arc::clone(&self.state);
        let kept = Kept { next, read_at: now };
        let registered = laravel::db::after_commit(move || async move {
            let mut state = exclusive(&state);
            if state.generation == generation {
                state.kept = Some(kept);
            }
            Ok(())
        })
        .await;
        if let Err(error) = registered {
            // The caller's transaction has rolled back: nothing is kept, and the next catch-up
            // reads again.
            tracing::debug!(target: "oxleaf", "oxleaf: the catch-up keeps no read: {error}");
        }
        Some(next)
    }

    /// Runs the job; `false` when it failed: an operation ended `failed`, which the job reported,
    /// or the job panicked.
    async fn run(&self, now: Timestamp) -> bool {
        match CatchUnwind((self.run_job)()).await {
            Ok(executed) => {
                let failed = executed.iter().any(|job| job.outcome == JobOutcome::Failed);
                if failed {
                    // The job reported each failed operation; the gate only pauses.
                    exclusive(&self.state).failed_at = Some(now);
                }
                !failed
            }
            Err(panic) => {
                self.fail(
                    now,
                    &format!(
                        "the job {} panicked, and what it had not committed is rolled back: {}",
                        due::NAME,
                        panic_message(&*panic)
                    ),
                );
                false
            }
        }
    }

    /// Reports a failure and pauses the gate from `now`.
    fn fail(&self, now: Timestamp, message: &str) {
        laravel::report(laravel::Error::msg(format!(
            "oxleaf: the catch-up of scheduled changes pauses for 60 seconds: {message}"
        )));
        exclusive(&self.state).failed_at = Some(now);
    }
}

impl std::fmt::Debug for DueGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DueGate")
            .field("state", &*shared(&self.state))
            .field("skips_test_endpoints", &self.skips_test_endpoints)
            .finish_non_exhaustive()
    }
}

/// The text of a caught panic.
fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic without a message")
}

fn shared(state: &RwLock<State>) -> RwLockReadGuard<'_, State> {
    state.read().unwrap_or_else(PoisonError::into_inner)
}

fn exclusive(state: &RwLock<State>) -> RwLockWriteGuard<'_, State> {
    state.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Notify;

    use super::*;
    use crate::testing::TestApp;

    const NOW: &str = "2026-12-08T09:00:01Z";
    const DUE: &str = "2026-12-08T09:00:00Z";

    fn at(text: &str) -> Timestamp {
        text.parse().expect("a time")
    }

    /// A clock the test moves.
    struct Moved(Mutex<Timestamp>);

    impl Clock for Moved {
        fn now(&self) -> Timestamp {
            *self.0.lock().expect("the clock")
        }
    }

    impl Moved {
        fn advance(&self, seconds: i64) {
            let mut now = self.0.lock().expect("the clock");
            *now = now
                .checked_add(SignedDuration::from_secs(seconds))
                .expect("a time");
        }
    }

    /// A read that counts its calls and finds `next`.
    fn counted_read(reads: &Arc<AtomicUsize>, next: Option<&str>) -> ReadNext {
        let reads = Arc::clone(reads);
        let next = next.map(at);
        Arc::new(move || {
            reads.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(next) })
        })
    }

    /// A job that counts its runs and executes nothing.
    fn counted_job(runs: &Arc<AtomicUsize>) -> RunJob {
        let runs = Arc::clone(runs);
        Arc::new(move || {
            runs.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Vec::new() })
        })
    }

    fn one_site(ox: &mut crate::Oxleaf) {
        ox.site_group("unit", |group| {
            group.site("unit-en", |site| site.locale("en"));
        });
        ox.role(crate::auth::Role::test_admin());
    }

    #[laravel::test]
    async fn a_read_that_finds_no_schedule_is_kept_for_60_seconds() {
        let clock = Arc::new(Moved(Mutex::new(at(NOW))));
        let (reads, runs) = (Arc::default(), Arc::default());
        let gate = DueGate::new(
            clock.clone(),
            counted_read(&reads, None),
            counted_job(&runs),
            false,
        );

        for _ in 0..3 {
            gate.catch_up().await;
        }
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        clock.advance(59);
        gate.catch_up().await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        clock.advance(1);
        gate.catch_up().await;

        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }

    #[laravel::test]
    async fn a_read_overtaken_by_forget_is_not_kept() {
        let clock = Arc::new(Moved(Mutex::new(at(NOW))));
        let reads = Arc::new(AtomicUsize::new(0));
        let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let read_next: ReadNext = {
            let (reads, started, release) = (
                Arc::clone(&reads),
                Arc::clone(&started),
                Arc::clone(&release),
            );
            Arc::new(move || {
                let first = reads.fetch_add(1, Ordering::SeqCst) == 0;
                let (started, release) = (Arc::clone(&started), Arc::clone(&release));
                Box::pin(async move {
                    if first {
                        // The read is in flight when a `ScheduleLeaf` commits.
                        started.notify_one();
                        release.notified().await;
                    }
                    Ok(None)
                })
            })
        };
        let gate = DueGate::new(clock, read_next, counted_job(&Arc::default()), false);

        tokio::join!(gate.catch_up(), async {
            started.notified().await;
            gate.forget();
            release.notify_one();
        });
        gate.catch_up().await;
        gate.catch_up().await;

        // The first read was discarded, so the second catch-up read again; its read was kept.
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    #[laravel::test]
    async fn a_read_inside_a_transaction_that_rolls_back_is_not_kept() {
        let app = TestApp::builder().configure(one_site).build().await;
        let clock = Arc::new(Moved(Mutex::new(at(NOW))));
        let (reads, runs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let gate = Arc::new(DueGate::new(
            clock,
            counted_read(&reads, Some(DUE)),
            counted_job(&runs),
            false,
        ));

        let inside = Arc::clone(&gate);
        let rolled_back = app
            .scope(async move || {
                laravel::db::transaction(async |_| {
                    inside.catch_up().await;
                    Err::<(), _>(laravel::Error::msg("the caller rolls back"))
                })
                .await
            })
            .await;
        assert!(rolled_back.is_err());
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(shared(&gate.state).kept, None);

        let outside = Arc::clone(&gate);
        app.scope(async move || outside.catch_up().await).await;

        // Nothing of the rolled-back transaction was kept: the next catch-up read again and ran
        // the job again, and its own read was kept.
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        assert_eq!(reads.load(Ordering::SeqCst), 4);
        assert!(shared(&gate.state).kept.is_some());
    }

    #[laravel::test]
    async fn a_job_that_panics_is_reported_pauses_the_gate_for_60_seconds_and_lets_the_caller_go_on()
     {
        let reported = Arc::new(Mutex::new(Vec::<String>::new()));
        let reports = Arc::clone(&reported);
        let app = TestApp::builder()
            .configure(one_site)
            .errors(move |errors| {
                let reports = Arc::clone(&reports);
                errors.report_all(move |error| {
                    reports.lock().expect("the reports").push(error.to_string());
                });
            })
            .build()
            .await;
        let clock = Arc::new(Moved(Mutex::new(at(NOW))));
        let (reads, runs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let run_job: RunJob = {
            let runs = Arc::clone(&runs);
            Arc::new(move || {
                runs.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { panic!("a scheduled publish panicked") })
            })
        };
        let gate = Arc::new(DueGate::new(
            clock.clone(),
            counted_read(&reads, Some(DUE)),
            run_job,
            false,
        ));

        let first = Arc::clone(&gate);
        let went_on = app
            .scope(async move || {
                first.catch_up().await;
                "the caller went on"
            })
            .await;
        assert_eq!(went_on, "the caller went on");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        let reports = reported.lock().expect("the reports").clone();
        assert!(
            reports
                .iter()
                .any(|report| report.contains("a scheduled publish panicked")),
            "{reports:?}"
        );

        // For 60 seconds nothing is read or run.
        clock.advance(59);
        let paused = Arc::clone(&gate);
        app.scope(async move || paused.catch_up().await).await;
        assert_eq!(
            (reads.load(Ordering::SeqCst), runs.load(Ordering::SeqCst)),
            (1, 1)
        );

        clock.advance(1);
        let again = Arc::clone(&gate);
        app.scope(async move || again.catch_up().await).await;
        assert_eq!(
            (reads.load(Ordering::SeqCst), runs.load(Ordering::SeqCst)),
            (2, 2)
        );
    }

    #[laravel::test]
    async fn a_catch_up_waits_for_the_running_one_at_most_5_seconds_and_goes_on() {
        let clock = Arc::new(Moved(Mutex::new(at(NOW))));
        let (reads, runs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let run_job: RunJob = {
            let (runs, started, release) = (
                Arc::clone(&runs),
                Arc::clone(&started),
                Arc::clone(&release),
            );
            Arc::new(move || {
                runs.fetch_add(1, Ordering::SeqCst);
                let (started, release) = (Arc::clone(&started), Arc::clone(&release));
                Box::pin(async move {
                    // A listener of the job's events that takes its time.
                    started.notify_one();
                    release.notified().await;
                    Vec::new()
                })
            })
        };
        let gate = DueGate::new(clock, counted_read(&reads, Some(DUE)), run_job, false);

        // A timer measures the wait, not a clock (AC-HARN-29): one of 5 seconds, started before
        // the second catch-up, fires while that catch-up still waits. Its deadline is never later
        // than the catch-up's own, and the biased select polls it first.
        let waited = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            let ((), waited) = tokio::join!(gate.catch_up(), async {
                started.notified().await;
                let second = gate.catch_up();
                tokio::pin!(second);
                let waited = tokio::select! {
                    biased;
                    () = laravel::task::sleep(SignedDuration::from_secs(5)) => true,
                    () = &mut second => false,
                };
                if waited {
                    second.await;
                }
                release.notify_one();
                waited
            });
            waited
        })
        .await
        .expect("the second catch-up went on while the job still ran");

        assert!(waited, "the second catch-up went on before 5 seconds");
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_the_test_endpoints_skip_the_catch_up_and_only_in_test_mode() {
        let gate = |test_mode| {
            DueGate::new(
                Arc::new(Moved(Mutex::new(at(NOW)))),
                counted_read(&Arc::default(), None),
                counted_job(&Arc::default()),
                test_mode,
            )
        };

        let endpoint = format!("{}/scheduler/run", crate::testing::endpoints::PREFIX);
        let beside = format!("{}ing", crate::testing::endpoints::PREFIX);

        assert!(gate(true).skips(&endpoint));
        assert!(!gate(true).skips(&beside));
        assert!(!gate(true).skips("/spring-campaign"));
        assert!(!gate(false).skips(&endpoint));
    }
}
