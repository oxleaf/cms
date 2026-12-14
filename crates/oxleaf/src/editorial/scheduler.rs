//! The scheduler runner.
//!
//! `OxleafServiceProvider` registers each job of [`OXLEAF_JOBS`] as its own framework task named
//! `oxleaf:<job>`, at minutes 0 to 2 of every hour (`cron("0-2 * * * *")`), on one runner when
//! several instances exist; the task calls [`SchedulerRunner::run_job`]. No task runs more often,
//! so a host that wakes a sleeping app for its tasks wakes it once an hour (D-COST-02). Scheduled
//! publishing does not wait for the hourly task: the catch-up of each request, generated command
//! and `oxleaf:mcp` tool call runs the job `schedule.run_due` first when something is due
//! (`schedule/catch_up.rs`). The test kit's `TestApp::run_scheduler` and the test-mode endpoint of
//! the scheduler call [`SchedulerRunner::run`].
//!
//! Every job selects what is due by "at or before now" alone, never by a window of time, so a
//! slower cadence can delay an item and cannot skip one.
//!
//! A run reads the app clock once and runs every job at that time, in a fixed order:
//! `schedule.run_due`, `trash.purge`, `auth.prune`, then the jobs of the other modules, in the
//! order of [`OXLEAF_JOBS`]. The result has one [`ExecutedJob`] per system operation; a
//! housekeeping job adds none.

use std::sync::Arc;

use async_trait::async_trait;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::action::Dispatcher;
use crate::clock::Clock;
use crate::id::{AssetId, LeafId};
use crate::storage::Storage;

/// The jobs whose place in a run is fixed, in that order.
const FIXED_ORDER: [&str; 3] = ["schedule.run_due", "trash.purge", "auth.prune"];

/// One job of Oxleaf's runner, whose framework task `oxleaf:<name>` the provider registers.
pub(crate) struct OxleafJob {
    pub(crate) name: &'static str,
    /// Whether its task refuses to overlap for 10 minutes. `schedule.run_due` does not: the
    /// framework's default lock lasts 24 hours, so a killed run would hold scheduled publishing
    /// that long, and claiming a due item already runs it once.
    pub(crate) without_overlapping: bool,
    build: fn(&JobParts) -> Box<dyn ScheduledJob>,
}

/// What a job of [`OXLEAF_JOBS`] is built from: the app's storage, for a housekeeping job, and its
/// dispatcher, for a job that runs system operations.
pub(crate) struct JobParts {
    pub(crate) storage: Arc<dyn Storage>,
    pub(crate) dispatcher: Arc<Dispatcher>,
}

/// Every job of Oxleaf's modules. A module adds its job here, which gives it its
/// framework task `oxleaf:<name>` too; the runner puts the jobs of [`FIXED_ORDER`] at their place
/// and runs the others after them, in the order of this list.
pub(crate) const OXLEAF_JOBS: &[OxleafJob] = &[
    OxleafJob {
        name: super::schedule::due::NAME,
        without_overlapping: false,
        build: schedule_run_due,
    },
    OxleafJob {
        name: super::trash::purge::NAME,
        without_overlapping: true,
        build: trash_purge,
    },
    OxleafJob {
        name: "auth.prune",
        without_overlapping: true,
        build: auth_prune,
    },
    OxleafJob {
        name: "uploads.sweep",
        without_overlapping: true,
        build: uploads_sweep,
    },
];

fn schedule_run_due(parts: &JobParts) -> Box<dyn ScheduledJob> {
    Box::new(super::schedule::due::ScheduleRunDue::new(Arc::clone(
        &parts.dispatcher,
    )))
}

fn trash_purge(parts: &JobParts) -> Box<dyn ScheduledJob> {
    Box::new(super::trash::TrashPurge::new(Arc::clone(&parts.dispatcher)))
}

fn auth_prune(parts: &JobParts) -> Box<dyn ScheduledJob> {
    Box::new(crate::auth::prune::AuthPrune::new(Arc::clone(
        &parts.storage,
    )))
}

