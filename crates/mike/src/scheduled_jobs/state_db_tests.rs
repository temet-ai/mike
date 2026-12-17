use std::os::unix::fs::PermissionsExt;

use chrono::{TimeDelta, Utc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::control::{self, Control, RunRecord, Trigger};
use super::jobs::{AUDIT, Job, PROMOTE};
use super::run_now::{self, RefusalReason, request_job_run};
use super::runner::RunResult;
use super::{Schedule, Worker, history, spec};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};
use crate::store::persistence::web_repo::WebPersist as _;

static JOB: &Job = &PROMOTE;

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle, Uuid)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    Ok((persist, db, machine))
}

async fn save_run(
    persist: &PersistHandle,
    machine: Uuid,
    trigger: Trigger,
    hours_ago: i64,
) -> chrono::DateTime<Utc> {
    let started_at = crate::worker_state::record::now_micros() - TimeDelta::hours(hours_ago);
    let record = RunRecord {
        trigger,
        started_at,
        finished_at: started_at + TimeDelta::seconds(5),
        duration_ms: 5_000,
        result: RunResult::Succeeded,
        tail: Vec::new(),
    };
    let outcome = history::Outcome {
        machine: Some(machine),
        record: &record,
        consecutive_failures: 0,
        retry_after: None,
    };
    history::save(persist, JOB, &outcome).await;
    started_at
}

#[tokio::test]
async fn scheduled_job_seeds_from_schedule_runs() -> anyhow::Result<()> {
    let (persist, _db, machine) = connect().await?;
    let scheduled = save_run(&persist, machine, Trigger::Schedule, 5).await;
    save_run(&persist, machine, Trigger::Manual, 1).await;
    let Some(record) = spec::open(Some(&persist), JOB).await else {
        anyhow::bail!("a known job has a worker record");
    };
    assert_eq!(record.last_finished(), Some(scheduled));
    Ok(())
}

fn checkout(body: &str) -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(JOB.script);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(dir)
}

#[tokio::test]
async fn run_now_after_status_split() -> anyhow::Result<()> {
    let (persist, _db, _machine) = connect().await?;
    control::install_in_force(&crate::mike_state::InForce::default());
    let dir = checkout("echo ran by hand")?;
    control::update(JOB.name, |s| {
        *s = Control {
            started: true,
            root: Some(dir.path().to_path_buf()),
            ..Control::default()
        };
    });
    let mut worker = Worker {
        job: JOB,
        root: dir.path().to_path_buf(),
        persist: Some(persist.clone()),
        machine: None,
        record: None,
        shutdown: CancellationToken::new(),
        schedule: Schedule::default(),
        enabled: true,
    };
    worker.restore().await;
    let before = history::load(&persist, JOB, persist.host_machine()).await;
    let first = request_job_run(JOB, Utc::now()).map_err(|r| anyhow::anyhow!(r.message))?;
    assert!(!first.already_requested);
    let second = request_job_run(JOB, Utc::now()).map_err(|r| anyhow::anyhow!(r.message))?;
    assert!(second.already_requested);
    worker.tick().await;
    let runs = persist
        .web()
        .latest_scheduled_job_runs(JOB.name, persist.host_machine())
        .await?;
    assert_eq!(
        runs.latest.as_ref().map(|run| run.trigger.as_str()),
        Some("manual")
    );
    assert_eq!(
        runs.last_scheduled_start,
        before.and_then(|held| held.last_scheduled_start)
    );
    let facts = history::facts(Some(&persist), JOB, Utc::now()).await;
    assert_eq!(facts.last_run.map(|run| run.trigger), Some(Trigger::Manual));
    control::update(JOB.name, |s| s.needs_checkout = true);
    let Err(refusal) = request_job_run(JOB, Utc::now()) else {
        anyhow::bail!("a job without a checkout must refuse Run now");
    };
    assert_eq!(refusal.reason, RefusalReason::NoScripts);
    Ok(())
}

async fn asked_for(
    persist: &PersistHandle,
    job: &'static Job,
    owner: Option<Uuid>,
) -> anyhow::Result<(super::JobView, RefusalReason, String)> {
    control::update(job.name, |held| {
        *held = Control {
            started: true,
            root: Some("/srv/mike".into()),
            ..Control::default()
        };
    });
    let Err(refusal) = super::lease::holds(Some(persist), job, super::TICK).await else {
        anyhow::bail!("{} was admitted", job.name);
    };
    let record = spec::open(Some(persist), job)
        .await
        .ok_or_else(|| anyhow::anyhow!("no worker record"))?;
    record.refused(refusal);
    let now = Utc::now();
    let status = super::snapshot(Some(persist), job, now).await;
    let view = super::build_view(job, &status, owner, now);
    let refused =
        run_now::refusal(job, &status).ok_or_else(|| anyhow::anyhow!("run now was accepted"))?;
    Ok((view, refused.reason, refused.message))
}

#[tokio::test]
async fn a_fenced_machine_is_not_another_owner() -> anyhow::Result<()> {
    let (persist, _db, machine) = connect().await?;
    persist.set_last_beat_age(std::time::Duration::from_secs(3600));
    let (view, reason, message) = asked_for(&persist, &AUDIT, None).await?;
    assert_eq!(view.state, super::JobState::Unavailable);
    assert!(view.detail.contains("machine fenced"), "{}", view.detail);
    assert!(!view.detail.contains("nother machine"), "{}", view.detail);
    assert!(!view.detail.contains("holds it"), "{}", view.detail);
    assert_eq!(view.next_run_at, None);
    assert_eq!(reason, RefusalReason::NotAdmitted);
    assert!(message.contains("machine fenced"), "{message}");

    let (own, _, _) = asked_for(&persist, &AUDIT, Some(machine)).await?;
    assert!(!own.detail.contains("holds it"), "{}", own.detail);
    let other = Uuid::new_v4();
    let (held, _, _) = asked_for(&persist, &AUDIT, Some(other)).await?;
    assert!(
        held.detail.contains(&format!("Machine {other} holds it.")),
        "{}",
        held.detail
    );
    Ok(())
}

#[tokio::test]
async fn a_lease_held_elsewhere_names_the_owner() -> anyhow::Result<()> {
    let (persist, _db, _machine) = connect().await?;
    let other = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    let held = persist
        .claim_llm_worker_lease(AUDIT.name, other, std::time::Duration::from_secs(180), &[])
        .await?;
    assert!(held);
    let owner = persist
        .list_llm_worker_leases()
        .await?
        .into_iter()
        .find(|lease| lease.role == AUDIT.name && lease.lease_fresh)
        .map(|lease| lease.machine_uuid);
    assert_eq!(owner, Some(other));
    let (view, reason, _) = asked_for(&persist, &AUDIT, owner).await?;
    assert_eq!(view.state, super::JobState::Ok);
    assert!(view.detail.contains(&other.to_string()), "{}", view.detail);
    assert_eq!(reason, RefusalReason::HeldElsewhere);
    Ok(())
}
