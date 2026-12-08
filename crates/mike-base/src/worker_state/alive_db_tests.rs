use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use super::spec::{Cadence, DueReason, WorkerSpec};
use super::{Ran, record};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::state::workers::WorkerRow;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};

const SHORT: WorkerSpec = WorkerSpec::new(
    "test_alive_short_worker",
    Cadence::Every(Duration::from_secs(300)),
);

const SIX_HOURS: WorkerSpec = WorkerSpec::new(
    "test_alive_six_hour_worker",
    Cadence::Every(Duration::from_secs(6 * 3600)),
);

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle, Uuid)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(&persist.pool, Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    Ok((persist, db, machine))
}

async fn boot(persist: &PersistHandle, machine: Uuid, ago: TimeDelta) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at, started_at)
         VALUES ($1, $2, 'shared', now(), now() - $3::interval) RETURNING id",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .bind(ago)
    .fetch_one(&persist.pool)
    .await?)
}

async fn stored_row(
    persist: &PersistHandle,
    machine: Uuid,
    spec: &WorkerSpec,
    boot_id: i64,
    updated_at: DateTime<Utc>,
    last_finished_at: Option<DateTime<Utc>>,
) -> anyhow::Result<()> {
    let row = WorkerRow {
        boot_id: Some(boot_id),
        last_outcome: Some("waiting".to_owned()),
        last_finished_at,
        updated_at: Some(updated_at),
        ..super::record::blank_row(spec)
    };
    persist.upsert_worker_rows(machine, &[row]).await?;
    Ok(())
}

#[tokio::test]
async fn reopened_record_from_an_earlier_boot_reads_alive_after_its_next_write()
-> anyhow::Result<()> {
    let (persist, _db, machine) = connect().await?;
    let earlier = boot(&persist, machine, TimeDelta::days(2)).await?;
    stored_row(
        &persist,
        machine,
        &SHORT,
        earlier,
        Utc::now() - TimeDelta::days(1),
        None,
    )
    .await?;
    let live = boot(&persist, machine, TimeDelta::minutes(1)).await?;
    crate::mike_state::set_current_boot(live);
    let queue = crate::state_store::queue();
    queue.set_accepting(true);

    let reopened = record(Some(&persist), SHORT).await;
    reopened.waiting();
    let sink = PgStateSink {
        persist: persist.clone(),
        machine,
    };
    crate::state_store::writer::flush_once(queue, &sink, true).await;

    let (boot_id, alive): (Option<i64>, bool) = sqlx::query_as(
        "SELECT boot_id, updated_at > now() - make_interval(secs => 2 * record_interval_secs)
           FROM state.workers WHERE machine_uuid = $1 AND worker = $2",
    )
    .bind(machine)
    .bind(SHORT.name)
    .fetch_one(&persist.pool)
    .await?;
    assert_eq!(boot_id, Some(live));
    assert!(alive, "the write from the live boot moved updated_at");
    Ok(())
}

#[tokio::test]
async fn first_run_at_is_the_start_of_a_run_that_finishes_late() -> anyhow::Result<()> {
    let (persist, _db, machine) = connect().await?;
    let earlier = boot(&persist, machine, TimeDelta::days(1)).await?;
    stored_row(
        &persist,
        machine,
        &SIX_HOURS,
        earlier,
        Utc::now() - TimeDelta::hours(1),
        Some(Utc::now() - TimeDelta::hours(1)),
    )
    .await?;
    let live = boot(&persist, machine, TimeDelta::minutes(12)).await?;
    crate::mike_state::set_current_boot(live);

    let worker = record(Some(&persist), SIX_HOURS).await;
    worker.started();
    let started_at = super::record::now_micros() - TimeDelta::minutes(10);
    worker.held().run_started = Some(started_at);
    worker
        .ran(Ran::scheduled(false, DueReason::Scheduled))
        .await;

    let (first_run_at, repeat, finished_later): (DateTime<Utc>, bool, bool) = sqlx::query_as(
        "SELECT r.first_run_at,
                r.first_run_at < b.started_at + interval '10 minutes'
                  AND r.first_run_at - r.last_finished_before < make_interval(secs => 21600),
                r.first_finished_at > r.first_run_at
           FROM state.worker_boot_runs r JOIN state.boots b ON b.id = r.boot_id
          WHERE r.machine_uuid = $1 AND r.worker = $2 AND r.boot_id = $3",
    )
    .bind(machine)
    .bind(SIX_HOURS.name)
    .bind(live)
    .fetch_one(&persist.pool)
    .await?;
    assert_eq!(first_run_at, started_at);
    assert!(
        repeat,
        "a run started 2 minutes after boot counts as a restart repeat"
    );
    assert!(finished_later);
    Ok(())
}
