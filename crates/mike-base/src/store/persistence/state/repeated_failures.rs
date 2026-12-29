use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::types::Json;
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};
use super::mike_now::MikeNowRow;
use crate::mike_state::failing::{Failing, PassKind, Reason, Repeated, WorkerFailing, report_path};

const FAILING_JOBS: &str = include_str!("failing_jobs.sql");
const FAILING_WORKERS: &str = include_str!("failing_workers.sql");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailingKind {
    Job,
    Worker,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailingPass {
    pub pass: Option<PassKind>,
    pub first_at: Option<DateTime<Utc>>,
    pub last_at: Option<DateTime<Utc>>,
    pub reasons: Vec<Repeated>,
    pub differing_latest: Vec<Reason>,
}

impl FailingPass {
    fn of(pass: Option<PassKind>, failing: &Failing) -> Option<Self> {
        let reasons = failing.shown();
        (!reasons.is_empty()).then(|| Self {
            pass,
            first_at: failing.first_at,
            last_at: failing.last_at,
            reasons,
            differing_latest: failing.differing_latest(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeptReport {
    pub run_id: i64,
    pub finished_at: DateTime<Utc>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepeatedFailure {
    pub kind: FailingKind,
    pub name: String,
    pub machine_uuid: Option<Uuid>,
    pub machine_name: Option<String>,
    pub anchor: String,
    pub passes: Vec<FailingPass>,
    pub report: Option<KeptReport>,
    pub report_path: Option<String>,
}

#[derive(sqlx::FromRow)]
struct JobRow {
    job_name: String,
    worker: String,
    on_machine: Uuid,
    run_id: i64,
    run_machine: Option<Uuid>,
    failing: Json<Failing>,
    output_tail: String,
    report_run_id: Option<i64>,
    report_finished_at: Option<DateTime<Utc>>,
    report_path: Option<String>,
}

impl JobRow {
    fn kept_report(&self) -> Option<KeptReport> {
        Some(KeptReport {
            run_id: self.report_run_id?,
            finished_at: self.report_finished_at?,
            path: self.report_path.clone()?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct FailingWorkerRow {
    worker: String,
    machine_uuid: Uuid,
    failing: Json<WorkerFailing>,
}

fn runs_on(machines: &[MikeNowRow], machine: Uuid, worker: &str) -> bool {
    machines
        .iter()
        .filter(|row| row.machine_uuid == machine && row.up)
        .filter_map(|row| row.expected_workers.as_ref())
        .any(|expected| expected.iter().any(|name| name == worker))
}

fn named(
    kind: FailingKind,
    name: String,
    machine: Option<Uuid>,
    machines: &[MikeNowRow],
    passes: Vec<FailingPass>,
) -> RepeatedFailure {
    let kind_name = match kind {
        FailingKind::Job => "job",
        FailingKind::Worker => "worker",
    };
    let on = machine.map_or_else(|| "unknown".to_owned(), |machine| machine.to_string());
    RepeatedFailure {
        anchor: format!("failing-{kind_name}-{on}-{name}"),
        kind,
        name,
        machine_uuid: machine,
        machine_name: machine.map(|machine| {
            machines
                .iter()
                .find(|row| row.machine_uuid == machine)
                .and_then(|row| row.name.clone())
                .unwrap_or_else(|| machine.to_string())
        }),
        passes,
        report: None,
        report_path: None,
    }
}

fn failing_jobs(rows: Vec<JobRow>, machines: &[MikeNowRow]) -> Vec<RepeatedFailure> {
    let mut seen = BTreeSet::new();
    rows.into_iter()
        .filter(|row| runs_on(machines, row.on_machine, &row.worker))
        .filter(|row| seen.insert(row.run_id))
        .filter_map(|row| {
            let pass = FailingPass::of(None, &row.failing)?;
            let report = row.kept_report();
            Some(RepeatedFailure {
                report_path: row
                    .output_tail
                    .lines()
                    .find_map(report_path)
                    .map(str::to_owned),
                report,
                ..named(
                    FailingKind::Job,
                    row.job_name,
                    row.run_machine,
                    machines,
                    vec![pass],
                )
            })
        })
        .collect()
}

fn failing_workers(rows: Vec<FailingWorkerRow>, machines: &[MikeNowRow]) -> Vec<RepeatedFailure> {
    rows.into_iter()
        .filter(|row| runs_on(machines, row.machine_uuid, &row.worker))
        .filter_map(|row| {
            let passes: Vec<FailingPass> = row
                .failing
                .kinds()
                .filter_map(|(kind, failing)| FailingPass::of(Some(kind), failing))
                .collect();
            (!passes.is_empty()).then(|| {
                named(
                    FailingKind::Worker,
                    row.worker,
                    Some(row.machine_uuid),
                    machines,
                    passes,
                )
            })
        })
        .collect()
}

impl PersistHandle {
    pub async fn read_repeated_failures(
        &self,
        machines: &[MikeNowRow],
    ) -> Result<Vec<RepeatedFailure>, PersistError> {
        crate::metrics::time_db("read_repeated_failures", async move {
            let jobs = sqlx::query_as::<_, JobRow>(FAILING_JOBS).fetch_all(&self.pool);
            let workers =
                sqlx::query_as::<_, FailingWorkerRow>(FAILING_WORKERS).fetch_all(&self.pool);
            let (jobs, workers) = tokio::try_join!(jobs, workers)?;
            let mut found = failing_jobs(jobs, machines);
            found.extend(failing_workers(workers, machines));
            Ok(found)
        })
        .await
    }
}
