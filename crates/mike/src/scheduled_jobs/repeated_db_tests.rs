use std::os::unix::fs::PermissionsExt;

use chrono::{DateTime, TimeDelta, Utc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::control::{RunRecord, Trigger};
use super::jobs::{AUDIT, Job, PROMOTE};
use super::runner::RunResult;
use super::{Schedule, Worker, history, spec};
use crate::mike_state::{Fact, Local, cache, evaluate};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::repeated_failures::RepeatedFailure;
use crate::store::persistence::state::workers::WorkerRow;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};

struct Fixture {
    persist: PersistHandle,
    machine: Uuid,
    _db: TestDbHandle,
}

impl Fixture {
    async fn with_jobs(jobs: &[&Job]) -> anyhow::Result<Self> {
        let Some(db) = acquire_ephemeral_db().await? else {
            anyhow::bail!("MIKE_TEST_ADMIN_URL required");
        };
        let persist = PersistHandle::connect(&db.database_url).await?;
        let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
        persist.set_host_machine(machine);
        let fixture = Self {
            persist,
            machine,
            _db: db,
        };
        fixture.runs_jobs(machine, jobs, 0.0).await?;
        Ok(fixture)
    }

    async fn runs_jobs(
        &self,
        machine: Uuid,
        jobs: &[&Job],
        beat_secs_ago: f64,
    ) -> anyhow::Result<()> {
        let names: Vec<String> = jobs.iter().map(|job| spec::name_of(job)).collect();
        sqlx::query(
            "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at,
                                      heartbeat_at, expected_workers)
             VALUES ($1, $2, 'shared', now() - interval '9 days', now() - make_interval(secs => $4), $3)",
        )
        .bind(machine)
        .bind(Uuid::new_v4())
        .bind(&names)
        .bind(beat_secs_ago)
        .execute(self.persist.pool())
        .await?;
        for job in jobs {
            self.worker_row(machine, job, None).await?;
        }
        Ok(())
    }

    async fn worker_row(&self, machine: Uuid, job: &Job, skip: Option<&str>) -> anyhow::Result<()> {
        let row = WorkerRow {
            worker: spec::name_of(job),
            role: job.leased.then(|| job.name.to_owned()),
            cadence_kind: "every".to_owned(),
            cadence_secs: Some(3_600),
            record_interval_secs: 60,
            last_skip: skip.map(str::to_owned),
            ..WorkerRow::default()
        };
        self.persist.upsert_worker_rows(machine, &[row]).await?;
        Ok(())
    }

    async fn ran(
        &self,
        machine: Uuid,
        job: &Job,
        minutes_ago: i64,
        result: RunResult,
        tail: &str,
    ) -> DateTime<Utc> {
        let started_at =
            crate::worker_state::record::now_micros() - TimeDelta::minutes(minutes_ago);
        let record = RunRecord {
            trigger: Trigger::Schedule,
            started_at,
            finished_at: started_at + TimeDelta::seconds(5),
            duration_ms: 5_000,
            result,
            tail: tail.lines().map(str::to_owned).collect(),
        };
        let outcome = history::Outcome {
            machine: Some(machine),
            record: &record,
            consecutive_failures: 0,
            retry_after: None,
        };
        history::save(&self.persist, job, &outcome).await;
        started_at
    }

    async fn alarmed(&self, job: &Job, minutes_ago: i64, tail: &str) -> DateTime<Utc> {
        self.ran(self.machine, job, minutes_ago, RunResult::Alarmed(3), tail)
            .await
    }

    async fn now(&self) -> anyhow::Result<(Vec<RepeatedFailure>, Vec<Fact>)> {
        let state = cache::read(&self.persist, Some(self.machine)).await?;
        let notices = evaluate(&state, &Local::default(), Utc::now())
            .notices
            .into_iter()
            .filter(|fact| fact.id == "job_failing")
            .collect();
        Ok((state.failing.rows, notices))
    }

    fn worker(&self, root: std::path::PathBuf) -> Worker {
        Worker {
            job: &PROMOTE,
            root,
            persist: Some(self.persist.clone()),
            machine: None,
            record: None,
            shutdown: CancellationToken::new(),
            schedule: Schedule::default(),
            enabled: true,
        }
    }
}