fn uploads_sweep(parts: &JobParts) -> Box<dyn ScheduledJob> {
    Box::new(crate::asset::UploadsSweep::new(Arc::clone(&parts.storage)))
}

/// The app's runner with the jobs of [`OXLEAF_JOBS`].
#[laravel::container::singleton]
async fn scheduler_runner(
    clock: Arc<dyn Clock>,
    storage: Arc<dyn Storage>,
    dispatcher: Arc<Dispatcher>,
) -> laravel::Result<SchedulerRunner> {
    let parts = JobParts {
        storage,
        dispatcher,
    };
    let mut runner = SchedulerRunner::new(clock);
    for job in OXLEAF_JOBS {
        runner.add((job.build)(&parts));
    }
    Ok(runner)
}

/// Runs the scheduled jobs: a singleton of the app's container.
pub struct SchedulerRunner {
    clock: Arc<dyn Clock>,
    wake_hour: tokio::sync::Mutex<Option<i64>>,
    /// The jobs of [`FIXED_ORDER`] that exist so far, in that order.
    fixed: Vec<Box<dyn ScheduledJob>>,
    /// The other jobs, in the order they were added.
    others: Vec<Box<dyn ScheduledJob>>,
}

/// One scheduled job: a housekeeping job, or a job that runs system operations through the
/// dispatcher.
#[async_trait]
pub trait ScheduledJob: Send + Sync {
    /// The job's name, for example `"uploads.sweep"`.
    fn name(&self) -> &'static str;
    /// Runs the job once at `now`. Returns one entry per system operation it ran, in execution
    /// order; empty for a housekeeping job.
    async fn run(&self, now: Timestamp) -> Vec<ExecutedJob>;
}

/// One system operation a run executed. Its JSON form has the keys `job`, `operation`, `leaf`,
/// `asset`, `site` and `outcome`, absent values as `null`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExecutedJob {
    /// `"schedule.run_due"`, `"trash.purge"`, ...
    pub job: String,
    /// `"PublishScheduled"`, `"UnpublishScheduled"`, `"PurgeTrashItem"`.
    pub operation: Option<String>,
    /// The leaf the operation was about; `None` when it was about no leaf.
    pub leaf: Option<LeafId>,
    /// The asset the operation was about; `None` when it was about no asset.
    pub asset: Option<AssetId>,
    /// The handle of the site the operation was about; `None` when it was about no site.
    pub site: Option<String>,
    /// How the operation ended.
    pub outcome: JobOutcome,
}

/// How one system operation of a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum JobOutcome {
    /// `done`: the operation ran and made its change.
    Done,
    /// `cancelled`: the operation was called off, for example a scheduled publish whose snapshot
    /// fails validation.
    Cancelled,
    /// `skipped`: there was nothing to do, for example a scheduled unpublish of a leaf that is not
    /// live.
    Skipped,
    /// `failed`: the operation returned an error and stays pending.
    Failed,
}

impl SchedulerRunner {
    /// A runner without jobs that reads the time from `clock`.
    pub(crate) fn new(clock: Arc<dyn Clock>) -> SchedulerRunner {
        SchedulerRunner {
            clock,
            wake_hour: tokio::sync::Mutex::new(None),
            fixed: Vec::new(),
            others: Vec::new(),
        }
    }

    /// Adds a job at its place in a run: one of [`FIXED_ORDER`] (`schedule.run_due`,
    /// `trash.purge`, `auth.prune`) at its fixed place, any other after those, in the order
    /// added.
    pub(crate) fn add(&mut self, job: Box<dyn ScheduledJob>) {
        let place =
            |job: &dyn ScheduledJob| FIXED_ORDER.iter().position(|name| *name == job.name());
        let Some(at) = place(job.as_ref()) else {
            self.others.push(job);
            return;
        };
        let index = self
            .fixed
            .iter()
            .position(|other| place(other.as_ref()) > Some(at))
            .unwrap_or(self.fixed.len());
        self.fixed.insert(index, job);
    }

