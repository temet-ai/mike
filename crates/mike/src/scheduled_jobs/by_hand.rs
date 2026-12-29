use std::ffi::OsString;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Stdio;

use anyhow::Context;
use chrono::{DateTime, Utc};
use rustix::process::{Pid, Signal as SignalToSend, kill_process};
use tokio::process::{Child, Command};
use tokio::signal::unix::{SignalKind, signal};

use super::control::{RunRecord, Trigger};
use super::history;
use super::jobs::{JOBS, Job};
use super::runner::{JOB_RUN_VAR, RunReport, RunResult, StartedBy, classify, program, run_program};
use crate::store::persistence::PersistHandle;

const FAILED: i32 = 1;
const ENDED_BY_SIGNAL: i32 = 128;

#[derive(Debug, Default)]
pub(super) struct HandRun {
    exit_code: Option<i32>,
    stopped: bool,
}

impl HandRun {
    pub(super) async fn wait(&mut self, child: &mut Child) -> RunResult {
        let (Ok(mut interrupted), Ok(mut told_to_end)) = (
            signal(SignalKind::interrupt()),
            signal(SignalKind::terminate()),
        ) else {
            return self.ended(child.wait().await);
        };
        loop {
            tokio::select! {
                status = child.wait() => return self.ended(status),
                _ = interrupted.recv() => self.stopped = true,
                _ = told_to_end.recv() => {
                    self.stopped = true;
                    tell_to_end(child);
                }
            }
        }
    }

    fn ended(&mut self, status: std::io::Result<std::process::ExitStatus>) -> RunResult {
        match status {
            Ok(status) => {
                self.exit_code = status
                    .code()
                    .or_else(|| status.signal().map(|signal| ENDED_BY_SIGNAL + signal));
                classify(status)
            }
            Err(e) => RunResult::Unrunnable(format!("waiting for it failed: {e}")),
        }
    }
}

fn tell_to_end(child: &Child) {
    let pid = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw);
    if let Some(pid) = pid {
        let _already_gone = kill_process(pid, SignalToSend::TERM);
    }
}

pub(crate) fn job_named(name: &str) -> Option<&'static Job> {
    JOBS.iter().find(|job| job.name == name)
}

pub(crate) fn is_already_a_run_of(job: &Job) -> bool {
    std::env::var_os(JOB_RUN_VAR).is_some_and(|name| name == job.name)
}

pub(crate) fn script_of(job: &Job, root: &Path) -> anyhow::Result<Vec<OsString>> {
    let program = program(root, job).map_err(|why| anyhow::anyhow!(why))?;
    Ok(program
        .into_iter()
        .chain(job.args.iter().map(OsString::from))
        .collect())
}

pub(crate) async fn run_and_record(
    job: &'static Job,
    program: &[OsString],
    database_url: impl FnOnce() -> anyhow::Result<String>,
) -> i32 {
    let Some((executable, args)) = program.split_first() else {
        return FAILED;
    };
    let mut command = Command::new(executable);
    command.args(args).stdin(Stdio::inherit());
    let mut by_hand = HandRun::default();
    let started_at = Utc::now();
    let report = run_program(command, job, StartedBy::Hand(&mut by_hand)).await;
    if let RunResult::Unrunnable(why) = &report.result {
        eprintln!("mike: {} could not be run: {why}", job.name);
    }
    if !by_hand.stopped
        && let Err(e) = record(job, report, started_at, database_url).await
    {
        eprintln!(
            "mike: this run of {} was not recorded, so mike does not know how it ended: {e:#}",
            job.name
        );
    }
    by_hand.exit_code.unwrap_or(FAILED)
}

async fn record(
    job: &'static Job,
    report: RunReport,
    started_at: DateTime<Utc>,
    database_url: impl FnOnce() -> anyhow::Result<String>,
) -> anyhow::Result<()> {
    let finished_at = Utc::now();
    let machine = crate::machine_identity::load_default()
        .await
        .context("could not read this machine's identity")?
        .machine_uuid;
    let persist = PersistHandle::connect_existing(&database_url()?)
        .await
        .context("could not connect to the database")?;
    let mut schedule = history::load(&persist, job, Some(machine))
        .await
        .map(|runs| history::restore(job, &runs).schedule)
        .unwrap_or_default();
    if !report.result.waits_for_redeploy() {
        schedule.finish_manual(finished_at, report.result.completed());
    }
    let run = RunRecord {
        trigger: Trigger::Manual,
        started_at,
        finished_at,
        duration_ms: u64::try_from(report.duration.as_millis()).unwrap_or(u64::MAX),
        result: report.result,
        tail: report.tail,
    };
    let outcome = history::Outcome {
        machine: Some(machine),
        record: &run,
        consecutive_failures: schedule.consecutive_failures(),
        retry_after: schedule.retry_after(),
    };
    history::try_save(&persist, job, &outcome).await?;
    Ok(())
}