#[tokio::test]
async fn repeated_alarms_make_one_notice_until_a_run_ends_well() -> anyhow::Result<()> {
    let fixture = Fixture::with_jobs(&[&PROMOTE]).await?;
    let since = fixture
        .alarmed(&PROMOTE, 240, "edited by hand: /a/memory.md")
        .await;
    fixture
        .alarmed(
            &PROMOTE,
            180,
            "edited by hand: /b/memory.md\nedited by hand: /a/memory.md",
        )
        .await;
    assert!(fixture.now().await?.1.is_empty(), "two are not enough");
    fixture
        .alarmed(&PROMOTE, 120, "edited by hand: /a/memory.md")
        .await;
    for differs in [false, true] {
        if differs {
            fixture
                .ran(
                    fixture.machine,
                    &PROMOTE,
                    60,
                    RunResult::Exited(1),
                    "Error: no scripts folder",
                )
                .await;
        }
        let (rows, notices) = fixture.now().await?;
        assert_eq!((rows.len(), notices.len()), (1, 1), "{rows:?}");
        let pass = &rows[0].passes[0];
        assert_eq!(pass.reasons.len(), 1);
        assert_eq!((pass.reasons[0].times, pass.reasons[0].since), (3, since));
        assert_eq!(pass.differing_latest.len(), usize::from(differs));
        for part in [
            "learning_promote",
            "3 times in a row",
            "edited by hand: /a/memory.md",
            &since.format("%Y-%m-%d %H:%M").to_string(),
        ] {
            assert!(
                notices[0].detail.contains(part),
                "{part}: {}",
                notices[0].detail
            );
        }
        assert_eq!(
            notices[0].href.as_deref(),
            Some(format!("/machines#failing-job-{}-learning_promote", fixture.machine).as_str())
        );
    }
    fixture
        .ran(fixture.machine, &PROMOTE, 1, RunResult::Succeeded, "")
        .await;
    let (rows, notices) = fixture.now().await?;
    assert!(rows.is_empty() && notices.is_empty(), "{rows:?}");
    Ok(())
}

#[tokio::test]
async fn three_unrelated_job_failures_make_no_notice() -> anyhow::Result<()> {
    let fixture = Fixture::with_jobs(&[&PROMOTE]).await?;
    fixture
        .alarmed(&PROMOTE, 240, "edited by hand: /a/memory.md")
        .await;
    fixture
        .ran(fixture.machine, &PROMOTE, 180, RunResult::Signalled, "")
        .await;
    fixture
        .ran(
            fixture.machine,
            &PROMOTE,
            120,
            RunResult::Exited(1),
            "Error: no database",
        )
        .await;
    let (rows, notices) = fixture.now().await?;
    assert!(rows.is_empty() && notices.is_empty(), "{rows:?}");
    Ok(())
}

#[tokio::test]
async fn only_what_fails_now_is_listed() -> anyhow::Result<()> {
    let named = |name: &'static str| Job { name, ..PROMOTE };
    let moved = Job {
        leased: true,
        ..named("moved_to_another_machine")
    };
    let (listed, off, gone) = (
        named("still_fails"),
        named("switched_off"),
        named("no_longer_exists"),
    );
    let (twice, minute, down) = (
        named("failed_twice"),
        named("within_a_minute"),
        named("machine_is_down"),
    );
    let fixture = Fixture::with_jobs(&[&moved, &listed, &off, &twice, &minute]).await?;
    let here = fixture.machine;
    let other = seed_machine(fixture.persist.pool(), Uuid::new_v4()).await?;
    fixture.runs_jobs(other, &[&moved], 0.0).await?;
    let stopped = seed_machine(fixture.persist.pool(), Uuid::new_v4()).await?;
    fixture.runs_jobs(stopped, &[&down], 86_400.0).await?;
    fixture.worker_row(here, &gone, None).await?;
    fixture
        .worker_row(here, &off, Some("disabled_setting"))
        .await?;

    for minutes in [240, 180, 120] {
        for (machine, job) in [
            (here, &moved),
            (here, &listed),
            (here, &off),
            (here, &gone),
            (stopped, &down),
        ] {
            fixture
                .ran(
                    machine,
                    job,
                    minutes,
                    RunResult::Exited(1),
                    "Error: disk is full",
                )
                .await;
        }
    }
    assert_eq!(
        fixture.now().await?.0.len(),
        2,
        "the leased job still fails too"
    );
    fixture
        .ran(other, &moved, 60, RunResult::Succeeded, "")
        .await;
    for minutes in [240, 120] {
        fixture.alarmed(&twice, minutes, "edited").await;
    }
    for _ in 0..10 {
        fixture.alarmed(&minute, 1, "edited").await;
    }
    let (rows, notices) = fixture.now().await?;
    let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["still_fails"]);
    assert_eq!(notices.len(), 1);
    Ok(())
}

