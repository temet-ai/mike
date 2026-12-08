use std::time::{Duration, Instant};

use uuid::Uuid;

use super::*;
use crate::store::persistence::launch::{NewLaunch, NewRun};
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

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


#[tokio::test]
async fn seat_fact_reads_session_row() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let handle = db.persist().await?;
    let pool = handle.pool();
    let project = seed_project(pool, "/srv/seat-fact-row").await?;
    let fork = Uuid::new_v4();
    let coordinator = Uuid::new_v4();
    let unswept = Uuid::new_v4();
    let roleless = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, first_seen, last_seen, kind, kind_rule, seat_role)
         SELECT u, $2, now(), now(), k, r, sr
           FROM unnest($1::uuid[], $3::text[], $4::text[], $5::text[]) AS s(u, k, r, sr)",
    )
    .bind(vec![fork, coordinator, unswept, roleless])
    .bind(project)
    .bind(vec![
        Some("fleet_seat"),
        Some("interactive"),
        None,
        Some("template"),
    ])
    .bind(vec![
        Some("launch_seat"),
        Some("launch_plain"),
        None,
        Some("launch_seat"),
    ])
    .bind(vec![Some("fork"), Some("plain"), None, None])
    .execute(pool)
    .await?;
    let run = format!("run-{}", coordinator.simple());
    sqlx::query("INSERT INTO launch.runs (run_id, backend) VALUES ($1, 'herdr')")
        .bind(&run)
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO launch.launches (session_uuid, backend, folder, seat, run_id)
         SELECT u, 'herdr', '/srv/seat-fact-row', seat, run
           FROM unnest($1::uuid[], $2::text[], $3::text[]) AS l(u, seat, run)",
    )
    .bind(vec![coordinator, unswept, roleless])
    .bind(vec![
        "coordinator",
        "template-db-dev",
        "template-rust-developer",
    ])
    .bind(vec![Some(run.clone()), None, None])
    .execute(pool)
    .await?;

    assert_eq!(
        seat_fact(&handle, fork).await,
        SeatFact {
            fleet_seat: true,
            role: SeatRole::Fork
        },
        "a fleet seat with no launch row is read from its session row"
    );
    assert_eq!(
        seat_fact(&handle, coordinator).await,
        SeatFact {
            fleet_seat: true,
            role: SeatRole::Plain
        },
        "a coordinator launched in a run stays in its fleet"
    );
    assert_eq!(
        seat_fact(&handle, unswept).await,
        SeatFact {
            fleet_seat: false,
            role: SeatRole::Template
        },
        "a session with no kind yet falls back to its launch row"
    );
    assert_eq!(
        seat_fact(&handle, roleless).await,
        SeatFact {
            fleet_seat: false,
            role: SeatRole::Template
        },
        "a kind without a seat role takes its role from the launch row"
    );
    db.cleanup().await
}