    /// Runs every job once at the app clock's now. Returns one entry per system operation it
    /// ran, in execution order.
    pub async fn run(&self) -> Vec<ExecutedJob> {
        let now = self.clock.now();
        let mut executed = Vec::new();
        for job in self.fixed.iter().chain(&self.others) {
            executed.extend(job.run(now).await);
        }
        executed
    }

    /// Runs the one job named `name` at the app clock's now: what the framework task
    /// `oxleaf:<name>` does. Returns one entry per system operation it ran; none for a name no
    /// job has.
    pub async fn run_job(&self, name: &str) -> Vec<ExecutedJob> {
        let now = self.clock.now();
        match self
            .fixed
            .iter()
            .chain(&self.others)
            .find(|job| job.name() == name)
        {
            Some(job) => job.run(now).await,
            None => Vec::new(),
        }
    }

    /// A restored fixture has an empty cache and a clock of its own.
    #[cfg(feature = "testing")]
    pub(crate) async fn reset_wake_hour(&self) {
        *self.wake_hour.lock().await = None;
    }

    /// The first content request of the hour tries each housekeeping task. Other requests
    /// go straight through. A cancelled check or failed cache connection can be retried.
    pub(crate) async fn on_wake(&self) {
        let hour = self.clock.now().as_second().div_euclid(3600);
        let Ok(mut last) = self.wake_hour.try_lock() else {
            return;
        };
        if *last == Some(hour) {
            return;
        }
        for job in OXLEAF_JOBS {
            if job.name != super::schedule::due::NAME
                && let Err(error) = self.run_task(job.name).await
            {
                laravel::report(error);
                return;
            }
        }
        *last = Some(hour);
    }

    /// Task and wake share a claim per UTC hour. Including the hour in the key keeps a claim
    /// made just before the boundary from suppressing the next hour's work.
    pub(crate) async fn run_task(&self, name: &str) -> laravel::Result<()> {
        if name != super::schedule::due::NAME {
            let hour = self.clock.now().as_second().div_euclid(3600);
            let key = format!("oxleaf:housekeeping:{name}:{hour}");
            if !laravel::cache::add(&key, true, SignedDuration::from_secs(3600)).await? {
                return Ok(());
            }
        }
        self.run_job(name).await;
        Ok(())
    }

    /// The names of the jobs in the order a run runs them.
    #[must_use]
    pub fn job_names(&self) -> Vec<&'static str> {
        self.fixed
            .iter()
            .chain(&self.others)
            .map(|job| job.name())
            .collect()
    }
}

