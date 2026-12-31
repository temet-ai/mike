use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use super::db_test_support::{machine, shared};
use super::workers::{WorkerFinish, WorkerRow};
use crate::mike_state::failing::WorkerFailing;
use crate::store::persistence::PersistHandle;

fn finish(boot_id: i64, finished_at: DateTime<Utc>, trigger: &str) -> WorkerFinish {
    WorkerFinish {
        worker: "wiring_liveness".to_owned(),
        role: None,
        boot_id: Some(boot_id),
        cadence_kind: "every".to_owned(),
        cadence_secs: Some(21_600),
        record_interval_secs: 21_600,
        lease_timeout_secs: None,
        started_at: None,
        finished_at,
        outcome: "ran".to_owned(),
        due: "scheduled".to_owned(),
        window_start: None,
        trigger: trigger.to_owned(),
        error: None,
        result: None,
        useful_at: None,
        failing: WorkerFailing::default(),
        before_finished: Some(finished_at - TimeDelta::hours(6)),
        before_window: None,
        seeded: true,
    }
}

async fn boot_runs(
    persist: &PersistHandle,
    machine: Uuid,
) -> anyhow::Result<Vec<(i64, DateTime<Utc>, bool)>> {
    Ok(sqlx::query_as(
        "SELECT boot_id, first_run_at, seeded FROM state.worker_boot_runs
          WHERE machine_uuid = $1 ORDER BY boot_id",
    )
    .bind(machine)
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn finish_worker_writes_boot_run_once() -> anyhow::Result<()> {
    let (_db, persist) = shared().await?;
    let machine = machine(&persist).await?;
    let first_at = Utc::now() - TimeDelta::minutes(10);
    let second_at = Utc::now();

    assert!(
        persist
            .finish_worker(machine, &finish(7, first_at, "schedule"))
            .await?
    );
    assert!(
        !persist
            .finish_worker(machine, &finish(7, second_at, "manual"))
            .await?
    );
    assert!(
        persist
            .finish_worker(machine, &finish(8, second_at, "schedule"))
            .await?
    );

    let runs = boot_runs(&persist, machine).await?;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].0, 7);
    assert_eq!(runs[0].1.timestamp_micros(), first_at.timestamp_micros());
    assert!(runs[0].2);

    let stale = WorkerRow {
        worker: "wiring_liveness".to_owned(),
        boot_id: Some(8),
        cadence_kind: "every".to_owned(),
        record_interval_secs: 21_600,
        last_finished_at: Some(first_at),
        last_outcome: Some("started".to_owned()),
        last_due: Some("first_ever".to_owned()),
        last_trigger: Some("stale".to_owned()),
        ..WorkerRow::default()
    };
    persist.upsert_worker_rows(machine, &[stale]).await?;

    let row = persist.load_worker_row(machine, "wiring_liveness").await?;
    let finished = row.as_ref().and_then(|r| r.last_finished_at);
    assert_eq!(
        finished.map(|t| t.timestamp_micros()),
        Some(second_at.timestamp_micros())
    );
    assert_eq!(
        row.as_ref().and_then(|r| r.last_due.clone()),
        Some("scheduled".to_owned())
    );
    assert_eq!(
        row.and_then(|r| r.last_trigger),
        Some("schedule".to_owned())
    );
    Ok(())
}

#[tokio::test]
async fn worker_hours_add_up() -> anyhow::Result<()> {
    let (_db, persist) = shared().await?;
    let machine = machine(&persist).await?;
    let hour =
        DateTime::<Utc>::from_timestamp(1_765_000_800, 0).ok_or_else(|| anyhow::anyhow!("hour"))?;
    let old_hour = hour - TimeDelta::days(40);

    persist
        .add_worker_hours(
            machine,
            &[
                ("judge".to_owned(), hour, 2, 1, 0, 0),
                ("judge".to_owned(), hour, 1, 0, 3, 1),
                ("judge".to_owned(), old_hour, 1, 0, 0, 0),
            ],
        )
        .await?;
    persist
        .add_worker_hours(machine, &[("judge".to_owned(), hour, 4, 2, 1, 0)])
        .await?;

    let counts: (i32, i32, i32, i32) = sqlx::query_as(
        "SELECT runs, empty_runs, skips, failures FROM state.worker_hours
          WHERE machine_uuid = $1 AND worker = 'judge' AND hour = $2",
    )
    .bind(machine)
    .bind(hour)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(counts, (7, 3, 4, 1));

    assert_eq!(
        persist
            .prune_worker_history(machine, hour - TimeDelta::days(30))
            .await?,
        1
    );
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM state.worker_hours WHERE machine_uuid = $1")
            .bind(machine)
            .fetch_one(persist.pool())
            .await?;
    assert_eq!(left, 1);
    Ok(())
}