#[tokio::test]
async fn runs_from_an_older_build_are_counted_at_start() -> anyhow::Result<()> {
    let fixture = Fixture::with_jobs(&[&PROMOTE, &AUDIT]).await?;
    fixture
        .ran(
            fixture.machine,
            &PROMOTE,
            400,
            RunResult::Alarmed(3),
            "edited",
        )
        .await;
    fixture
        .ran(fixture.machine, &PROMOTE, 360, RunResult::Succeeded, "")
        .await;
    let since = fixture.alarmed(&PROMOTE, 300, "edited").await;
    for minutes in [240, 180, 120] {
        fixture.alarmed(&PROMOTE, minutes, "edited").await;
    }
    sqlx::query("UPDATE jobs.runs SET failing = NULL")
        .execute(fixture.persist.pool())
        .await?;
    assert!(fixture.now().await?.0.is_empty());

    fixture.worker(std::path::PathBuf::new()).restore().await;
    let counted = |rows: &[RepeatedFailure]| {
        let first = &rows[0].passes[0].reasons[0];
        (rows.len(), first.times, first.since)
    };
    assert_eq!(counted(&fixture.now().await?.0), (1, 4, since));

    sqlx::query("UPDATE jobs.runs SET failing = NULL")
        .execute(fixture.persist.pool())
        .await?;
    fixture.alarmed(&PROMOTE, 60, "edited").await;
    assert_eq!(counted(&fixture.now().await?.0), (1, 5, since));
    Ok(())
}

#[tokio::test]
async fn a_failure_after_a_good_run_by_hand_is_the_first_of_a_new_count() -> anyhow::Result<()> {
    let fixture = Fixture::with_jobs(&[&PROMOTE]).await?;
    let checkout = tempfile::tempdir()?;
    let script = checkout.path().join(PROMOTE.script);
    std::fs::create_dir_all(checkout.path().join("scripts"))?;
    std::fs::write(&script, "#!/bin/sh\nexit 1\n")?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;

    let mut worker = fixture.worker(checkout.path().to_path_buf());
    worker.restore().await;
    let now = Utc::now();
    worker.schedule.begin(&PROMOTE.cadence, now);
    worker.schedule.finish(now, false);
    worker.schedule.finish(now, false);
    fixture
        .ran(fixture.machine, &PROMOTE, 5, RunResult::Succeeded, "")
        .await;
    worker.schedule.begin(&PROMOTE.cadence, now);
    worker.execute(Trigger::Schedule, now).await;
    assert_eq!(worker.schedule.consecutive_failures(), 1);
    let recorded: Vec<(String, String)> =
        sqlx::query_as("SELECT trigger, result_kind FROM jobs.runs ORDER BY started_at DESC")
            .fetch_all(fixture.persist.pool())
            .await?;
    let ran = |trigger: &str, kind: &str| (trigger.to_owned(), kind.to_owned());
    assert_eq!(
        recorded,
        [ran("schedule", "exited"), ran("schedule", "succeeded")]
    );
    let again = worker
        .schedule
        .clone()
        .with_failures_of(&Schedule::default());
    let in_this_period = (0..60)
        .map(|minute| now - TimeDelta::minutes(minute))
        .any(|at| {
            again.due(&PROMOTE.cadence, at)
                && at.format("%H").to_string() == now.format("%H").to_string()
        });
    assert!(!in_this_period, "the period it ran in stays used");
    Ok(())
}
