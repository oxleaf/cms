//! Check the database once per content request, generated command or stdio tool call.
//! The process that scheduled a change can be another replica, a CLI or a long-lived agent.
//! Only reads in the same request may share a result. Non-content routes do no extra work.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use laravel::http::{Middleware, Next, Request, Response};
use laravel::time::SignedDuration;
use tokio::sync::watch;

use super::{due, store};
use crate::action::{CatchUnwind, Dispatcher};
use crate::clock::Clock;
use crate::editorial::{ExecutedJob, SchedulerRunner};
use crate::storage::StorageError;

const FLIGHT_WAIT: SignedDuration = SignedDuration::from_secs(5);

tokio::task_local! {
    /// An inline listener can run a console command, which opens a new Laravel context on
    /// the task that already holds the flight. The listener must not wait for itself.
    static RUNNING: ();
}

type Boxed<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type ReadNext = Arc<dyn Fn() -> Boxed<Result<store::NextDue, crate::Error>> + Send + Sync>;
type RunJob = Arc<dyn Fn() -> Boxed<Vec<ExecutedJob>> + Send + Sync>;

/// Run scheduled changes before the admin or MCP handles a request. Editors must still be
/// able to fix a broken schedule. Public reads check the outcome before serving content.
#[derive(Clone, Copy, Debug, Default)]
pub struct CatchUpSchedules;

impl Middleware for CatchUpSchedules {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let _ = DueGate::before_read().await;
        Ok(next.run(request).await)
    }
}

/// One local job at a time. Database claims coordinate different processes.
pub(crate) struct DueGate {
    clock: Arc<dyn Clock>,
    read_next: ReadNext,
    run_job: RunJob,
    flight: Mutex<Option<watch::Receiver<()>>>,
}

#[laravel::container::singleton]
async fn due_gate(
    clock: Arc<dyn Clock>,
    dispatcher: Arc<Dispatcher>,
    runner: Arc<SchedulerRunner>,
) -> laravel::Result<DueGate> {
    let read_next: ReadNext = Arc::new(move || {
        let dispatcher = Arc::clone(&dispatcher);
        Box::pin(async move { store::next_due(&mut dispatcher.reader().exec()).await })
    });
    let run_job: RunJob = Arc::new(move || {
        let runner = Arc::clone(&runner);
        Box::pin(async move { runner.run_job(due::NAME).await })
    });
    Ok(DueGate::new(clock, read_next, run_job))
}

impl DueGate {
    fn new(clock: Arc<dyn Clock>, read_next: ReadNext, run_job: RunJob) -> DueGate {
        DueGate {
            clock,
            read_next,
            run_job,
            flight: Mutex::new(None),
        }
    }

    /// The console and stdio transport call this explicitly before each operation.
    pub(crate) async fn catch_up_current() {
        if let Ok(gate) = laravel::resolve::<DueGate>().await {
            gate.catch_up().await;
        }
    }

    /// Public API calls outside HTTP can be inside an application's own transaction. Only
    /// an HTTP request asks the framework to coalesce a check with the other reads in it.
    pub(crate) async fn before_read() -> Result<(), StorageError> {
        if RUNNING.try_with(|&()| ()).is_ok()
            || !laravel::context::Context::current().is_some_and(|cx| cx.is_request())
        {
            return Ok(());
        }
        if laravel::once(async || {
            let gate = match laravel::resolve::<DueGate>().await {
                Ok(gate) => gate,
                Err(error) => {
                    laravel::report(error);
                    return false;
                }
            };
            let safe = gate.catch_up().await;
            if let Ok(runner) = laravel::resolve::<SchedulerRunner>().await {
                RUNNING.scope((), runner.on_wake()).await;
            }
            safe
        })
        .await
        {
            Ok(())
        } else {
            Err(StorageError::Busy)
        }
    }

