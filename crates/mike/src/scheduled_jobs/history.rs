use crate::store::persistence::web_repo::WebPersist as _;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::control::{RunFacts, RunRecord, Trigger};
use super::jobs::Job;
use super::runner::{RunResult, SCHEMA_MISMATCH};
use super::schedule::Schedule;
use crate::store::persistence::scheduled_job_runs::{JobRunRow, LatestJobRuns};
use crate::store::persistence::{PersistError, PersistHandle};

#[cfg(test)]
#[path = "history_tests.rs"]
mod history_tests;

#[derive(Debug, Clone)]
pub(super) struct Restored {
    pub(super) schedule: Schedule,
    pub(super) last_run: Option<RunRecord>,
    pub(super) last_scheduled_started_at: Option<DateTime<Utc>>,
}

pub(super) struct Outcome<'a> {
    pub(super) machine: Option<Uuid>,
    pub(super) record: &'a RunRecord,
    pub(super) consecutive_failures: u32,
    pub(super) retry_after: Option<DateTime<Utc>>,
}

fn result_columns(result: &RunResult) -> (&'static str, Option<String>) {
    match result {
        RunResult::Succeeded => ("succeeded", None),
        RunResult::Alarmed(_) => ("alarmed", None),
        RunResult::Exited(_) => ("exited", None),
        RunResult::Signalled => ("signalled", None),
        RunResult::TimedOut(_) => ("timed_out", None),
        RunResult::Unrunnable(why) | RunResult::SchemaMismatch(why) => {
            ("unrunnable", Some(why.clone()))
        }
    }
}

fn result_from_row(job: &Job, row: &JobRunRow) -> RunResult {
    let code = row.exit_code.unwrap_or_default();
    match row.result_kind.as_str() {
        "succeeded" => RunResult::Succeeded,
        "alarmed" => RunResult::Alarmed(code),
        "exited" => RunResult::Exited(code),
        "signalled" => RunResult::Signalled,
        "timed_out" => RunResult::TimedOut(job.timeout),
        "unrunnable"
            if row
                .result_detail
                .as_deref()
                .is_some_and(|detail| detail.contains(SCHEMA_MISMATCH)) =>
        {
            RunResult::SchemaMismatch(row.result_detail.clone().unwrap_or_default())
        }
        other => RunResult::Unrunnable(
            row.result_detail
                .clone()
                .unwrap_or_else(|| format!("recorded as {other}")),
        ),
    }
}

pub(super) fn row(job: &Job, outcome: &Outcome<'_>) -> JobRunRow {
    let record = outcome.record;
    let (result_kind, result_detail) = result_columns(&record.result);
    JobRunRow {
        job_name: job.name.to_owned(),
        machine_uuid: outcome.machine,
        trigger: record.trigger.as_db().to_owned(),
        started_at: record.started_at,
        finished_at: record.finished_at,
        duration_ms: i64::try_from(record.duration_ms).unwrap_or(i64::MAX),
        result_kind: result_kind.to_owned(),
        exit_code: record.result.exit_code(),
        result_detail,
        output_tail: record.tail.join("\n"),
        consecutive_failures: i32::try_from(outcome.consecutive_failures).unwrap_or(i32::MAX),
        retry_after: outcome.retry_after,
    }
}

fn record_from_row(job: &Job, row: &JobRunRow) -> RunRecord {
    RunRecord {
        trigger: Trigger::from_db(&row.trigger),
        started_at: row.started_at,
        finished_at: row.finished_at,
        duration_ms: u64::try_from(row.duration_ms).unwrap_or_default(),
        result: result_from_row(job, row),
        tail: if row.output_tail.is_empty() {
            Vec::new()
        } else {
            row.output_tail.lines().map(str::to_owned).collect()
        },
    }
}

pub(super) fn restore(job: &Job, runs: &LatestJobRuns) -> Restored {
    let latest = runs.latest.as_ref();
    let failures = latest.map_or(0, |run| {
        u32::try_from(run.consecutive_failures).unwrap_or(0)
    });
    let retry_after = latest.and_then(|run| run.retry_after);
    Restored {
        schedule: Schedule::restored(
            &job.cadence,
            runs.last_scheduled_start,
            failures,
            retry_after,
        ),
        last_run: latest.map(|run| record_from_row(job, run)),
        last_scheduled_started_at: runs.last_scheduled_start,
    }
}

pub(super) async fn load(
    persist: &PersistHandle,
    job: &Job,
    machine: Option<Uuid>,
) -> Option<LatestJobRuns> {
    match persist
        .web()
        .latest_scheduled_job_runs(job.name, scope(job, machine))
        .await
    {
        Ok(runs) => Some(runs),
        Err(e) => {
            tracing::warn!(job = job.name, error = %e, "scheduled_jobs: could not read the run history — starting with none");
            None
        }
    }
}

fn scope(job: &Job, machine: Option<Uuid>) -> Option<Uuid> {
    if job.leased { None } else { machine }
}

pub(super) async fn count_earlier_failures(
    persist: &PersistHandle,
    job: &Job,
    machine: Option<Uuid>,
) {
    if let Err(e) = persist
        .web()
        .count_earlier_job_failures(job.name, scope(job, machine))
        .await
    {
        tracing::warn!(job = job.name, error = %e, "scheduled_jobs: the failures of earlier runs were not counted; the next run counts them");
    }
}

pub(super) async fn try_save(
    persist: &PersistHandle,
    job: &Job,
    outcome: &Outcome<'_>,
) -> Result<(), PersistError> {
    let report = super::report::kept_report(outcome.record).await;
    persist
        .web()
        .record_scheduled_job_run(
            &row(job, outcome),
            scope(job, outcome.machine),
            report.as_ref(),
        )
        .await
}

pub(super) async fn save(persist: &PersistHandle, job: &Job, outcome: &Outcome<'_>) {
    if let Err(e) = try_save(persist, job, outcome).await {
        tracing::warn!(job = job.name, error = %e, "scheduled_jobs: could not record the run in the database — it stays in memory only");
    }
}

pub(crate) async fn facts(
    persist: Option<&PersistHandle>,
    job: &'static Job,
    now: DateTime<Utc>,
) -> RunFacts {
    let Some(persist) = persist else {
        return RunFacts::default();
    };
    let Some(runs) = load(persist, job, persist.host_machine()).await else {
        return RunFacts::default();
    };
    let restored = restore(job, &runs);
    RunFacts {
        last_started_at: restored.last_run.as_ref().map(|run| run.started_at),
        last_scheduled_started_at: restored.last_scheduled_started_at,
        consecutive_failures: restored.schedule.consecutive_failures(),
        retry_after: restored.schedule.retry_after(),
        next_run_at: restored.schedule.next_run_at(&job.cadence, now),
        last_run: restored.last_run,
    }
}

pub(crate) async fn snapshot(
    persist: Option<&PersistHandle>,
    job: &'static Job,
    now: DateTime<Utc>,
) -> super::control::JobStatus {
    super::control::JobStatus {
        this_machine: persist.and_then(PersistHandle::host_machine),
        ..super::control::status_now(job, facts(persist, job, now).await)
    }
}
