use sqlx::PgPool;
use uuid::Uuid;

use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

async fn seat_session(pool: &PgPool, project: i64, ended: bool) -> anyhow::Result<Uuid> {
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, first_seen, last_seen, kind, kind_rule, ended_at, ended_reason)
         VALUES ($1, $2, now() - interval '4 hours', now() - interval '3 hours', 'fleet_seat',
                 'launch_seat',
                 CASE WHEN $3 THEN now() - interval '2 hours' END,
                 CASE WHEN $3 THEN 'released' END)",
    )
    .bind(session)
    .bind(project)
    .bind(ended)
    .execute(pool)
    .await?;
    Ok(session)
}

async fn launch(pool: &PgPool, session: Uuid, run: &str, brief: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO launch.launches
            (session_uuid, backend, folder, run_id, seat, brief_text, result, opened_at)
         VALUES ($1, 'herdr', '/work', $2, 'worker-' || $1::text, $3, 'success', now())",
    )
    .bind(session)
    .bind(run)
    .bind(brief)
    .execute(pool)
    .await?;
    Ok(())
}

async fn texts(pool: &PgPool, session: Uuid) -> anyhow::Result<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT text FROM memory.seat_memory_items WHERE session_uuid = $1")
            .bind(session)
            .fetch_all(pool)
            .await?,
    )
}

#[tokio::test]
async fn seat_memory_skips_ended_seat() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let handle = db.persist().await?;
    let pool = handle.pool();
    let project = seed_project(pool, "/srv/seat-memory-ended").await?;
    let run: String = sqlx::query_scalar(
        "INSERT INTO launch.runs (run_id, backend)
         VALUES ('seat-skip-' || gen_random_uuid()::text, 'herdr') RETURNING run_id",
    )
    .fetch_one(pool)
    .await?;
    let ended = seat_session(pool, project, true).await?;
    let live = seat_session(pool, project, false).await?;
    launch(pool, ended, &run, "BRIEF-ENDED").await?;
    launch(pool, live, &run, "BRIEF-LIVE").await?;
    sqlx::query(
        "INSERT INTO launch.fleet_events (run_id, task, session_uuid, kind, payload)
         VALUES ($1, 'T1', $2, 'report_filed', '{}'::jsonb)",
    )
    .bind(&run)
    .bind(live)
    .execute(pool)
    .await?;

    let swept = handle.launch().refresh_seat_memory_items(None).await?;
    assert_eq!(texts(pool, ended).await?, vec!["BRIEF-ENDED"]);
    sqlx::query("UPDATE memory.seat_memory_items SET text = 'STALE' WHERE session_uuid = ANY($1)")
        .bind(vec![ended, live])
        .execute(pool)
        .await?;

    launch(pool, live, &run, "BRIEF-LIVE-AGAIN").await?;
    handle
        .launch()
        .refresh_seat_memory_items(Some(swept.marks))
        .await?;

    assert_eq!(texts(pool, ended).await?, vec!["STALE"]);
    assert!(!texts(pool, live).await?.iter().any(|text| text == "STALE"));
    db.cleanup().await
}
