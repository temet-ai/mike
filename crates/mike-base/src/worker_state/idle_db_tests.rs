use std::time::Duration;

use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use super::{Cadence, DueReason, Ran, WorkerSpec, due_window_once, record};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle, seed_machine};

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle, Uuid)> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire_isolated().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(&persist.pool, Uuid::new_v4()).await?;
    persist.set_host_machine(machine);
    Ok((persist, db, machine))
}

#[tokio::test]
async fn empty_window_completion_before_writer_flush_survives_restart() -> anyhow::Result<()> {
    let (persist, db, machine) = connect().await?;
    let spec = WorkerSpec::new(
        "test_idle_window",
        Cadence::WindowOnce {
            tick: Duration::from_secs(2),
        },
    );
    let window = super::record::now_micros();
    let first = record(Some(&persist), spec).await;
    assert_eq!(
        due_window_once(window, first.last_window_start()),
        Some(DueReason::WindowOnce)
    );
    first.started();
    first
        .ran(Ran {
            window_start: Some(window),
            ..Ran::scheduled(true, DueReason::WindowOnce)
        })
        .await;
    let stored = persist.load_worker_row(machine, spec.name).await?;
    assert_eq!(
        stored.as_ref().and_then(|row| row.last_finished_at),
        first.last_finished()
    );
    assert_eq!(
        stored.and_then(|row| row.last_outcome).as_deref(),
        Some("ran_empty")
    );
    drop(first);
    let reopened = record(Some(&persist), spec).await;
    assert_eq!(due_window_once(window, reopened.last_window_start()), None);
    assert_eq!(
        due_window_once(window + TimeDelta::days(1), reopened.last_window_start()),
        Some(DueReason::WindowOnce)
    );
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn empty_long_completion_before_writer_flush_is_not_due_after_restart() -> anyhow::Result<()>
{
    let (persist, db, _) = connect().await?;
    let spec = WorkerSpec::new(
        "test_idle_six_hours",
        Cadence::Every(Duration::from_secs(6 * 3600)),
    )
    .ticks_every(Duration::from_secs(2));
    let first = record(Some(&persist), spec).await;
    first.ran(Ran::scheduled(true, DueReason::FirstEver)).await;
    let finished = first.last_finished();
    drop(first);
    let reopened = record(Some(&persist), spec).await;
    assert_eq!(reopened.last_finished(), finished);
    assert_eq!(reopened.due(Utc::now()).await, None);
    db.cleanup().await?;
    Ok(())
}
