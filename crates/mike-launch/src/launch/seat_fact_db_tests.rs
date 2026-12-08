use std::time::{Duration, Instant};

use uuid::Uuid;

use super::*;
use crate::store::persistence::launch::{NewLaunch, NewRun};
use crate::store::persistence::test_support::acquire_ephemeral_db;

const LOCK_WAIT_LIMIT: Duration = Duration::from_secs(10);

async fn seat_in_a_run(handle: &PersistHandle) -> anyhow::Result<Uuid> {
    let run = format!("seat-fact-{}", Uuid::new_v4());
    handle
        .launch()
        .upsert_run(&NewRun {
            run_id: run.clone(),
            project_path: None,
            backend: "herdr".into(),
            workspace_ref: None,
            tab_ref: None,
        })
        .await?;
    let session = Uuid::new_v4();
    handle
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    let mut new = NewLaunch::new("herdr", "/tmp/seat-fact-test");
    new.run_id = Some(run);
    new.session_uuid = Some(session);
    new.seat = Some("worker-T1".to_owned());
    handle.launch().insert_launch(&new).await?;
    Ok(session)
}

async fn until_a_read_waits_on_launches(handle: &PersistHandle) -> anyhow::Result<()> {
    let started = Instant::now();
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_locks
              WHERE NOT granted AND relation = 'launch.launches'::regclass",
        )
        .fetch_one(handle.pool())
        .await?;
        if waiting > 0 {
            return Ok(());
        }
        anyhow::ensure!(
            started.elapsed() < LOCK_WAIT_LIMIT,
            "the launch-row read never waited on the held lock"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn is_fleet_seat_launch_row_slower_than_the_request_budget_still_finds_the_seat()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let session = seat_in_a_run(&handle).await?;
    let mut lock = handle.pool().begin().await?;
    sqlx::query("LOCK TABLE launch.launches IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await?;
    let reader = handle.clone();
    let read = tokio::spawn(async move { is_fleet_seat(&reader, session).await });
    until_a_read_waits_on_launches(&handle).await?;
    tokio::time::sleep(MISS_READ_BUDGET * 3).await;
    lock.rollback().await?;
    assert!(read.await?);
    handle.pool().close().await;
    db.cleanup().await
}