impl std::fmt::Debug for SchedulerRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SchedulerRunner")
            .field("jobs", &self.job_names())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Which job ran at which time, in run order.
    type Log = Arc<Mutex<Vec<(&'static str, Timestamp)>>>;

    /// A job that records the time it ran at and reports one executed operation when `reports`.
    struct Recorder {
        name: &'static str,
        log: Log,
        reports: bool,
    }

    #[async_trait]
    impl ScheduledJob for Recorder {
        fn name(&self) -> &'static str {
            self.name
        }

        async fn run(&self, now: Timestamp) -> Vec<ExecutedJob> {
            self.log.lock().expect("the log").push((self.name, now));
            if self.reports {
                vec![ExecutedJob {
                    job: self.name.to_owned(),
                    operation: Some("PublishScheduled".to_owned()),
                    leaf: None,
                    asset: None,
                    site: Some("demo-en".to_owned()),
                    outcome: JobOutcome::Done,
                }]
            } else {
                Vec::new()
            }
        }
    }

    struct Fixed(Timestamp);

    impl Clock for Fixed {
        fn now(&self) -> Timestamp {
            self.0
        }
    }

    #[laravel::test]
    async fn a_run_runs_the_fixed_jobs_in_their_order_then_the_others_at_one_now() {
        let now: Timestamp = "2026-12-08T09:00:01Z".parse().expect("a time");
        let log = Arc::new(Mutex::new(Vec::new()));
        let job = |name, reports| {
            Box::new(Recorder {
                name,
                log: Arc::clone(&log),
                reports,
            })
        };
        let mut runner = SchedulerRunner::new(Arc::new(Fixed(now)));
        runner.add(job("uploads.sweep", false));
        runner.add(job("auth.prune", false));
        runner.add(job("schedule.run_due", true));
        runner.add(job("app.report", true));
        runner.add(job("trash.purge", false));

        let executed = runner.run().await;

        assert_eq!(
            runner.job_names(),
            [
                "schedule.run_due",
                "trash.purge",
                "auth.prune",
                "uploads.sweep",
                "app.report"
            ]
        );
        assert_eq!(
            *log.lock().expect("the log"),
            runner
                .job_names()
                .into_iter()
                .map(|name| (name, now))
                .collect::<Vec<_>>()
        );
        let jobs: Vec<&str> = executed.iter().map(|job| job.job.as_str()).collect();
        assert_eq!(jobs, ["schedule.run_due", "app.report"]);
        assert_eq!(
            serde_json::to_value(&executed[0]).expect("JSON"),
            serde_json::json!({
                "job": "schedule.run_due",
                "operation": "PublishScheduled",
                "leaf": null,
                "asset": null,
                "site": "demo-en",
                "outcome": "done",
            })
        );
    }

    #[cfg(feature = "testing")]
    #[laravel::test]
    async fn wakes_and_the_scheduler_share_claims_only_within_the_same_utc_hour() {
        let app = crate::testing::TestApp::fixture(crate::testing::Fixture::Ux).await;
        let log = Log::default();
        let process = |now: &str| {
            let mut runner = SchedulerRunner::new(Arc::new(Fixed(now.parse().expect("time"))));
            for job in OXLEAF_JOBS {
                runner.add(Box::new(Recorder {
                    name: job.name,
                    log: log.clone(),
                    reports: false,
                }));
            }
            runner
        };
        let first = process("2026-12-08T09:59:59.999Z");
        let replica = process("2026-12-08T09:59:59.999Z");
        let next = process("2026-12-08T10:00:00Z");
        app.scope(async || {
            first.run_task("auth.prune").await.expect("regular task");
            first.on_wake().await;
            first.on_wake().await;
            replica.on_wake().await;
            next.on_wake().await;
            next.run_task("trash.purge").await.expect("regular task");
        })
        .await;
        let called: Vec<_> = log
            .lock()
            .expect("log")
            .iter()
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(
            called,
            [
                "auth.prune",
                "trash.purge",
                "uploads.sweep",
                "trash.purge",
                "auth.prune",
                "uploads.sweep"
            ]
        );
    }

    #[laravel::test]
    async fn run_job_runs_only_the_job_of_that_name() {
        let now: Timestamp = "2026-12-08T09:00:01Z".parse().expect("a time");
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut runner = SchedulerRunner::new(Arc::new(Fixed(now)));
        for (name, reports) in [("schedule.run_due", true), ("auth.prune", false)] {
            runner.add(Box::new(Recorder {
                name,
                log: Arc::clone(&log),
                reports,
            }));
        }

        let executed = runner.run_job("schedule.run_due").await;
        let nothing = runner.run_job("trash.purge").await;

        assert_eq!(*log.lock().expect("the log"), [("schedule.run_due", now)]);
        assert_eq!(executed.len(), 1);
        assert!(nothing.is_empty());
    }

    /// Every job of the list gets a place, so the runner of an app holds each one, and each has its
    /// task.
    #[test]
    fn the_runner_holds_every_job_of_the_list_once() {
        let mut names: Vec<&str> = OXLEAF_JOBS.iter().map(|job| job.name).collect();
        names.sort_unstable();
        names.dedup();

        assert_eq!(names.len(), OXLEAF_JOBS.len(), "a job name occurs twice");
        let now = "2026-12-01T12:00:00Z".parse().expect("a time");
        let mut runner = SchedulerRunner::new(Arc::new(Fixed(now)));
        for job in OXLEAF_JOBS {
            runner.add(Box::new(Recorder {
                name: job.name,
                log: Arc::default(),
                reports: false,
            }));
        }
        assert_eq!(runner.job_names().len(), OXLEAF_JOBS.len());
    }
}
