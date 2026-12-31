mod alarm;
pub(crate) mod by_hand;
mod control;
mod history;
mod jobs;
mod lease;
pub(crate) mod reasons;
pub(crate) mod report;
mod root;
mod run_now;
mod runner;
mod schedule;
pub(crate) mod spec;
mod view;

use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::time::{Instant, MissedTickBehavior, interval_at};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::state::AppState;
use crate::store::persistence::PersistHandle;

#[cfg(test)]
pub(crate) use control::{
    Control, JobStatus, control as control_of, install_in_force, replace_for_tests,
};
pub(crate) use history::snapshot;
#[cfg(test)]
pub(crate) use jobs::leased_job_names;
pub(crate) use jobs::{JOBS, Job};
pub(crate) use root::{Presence, locate};
pub(crate) use run_now::{RefusalReason, RunRefusal, request_run};
pub(crate) use view::{JobScope, JobState, JobView, Repeats, build_view};

use crate::worker_state::{DueReason, Ran, Refusal, Skip, WorkerRecord};
use control::{RunRecord, Trigger};
use runner::{RunReport, RunResult, run_job, script_dir_missing};
use schedule::Schedule;

#[cfg(test)]
#[path = "worker_tests.rs"]
mod worker_tests;

const TICK: Duration = Duration::from_secs(60);

struct Worker {
    job: &'static Job,
    root: PathBuf,
    persist: Option<PersistHandle>,
    machine: Option<Uuid>,
    record: Option<WorkerRecord>,
    shutdown: CancellationToken,
    schedule: Schedule,
    enabled: bool,
}

pub(crate) fn spawn_scheduled_jobs(state: &AppState) {
    if let Some(url) = state.config.database_url.clone() {
        runner::share_database_url(url);
    }
    control::install_in_force(&state.in_force);
    let now = Utc::now();
    for (index, job) in JOBS.iter().enumerate() {
        let located = locate(job);
        if located.root.is_none() {
            log_no_working_directory();
        }
        let no_scripts = located
            .root
            .as_ref()
            .is_some_and(|root| script_dir_missing(root, job));
        let needs_checkout = located.presence == Presence::NeedsCheckout;
        control::update(job.name, |s| {
            s.started = true;
            s.process_started_at = Some(now);
            s.root = located.root.clone();
            s.script_dir_missing = no_scripts && !needs_checkout;
            s.needs_checkout = needs_checkout;
        });
        if let (Some(root), true) = (&located.root, located.runs_here()) {
            let mut worker = Worker {
                job,
                root: root.clone(),
                persist: state.persist().cloned(),
                machine: None,
                record: None,
                shutdown: state.shutdown(),
                schedule: Schedule::default(),
                enabled: job.enabled_by_default,
            };
            let first_tick = first_tick_after(index);
            state
                .tracker
                .spawn(async move { worker.run(first_tick).await });
            log_spawned(job, root);
        } else {
            let skip = if no_scripts && !needs_checkout {
                Skip::ScriptDirMissing
            } else {
                Skip::NoCheckout
            };
            spec::declined(state.persist(), job, skip);
        }
    }
}

fn first_tick_after(index: usize) -> Duration {
    let slots = u32::try_from(JOBS.len()).unwrap_or(u32::MAX).max(1);
    let slot = u32::try_from(index).unwrap_or(0) % slots;
    TICK / slots * slot
}

fn log_spawned(job: &Job, root: &std::path::Path) {
    tracing::info!(job = job.name, root = %root.display(), "scheduled_jobs: spawned");
}

fn log_no_working_directory() {
    tracing::warn!("scheduled_jobs: no script folder and no working directory — not running");
}

fn log_run(job: &Job, report: &RunReport, failures: u32, retry_after: Option<DateTime<Utc>>) {
    match report.result {
        RunResult::Succeeded => log_succeeded(job, report),
        RunResult::Alarmed(code) => log_alarmed(job, report, code),
        RunResult::SchemaMismatch(_) => log_waits_for_redeploy(job, report),
        _ => log_failed(job, report, failures, retry_after),
    }
}

fn log_alarmed(job: &Job, report: &RunReport, code: i32) {
    let tail = report.tail.join("\n");
    let duration_secs = report.duration.as_secs();
    tracing::warn!(job = job.name, exit_code = code, duration_secs, %tail, "scheduled_jobs: run finished with an alarm");
}

fn log_waits_for_redeploy(job: &Job, report: &RunReport) {
    let result = report.result.describe();
    tracing::warn!(job = job.name, %result, "scheduled_jobs: run skipped until this machine is redeployed");
}

fn log_succeeded(job: &Job, report: &RunReport) {
    let tail = report.tail.join("\n");
    let duration_secs = report.duration.as_secs();
    tracing::info!(job = job.name, duration_secs, %tail, "scheduled_jobs: run succeeded");
}

fn log_failed(job: &Job, report: &RunReport, failures: u32, retry_after: Option<DateTime<Utc>>) {
    let tail = report.tail.join("\n");
    let duration_secs = report.duration.as_secs();
    tracing::warn!(
        job = job.name,
        result = %report.result.describe(),
        duration_secs,
        consecutive_failures = failures,
        retry_after = ?retry_after,
        %tail,
        "scheduled_jobs: run failed"
    );
}

