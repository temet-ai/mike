use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use uuid::Uuid;

use super::jobs::{JOBS, Job};
use super::schedule::Period;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::worker_state::{Cadence, SeedFuture, WorkerRecord, WorkerSpec, record_seeded};

static NAMES: LazyLock<BTreeMap<&'static str, &'static str>> = LazyLock::new(|| {
    JOBS.iter()
        .map(|job| {
            let name: &'static str = Box::leak(
                crate::serve::worker_specs::scheduled_job_name(job.name).into_boxed_str(),
            );
            (job.name, name)
        })
        .collect()
});

pub(crate) fn name_of(job: &Job) -> String {
    crate::serve::worker_specs::scheduled_job_name(job.name)
}

fn period(job: &Job) -> Duration {
    match job.cadence.period {
        Period::Hour => Duration::from_secs(3_600),
        Period::Day => Duration::from_secs(86_400),
        Period::Week => Duration::from_secs(7 * 86_400),
    }
}

pub(crate) fn spec_of(job: &Job) -> Option<WorkerSpec> {
    let name = NAMES.get(job.name)?;
    let spec = WorkerSpec::new(name, Cadence::Every(period(job))).ticks_every(super::TICK);
    let role = job
        .leased
        .then(|| crate::worker_roles::job(job.name))
        .flatten();
    Some(match role {
        Some(role) => spec.role(role),
        None => spec,
    })
}

fn seed<'a>(persist: &'a PersistHandle, job: &'a Job, machine: Option<Uuid>) -> SeedFuture<'a> {
    let scope = if job.leased { None } else { machine };
    Box::pin(async move {
        let runs = persist
            .web()
            .latest_scheduled_job_runs(job.name, scope)
            .await?;
        Ok(runs.last_scheduled_start)
    })
}

pub(super) async fn open(
    persist: Option<&PersistHandle>,
    job: &'static Job,
) -> Option<WorkerRecord> {
    let spec = spec_of(job)?;
    let seeded = persist.map(|handle| seed(handle, job, handle.host_machine()));
    Some(record_seeded(persist, spec, seeded).await)
}

#[cfg(test)]
#[path = "spec_tests.rs"]
mod spec_tests;

pub(super) fn declined(
    persist: Option<&PersistHandle>,
    job: &Job,
    skip: crate::worker_state::Skip,
) {
    if let Some(spec) = spec_of(job) {
        crate::worker_state::declined(persist, spec, skip);
    }
}
