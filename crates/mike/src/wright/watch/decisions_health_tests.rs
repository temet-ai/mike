use uuid::Uuid;

use super::fixtures_tests::Db;

async fn decisions(db: &Db, point: &str, ago: &str, n: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records (created_at, point, mode, question_set, question_set_hash,
                                        model_requested, state, questions, request_body, outcome)
         SELECT now() - $2::interval, $1, 'on', 'q', 'h', 'm', '{}'::jsonb, '[]'::jsonb,
                '{}'::jsonb, 'ok'
           FROM generate_series(1, $3)",
    )
    .bind(point)
    .bind(ago)
    .bind(n)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn turn_guard_correction(db: &Db) -> anyhow::Result<()> {
    let session = db.session(Uuid::new_v4(), "1 minute").await?;
    let request = db.request(session, "1 hour", "primary").await?;
    sqlx::query(
        "WITH t AS (
             INSERT INTO memory.operator_turns (session_id, project_id, start_request_id,
                                                end_request_id, outcome_id)
             SELECT $1, $2, $3, $3, tot.id FROM memory.turn_outcomes tot WHERE tot.code = 'unknown'
             RETURNING id)
         INSERT INTO steering.evaluations (steerer_id, session_id, operator_turn_id, status)
         SELECT s.id, $1, t.id, 'resolved_correction'
           FROM t, steering.steerers s WHERE s.name = 'turn-guard'",
    )
    .bind(session)
    .bind(db.project)
    .bind(request)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn fleet(db: &Db, state: &str, started_ago: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO launch.fleets (slug, project_path, state, started_at)
         VALUES ('f', '/p', $1, now() - $2::interval)",
    )
    .bind(state)
    .bind(started_ago)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn silent_points(db: &Db) -> anyhow::Result<Vec<String>> {
    let mut points: Vec<String> = db
        .findings("decisions_health")
        .await?
        .into_iter()
        .map(|f| f.resource)
        .collect();
    points.sort();
    Ok(points)
}

#[tokio::test]
async fn a_fleet_point_is_silent_only_when_a_fleet_ran_in_the_window() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    decisions(&db, "fleet_commit_message", "30 hours", 25).await?;
    decisions(&db, "steerer_pick", "30 hours", 25).await?;
    turn_guard_correction(&db).await?;
    fleet(&db, "done", "3 days").await?;
    sqlx::query("UPDATE launch.fleets SET finished_at = now() - interval '3 days'")
        .execute(db.handle.pool())
        .await?;

    assert_eq!(silent_points(&db).await?, ["steerer_pick"]);

    fleet(&db, "running", "2 hours").await?;
    assert_eq!(
        silent_points(&db).await?,
        ["fleet_commit_message", "steerer_pick"]
    );
    db.cleanup().await
}