    /// Whether a public read is safe. A failed operation stays pending. A failed publish
    /// alone keeps the previous live page, but serving an expired page would leak content.
    async fn catch_up(&self) -> bool {
        if RUNNING.try_with(|&()| ()).is_ok() {
            return true;
        }
        let Some(next) = self.read().await else {
            return false;
        };
        if !next.due(self.clock.now()) {
            return true;
        }

        let deadline = match self.begin() {
            Ok(deadline) => deadline,
            Err(mut running) => {
                // A notification means this job's shared wait expired. A closed channel
                // means the job ended or was cancelled. In both cases check the database.
                let timed_out = running.changed().await.is_ok();
                return self.read().await.is_some_and(|next| {
                    if timed_out {
                        !next.due(self.clock.now())
                    } else {
                        !next.expired(self.clock.now())
                    }
                });
            }
        };

        let job = RUNNING.scope((), CatchUnwind((self.run_job)()));
        tokio::pin!(job);
        let result = tokio::select! {
            result = &mut job => result,
            () = laravel::task::sleep(FLIGHT_WAIT) => {
                deadline.send_replace(());
                tracing::warn!(target: "oxleaf", "scheduled changes still running after 5 seconds");
                job.await
            }
        };
        drop(deadline);
        if let Err(panic) = result {
            report(&format!(
                "the job {} panicked: {}",
                due::NAME,
                panic_message(&*panic)
            ));
        }
        // This also covers a failed selection, a claim lost to another process, and a
        // pending publish that prevented an unpublish from being claimed.
        self.read()
            .await
            .is_some_and(|next| !next.expired(self.clock.now()))
    }

    /// Only the job owns the sender. Dropping it releases all readers, including on
    /// cancellation. Keep the original receiver unread so late arrivals see the same deadline.
    fn begin(&self) -> Result<watch::Sender<()>, watch::Receiver<()>> {
        let mut flight = self.flight.lock().expect("the schedule flight");
        if let Some(running) = flight.as_ref()
            && running.has_changed().is_ok()
        {
            return Err(running.clone());
        }
        let (deadline, running) = watch::channel(());
        *flight = Some(running);
        Ok(deadline)
    }

    async fn read(&self) -> Option<store::NextDue> {
        match CatchUnwind((self.read_next)()).await {
            Ok(Ok(next)) => return Some(next),
            Ok(Err(error)) => report(&format!("the read of scheduled changes failed: {error}")),
            Err(panic) => report(&format!(
                "the read of scheduled changes panicked: {}",
                panic_message(&*panic)
            )),
        }
        None
    }
}

fn report(message: &str) {
    laravel::report(laravel::Error::msg(format!("oxleaf: {message}")));
}

/// The text of a caught panic.
fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic without a message")
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use laravel::time::Timestamp;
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
            Box::pin(async move {
                Ok(store::NextDue {
                    next_publish: next,
                    next_unpublish: None,
                })
            })
        })
    }

    fn one_site(ox: &mut crate::Oxleaf) {
        ox.site_group("unit", |group| {
            group.site("unit-en", |site| site.locale("en"));
        });
        ox.role(crate::auth::Role::test_admin());
    }

    #[laravel::test]
    async fn a_panicking_publish_is_reported_and_cannot_hide_a_later_schedule() {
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

        clock.advance(1);
        let again = Arc::clone(&gate);
        assert!(app.scope(async move || again.catch_up().await).await);
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        assert_eq!(reads.load(Ordering::SeqCst), 4);
    }

    #[laravel::test]
    async fn a_nested_command_never_waits_for_its_own_job() {
        let clock = Arc::new(Moved(Mutex::new(at(NOW))));
        let reads = Arc::new(AtomicUsize::new(0));
        let gate = Arc::<DueGate>::new_cyclic(|this| {
            let this = this.clone();
            let run: RunJob = Arc::new(move || {
                let gate = this.upgrade().expect("outer gate");
                Box::pin(async move {
                    assert!(gate.catch_up().await);
                    Vec::new()
                })
            });
            DueGate::new(clock, counted_read(&reads, Some(DUE)), run)
        });
        assert!(
            laravel::task::timeout(SignedDuration::from_secs(1), gate.catch_up())
                .await
                .expect("a nested command must not wait on the job it is running in")
        );
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    #[laravel::test]
    async fn readers_share_one_five_second_wait_for_a_slow_job() {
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
        let gate = DueGate::new(clock, counted_read(&reads, Some(DUE)), run_job);

        // A late reader cannot start its own five-second wait. Timers measure both
        // bounds without changing the app clock used for publication decisions.
        let readers = async {
            started.notified().await;
            let second = gate.catch_up();
            tokio::pin!(second);
            tokio::select! {
                () = laravel::task::sleep(SignedDuration::from_secs(4)) => {}
                _ = &mut second => panic!("a reader stopped waiting too soon"),
            }
            assert!(
                !laravel::task::timeout(SignedDuration::from_secs(2), second)
                    .await
                    .expect("the first reader was not released after five seconds")
            );
            assert!(
                !laravel::task::timeout(SignedDuration::from_secs(1), gate.catch_up())
                    .await
                    .expect("a late reader waited again")
            );
            release.notify_one();
        };
        let (safe, ()) = tokio::join!(gate.catch_up(), readers);
        assert!(safe);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }
}
