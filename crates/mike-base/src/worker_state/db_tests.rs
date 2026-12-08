use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use futures::future::BoxFuture;
use uuid::Uuid;

use super::spec::{Cadence, DueReason, WorkerSpec};
use super::{Ran, record};
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};
use crate::store::persistence::{PersistError, PersistHandle};

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(&persist.pool, Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    Ok((persist, db))
}

const SIX_HOURS: WorkerSpec = WorkerSpec::new(
    "test_six_hour_worker",
    Cadence::Every(Duration::from_secs(6 * 3600)),
);

const SHORT: WorkerSpec = WorkerSpec::new(
    "test_short_worker",
    Cadence::Every(Duration::from_secs(300)),
);

fn seeded_two_hours_ago(
    _: &PersistHandle,
) -> BoxFuture<'_, Result<Option<DateTime<Utc>>, PersistError>> {
    Box::pin(async { Ok(Some(super::record::now_micros() - TimeDelta::hours(2))) })
}

fn seed_must_not_run(
    _: &PersistHandle,
) -> BoxFuture<'_, Result<Option<DateTime<Utc>>, PersistError>> {
    Box::pin(async {
        Err(PersistError::DataInvariant(
            "seed called with a row present".to_owned(),
        ))
    })
}

#[tokio::test]
async fn long_cadence_worker_is_not_due_after_restart() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let first = record(Some(&persist), SIX_HOURS).await;
    assert_eq!(first.due(Utc::now()).await, Some(DueReason::FirstEver));
    first.ran(Ran::scheduled(false, DueReason::FirstEver)).await;
    drop(first);
    let reopened = record(Some(&persist), SIX_HOURS).await;
    assert_eq!(reopened.due(Utc::now()).await, None);
    Ok(())
}

#[tokio::test]
async fn finished_run_survives_restart_before_writer_flush() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let first = record(Some(&persist), SIX_HOURS).await;
    first.ran(Ran::scheduled(false, DueReason::FirstEver)).await;
    let finished = first.last_finished();
    let machine = persist.host_machine().unwrap_or_default();
    let stored = persist.load_worker_row(machine, SIX_HOURS.name).await?;
    assert_eq!(stored.and_then(|row| row.last_finished_at), finished);
    Ok(())
}

#[tokio::test]
async fn worker_record_survives_reopen_and_counts_empty_runs() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let machine = persist.host_machine().unwrap_or_default();
    let queue = crate::state_store::queue();
    queue.set_accepting(true);
    let worker = record(Some(&persist), SHORT).await;
    worker.ran(Ran::scheduled(true, DueReason::Scheduled)).await;
    worker
        .ran(Ran::scheduled(false, DueReason::Scheduled))
        .await;
    super::hours::flush_once(&persist, machine).await;
    assert!(
        !queue.is_empty(),
        "the record queued its row for the writer"
    );
    let sink = crate::store::persistence::state::PgStateSink {
        persist: persist.clone(),
        machine,
    };
    crate::state_store::writer::flush_once(queue, &sink, true).await;
    assert!(queue.is_empty(), "the writer drained the worker row");
    let reopened = record(Some(&persist), SHORT).await;
    assert_eq!(reopened.row().last_outcome.as_deref(), Some("ran"));
    assert_eq!(reopened.last_finished(), worker.last_finished());
    let (runs, empty): (i64, i64) = sqlx::query_as(
        "SELECT sum(runs)::bigint, sum(empty_runs)::bigint FROM state.worker_hours
          WHERE machine_uuid = $1 AND worker = $2",
    )
    .bind(machine)
    .bind(SHORT.name)
    .fetch_one(&persist.pool)
    .await?;
    assert_eq!((runs, empty), (2, 1));
    Ok(())
}

#[tokio::test]
async fn seed_runs_once_when_no_row() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let machine = persist.host_machine().unwrap_or_default();
    let boot_id: i64 = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
         VALUES ($1, $2, 'shared', now()) RETURNING id",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .fetch_one(&persist.pool)
    .await?;
    crate::mike_state::set_current_boot(boot_id);
    let seeded = record(Some(&persist), SIX_HOURS.seed(seeded_two_hours_ago)).await;
    assert!(seeded.last_finished().is_some());
    assert_eq!(seeded.due(Utc::now()).await, None);
    seeded
        .ran(Ran::scheduled(false, DueReason::Scheduled))
        .await;
    let finished = seeded.last_finished();
    let flagged: Option<bool> = sqlx::query_scalar(
        "SELECT seeded FROM state.worker_boot_runs
          WHERE worker = $1 AND machine_uuid = $2 AND boot_id = $3",
    )
    .bind(SIX_HOURS.name)
    .bind(machine)
    .bind(boot_id)
    .fetch_optional(&persist.pool)
    .await?;
    assert_eq!(flagged, Some(true), "the boot's first run is marked seeded");
    drop(seeded);
    let again = record(Some(&persist), SIX_HOURS.seed(seed_must_not_run)).await;
    assert_eq!(again.last_finished(), finished);
    Ok(())
}