impl Worker {
    async fn run(&mut self, first_tick: Duration) {
        self.restore().await;
        let wake = run_now::wake(self.job.name);
        let mut ticker = interval_at(Instant::now() + first_tick, TICK);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = self.shutdown.cancelled() => return,
                _ = wake.notified() => self.tick().await,
                _ = ticker.tick() => self.tick().await,
            }
        }
    }

    async fn restore(&mut self) {
        self.record = spec::open(self.persist.as_ref(), self.job).await;
        let Some(persist) = &self.persist else {
            return;
        };
        self.machine = persist.host_machine();
        history::count_earlier_failures(persist, self.job, self.machine).await;
        let Some(runs) = history::load(persist, self.job, self.machine).await else {
            return;
        };
        self.schedule = history::restore(self.job, &runs).schedule;
    }

    async fn take_stored_failures(&mut self) {
        let Some(persist) = &self.persist else {
            return;
        };
        let Some(runs) = history::load(persist, self.job, self.machine).await else {
            return;
        };
        if runs.latest.is_some() {
            let stored = history::restore(self.job, &runs).schedule;
            self.schedule = std::mem::take(&mut self.schedule).with_failures_of(&stored);
        }
    }

    fn skipped(&self, skip: Skip) {
        self.refused(skip.into());
    }

    fn refused(&self, refusal: Refusal) {
        if let Some(record) = &self.record {
            record.refused(refusal);
        }
    }

    async fn tick(&mut self) {
        self.enabled = control::enabled(self.job);
        let no_scripts = self.refresh_script_dir();
        if !self.enabled {
            self.skipped(Skip::DisabledSetting);
            run_now::drop_request(self.job, "the job is turned off");
            return;
        }
        if no_scripts {
            self.skipped(Skip::ScriptDirMissing);
            run_now::drop_request(self.job, "the working directory has no scripts folder");
            return;
        }
        if let Err(refusal) = lease::holds(self.persist.as_ref(), self.job, TICK).await {
            run_now::drop_request(self.job, &refusal.in_words());
            self.refused(refusal);
            return;
        }
        let now = Utc::now();
        match self.trigger_at(now) {
            Some(trigger) => self.execute(trigger, now).await,
            None => {
                if let Some(record) = &self.record {
                    record.waiting();
                }
            }
        }
    }

    fn trigger_at(&mut self, now: DateTime<Utc>) -> Option<Trigger> {
        if run_now::take_request(self.job.name, now) {
            return Some(Trigger::Manual);
        }
        if !self.schedule.due(&self.job.cadence, now) {
            return None;
        }
        self.schedule.begin(&self.job.cadence, now);
        Some(Trigger::Schedule)
    }

    async fn execute(&mut self, trigger: Trigger, started_at: DateTime<Utc>) {
        control::update(self.job.name, |s| s.running_since = Some(started_at));
        if let Some(record) = &self.record {
            record.started();
        }
        self.take_stored_failures().await;
        let Some(report) = self.run_alive(trigger, TICK).await else {
            return;
        };
        self.finish(report, trigger, started_at).await;
    }

    async fn run_alive(&self, trigger: Trigger, beat_every: Duration) -> Option<RunReport> {
        let run = run_job(&self.root, self.job, trigger);
        tokio::pin!(run);
        let mut beat = interval_at(Instant::now() + beat_every, beat_every);
        beat.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = self.shutdown.cancelled() => return None,
                report = &mut run => return Some(report),
                _ = beat.tick() => {
                    let _still_held = lease::holds(self.persist.as_ref(), self.job, TICK).await;
                    if let Some(record) = &self.record {
                        record.alive();
                    }
                }
            }
        }
    }

    fn refresh_script_dir(&self) -> bool {
        let missing = script_dir_missing(&self.root, self.job);
        control::update(self.job.name, |s| s.script_dir_missing = missing);
        missing
    }

    async fn finish(&mut self, report: RunReport, trigger: Trigger, started_at: DateTime<Utc>) {
        let finished_at = Utc::now();
        let succeeded = report.result.completed();
        if !report.result.waits_for_redeploy() {
            match trigger {
                Trigger::Schedule => self.schedule.finish(finished_at, succeeded),
                Trigger::Manual => self.schedule.finish_manual(finished_at, succeeded),
            }
        }
        let failures = self.schedule.consecutive_failures();
        let retry_after = self.schedule.retry_after();
        log_run(self.job, &report, failures, retry_after);
        let record = RunRecord {
            trigger,
            started_at,
            finished_at,
            duration_ms: u64::try_from(report.duration.as_millis()).unwrap_or(u64::MAX),
            result: report.result,
            tail: report.tail,
        };
        control::update(self.job.name, |s| s.running_since = None);
        if let Some(persist) = &self.persist {
            let outcome = history::Outcome {
                machine: self.machine,
                record: &record,
                consecutive_failures: failures,
                retry_after,
            };
            history::save(persist, self.job, &outcome).await;
        }
        self.record_finish(&record, succeeded).await;
    }

    async fn record_finish(&self, run: &RunRecord, succeeded: bool) {
        let Some(record) = &self.record else {
            return;
        };
        let ran = match run.trigger {
            Trigger::Schedule => Ran::scheduled(false, DueReason::Scheduled),
            Trigger::Manual => Ran {
                empty: false,
                due: DueReason::Manual,
                window_start: None,
                trigger: crate::worker_state::Trigger::Manual,
            },
        };
        if succeeded {
            record.ran(ran).await;
        } else {
            record.failed(&run.result.describe(), ran).await;
        }
    }
}

#[cfg(test)]
#[path = "repeated_db_tests.rs"]
mod repeated_db_tests;

#[cfg(test)]
#[path = "state_db_tests.rs"]
mod state_db_tests;

#[cfg(test)]
#[path = "run_alive_db_tests.rs"]
mod run_alive_db_tests;
