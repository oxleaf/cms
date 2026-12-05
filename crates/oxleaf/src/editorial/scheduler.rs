//! The scheduler runner (docs/spec/editorial-access.md 6.5).
//!
//! `OxleafServiceProvider` registers [`SchedulerRunner::run`] with the framework's scheduler to
//! run every minute, on one runner when several instances exist; the test kit's
//! `TestApp::run_scheduler` and the test-mode endpoint of the scheduler call the same method.
//!
//! A run reads the app clock once and runs every job at that time, in a fixed order:
//! `schedule.run_due` (section 6.4), `trash.purge` (10.6), `auth.prune` (11.9), then the jobs
//! other modules registered, in registration order. The result has one [`ExecutedJob`] per system
//! operation; a housekeeping job adds none.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::clock::Clock;
use crate::id::{AssetId, LeafId};

/// The jobs whose place in a run is fixed, in that order (6.5).
const FIXED_ORDER: [&str; 3] = ["schedule.run_due", "trash.purge", "auth.prune"];

/// Runs the scheduled jobs: a singleton of the app's container.
pub struct SchedulerRunner {
    clock: Arc<dyn Clock>,
    /// The jobs of [`FIXED_ORDER`] that exist so far, in that order.
    fixed: Vec<Box<dyn ScheduledJob>>,
    /// The jobs other modules registered, in registration order.
    registered: Vec<Box<dyn ScheduledJob>>,
}

/// One scheduled job: a housekeeping job, or a job that runs system operations through the
/// dispatcher.
#[async_trait]
pub trait ScheduledJob: Send + Sync {
    /// The job's name, for example `"uploads.sweep"`.
    fn name(&self) -> &'static str;
    /// Runs the job once at `now`. Returns one entry per system operation it ran, in execution
    /// order; empty for a housekeeping job.
    async fn run(&self, now: DateTime<Utc>) -> Vec<ExecutedJob>;
}

/// One system operation a run executed. Its JSON form is the object of
/// docs/spec/harness.md 5.6: the keys `job`, `operation`, `leaf`, `asset`, `site` and `outcome`,
/// absent values as `null`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExecutedJob {
    /// `"schedule.run_due"`, `"trash.purge"`, ...
    pub job: String,
    /// `"PublishScheduled"`, `"UnpublishScheduled"`, `"PurgeTrashItem"`.
    pub operation: Option<String>,
    pub leaf: Option<LeafId>,
    pub asset: Option<AssetId>,
    pub site: Option<String>,
    pub outcome: JobOutcome,
}

/// How one system operation of a run ended (6.4, 6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobOutcome {
    Done,
    Cancelled,
    Skipped,
    Failed,
}

impl SchedulerRunner {
    /// A runner without jobs that reads the time from `clock`.
    pub(crate) fn new(clock: Arc<dyn Clock>) -> SchedulerRunner {
        SchedulerRunner {
            clock,
            fixed: Vec::new(),
            registered: Vec::new(),
        }
    }

    /// Adds one of the jobs whose place in a run is fixed (`schedule.run_due`, `trash.purge`,
    /// `auth.prune`) at that place.
    ///
    /// # Panics
    ///
    /// Panics for a job of another name: such a job is registered with
    /// [`register`](Self::register).
    pub(crate) fn add_fixed(&mut self, job: Box<dyn ScheduledJob>) {
        let place = |job: &dyn ScheduledJob| {
            FIXED_ORDER
                .iter()
                .position(|name| *name == job.name())
                .unwrap_or_else(|| panic!("{} has no fixed place in a run", job.name()))
        };
        let at = place(job.as_ref());
        let index = self
            .fixed
            .iter()
            .position(|other| place(other.as_ref()) > at)
            .unwrap_or(self.fixed.len());
        self.fixed.insert(index, job);
    }

    /// Runs every job once at the app clock's now. Returns one entry per system operation it
    /// ran, in execution order.
    pub async fn run(&self) -> Vec<ExecutedJob> {
        let now = self.clock.now();
        let mut executed = Vec::new();
        for job in self.fixed.iter().chain(&self.registered) {
            executed.extend(job.run(now).await);
        }
        executed
    }

    /// Adds a job that runs after the jobs of Oxleaf's own modules, in registration order
    /// (docs/spec/assets.md: `uploads.sweep`).
    pub fn register(&mut self, job: Box<dyn ScheduledJob>) {
        self.registered.push(job);
    }

    /// The names of the jobs in the order a run runs them.
    #[must_use]
    pub fn job_names(&self) -> Vec<&'static str> {
        self.fixed
            .iter()
            .chain(&self.registered)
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
    type Log = Arc<Mutex<Vec<(&'static str, DateTime<Utc>)>>>;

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

        async fn run(&self, now: DateTime<Utc>) -> Vec<ExecutedJob> {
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

    struct Fixed(DateTime<Utc>);

    impl Clock for Fixed {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    #[laravel::test]
    async fn a_run_runs_the_fixed_jobs_in_their_order_then_the_registered_ones_at_one_now() {
        let now: DateTime<Utc> = "2026-12-08T09:00:01Z".parse().expect("a time");
        let log = Arc::new(Mutex::new(Vec::new()));
        let job = |name, reports| {
            Box::new(Recorder {
                name,
                log: Arc::clone(&log),
                reports,
            })
        };
        let mut runner = SchedulerRunner::new(Arc::new(Fixed(now)));
        runner.register(job("uploads.sweep", false));
        runner.add_fixed(job("auth.prune", false));
        runner.add_fixed(job("schedule.run_due", true));
        runner.register(job("app.report", true));
        runner.add_fixed(job("trash.purge", false));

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

    #[test]
    #[should_panic(expected = "app.report has no fixed place in a run")]
    fn a_job_of_another_name_has_no_fixed_place() {
        let now = "2026-12-01T12:00:00Z".parse().expect("a time");
        let mut runner = SchedulerRunner::new(Arc::new(Fixed(now)));
        runner.add_fixed(Box::new(Recorder {
            name: "app.report",
            log: Arc::default(),
            reports: false,
        }));
    }
}
