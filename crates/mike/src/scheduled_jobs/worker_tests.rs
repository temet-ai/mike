use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::control::{self, Control};
use super::jobs::{JOBS, Job, KIT_REVIEWS, PROMOTE};
use super::schedule::Cadence;
use super::{Schedule, Worker, run_now};

const NEVER_OPEN: Cadence = Cadence {
    hours: &[],
    ..PROMOTE.cadence
};

static MANUAL_ONLY: Job = Job {
    name: "worker_test_manual_only",
    cadence: NEVER_OPEN,
    ..PROMOTE
};
static TURNED_OFF: Job = Job {
    name: "worker_test_turned_off",
    cadence: NEVER_OPEN,
    ..PROMOTE
};
static NO_SCRIPTS: Job = Job {
    name: "worker_test_no_scripts",
    cadence: NEVER_OPEN,
    mike_command: None,
    ..PROMOTE
};

fn checkout(body: &str) -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(PROMOTE.script);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(dir)
}

const MARKS_ITS_RUN: &str = "printf %s \"$MIKE_JOB_TRIGGER\" > \"$(dirname \"$0\")/ran.marker\"";

fn marker(dir: &tempfile::TempDir) -> PathBuf {
    let script = dir.path().join(PROMOTE.script);
    script
        .parent()
        .map_or_else(|| dir.path().to_path_buf(), std::path::Path::to_path_buf)
        .join("ran.marker")
}

fn worker(job: &'static Job, root: PathBuf, enabled: bool) -> Worker {
    control::update(job.name, |s| {
        *s = Control {
            started: true,
            root: Some(root.clone()),
            ..Control::default()
        };
    });
    Worker {
        job,
        root,
        persist: None,
        machine: None,
        record: None,
        shutdown: CancellationToken::new(),
        schedule: Schedule::default(),
        enabled,
    }
}

#[tokio::test]
async fn tick_after_a_run_now_request_runs_the_job_once_as_manual() -> anyhow::Result<()> {
    let dir = checkout(MARKS_ITS_RUN)?;
    let mut worker = worker(&MANUAL_ONLY, dir.path().to_path_buf(), true);
    worker.restore().await;
    run_now::request_job_run(&MANUAL_ONLY, Utc::now()).map_err(|r| anyhow::anyhow!(r.message))?;
    worker.tick().await;
    assert_eq!(
        std::fs::read_to_string(marker(&dir))?,
        "manual",
        "the requested run ran the job's script and told it who asked"
    );
    std::fs::remove_file(marker(&dir))?;
    let after = control::control(MANUAL_ONLY.name);
    assert_eq!(after.run_requested_at, None);
    assert_eq!(after.running_since, None);
    assert!(worker.record.is_none());
    worker.tick().await;
    assert_eq!(control::control(MANUAL_ONLY.name).running_since, None);
    assert!(!marker(&dir).exists(), "the request ran the job once");
    assert!(worker.schedule.consecutive_failures() == 0);
    Ok(())
}

#[tokio::test]
async fn tick_for_a_turned_off_job_drops_the_request_without_running() -> anyhow::Result<()> {
    let dir = checkout(MARKS_ITS_RUN)?;
    let mut worker = worker(&TURNED_OFF, dir.path().to_path_buf(), true);
    let in_force = crate::mike_state::InForce::default();
    control::install_in_force(&in_force);
    run_now::request_job_run(&TURNED_OFF, Utc::now()).map_err(|r| anyhow::anyhow!(r.message))?;
    in_force.set_shared_for_tests(TURNED_OFF.enabled_key, serde_json::json!(false));
    worker.tick().await;
    assert_eq!(control::control(TURNED_OFF.name).run_requested_at, None);
    assert!(
        !marker(&dir).exists(),
        "a turned-off job's script never runs"
    );
    assert!(!worker.enabled);
    assert!(!control::enabled(&TURNED_OFF));
    Ok(())
}

#[tokio::test]
async fn tick_without_a_scripts_folder_drops_the_request_without_running() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut worker = worker(&NO_SCRIPTS, dir.path().to_path_buf(), true);
    run_now::request_job_run(&NO_SCRIPTS, Utc::now()).map_err(|r| anyhow::anyhow!(r.message))?;
    worker.tick().await;
    let after = control::control(NO_SCRIPTS.name);
    assert!(after.script_dir_missing);
    assert_eq!(after.run_requested_at, None);
    assert_eq!(after.running_since, None);
    Ok(())
}

#[test]
fn first_tick_after_spreads_every_job_across_one_tick() {
    let offsets: Vec<std::time::Duration> = (0..super::JOBS.len())
        .map(super::first_tick_after)
        .collect();
    assert_eq!(offsets.first().copied(), Some(std::time::Duration::ZERO));
    assert!(offsets.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(offsets.iter().all(|offset| *offset < super::TICK));
}

#[test]
fn a_job_starts_on_or_off_as_its_setting_defaults() -> anyhow::Result<()> {
    for job in JOBS.iter() {
        let Some(meta) = crate::settings::SETTINGS_META
            .iter()
            .find(|meta| meta.key == job.enabled_key)
        else {
            continue;
        };
        assert_eq!(
            meta.default,
            serde_json::Value::Bool(job.enabled_by_default),
            "{} starts differently from its setting default",
            job.name
        );
    }
    let kit_reviews = crate::settings::SETTINGS_META
        .iter()
        .find(|meta| meta.key == KIT_REVIEWS.enabled_key)
        .ok_or_else(|| anyhow::anyhow!("kit_reviews.enabled is not a registered setting"))?;
    assert_eq!(kit_reviews.default, serde_json::Value::Bool(false));
    assert!(JOBS.iter().filter(|job| !job.enabled_by_default).count() == 1);
    Ok(())
}

#[test]
fn kit_reviews_runs_once_a_day_between_0215_and_0459_utc() {
    let cadence = &KIT_REVIEWS.cadence;
    assert_eq!(cadence.hours, &[2, 3, 4]);
    assert_eq!(cadence.minute, 15);
    assert_eq!(cadence.period, super::schedule::Period::Day);
    assert_eq!(KIT_REVIEWS.timeout, std::time::Duration::from_secs(7200));
    assert_eq!(
        (KIT_REVIEWS.checkout_only, KIT_REVIEWS.leased),
        (true, false)
    );
    assert_eq!(KIT_REVIEWS.nice, 19);
}
