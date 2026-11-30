use serde_json::Value;
use uuid::Uuid;

use super::fixtures_tests::Db;
use crate::settings::meta_decisions::FLEET_POINTS;

const CHECK: &str = "decisions_health";

async fn decisions(db: &Db, point: &str, ago: &str, count: i32) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records
             (created_at, point, mode, question_set, question_set_hash, model_requested,
              state, questions, request_body, outcome)
         SELECT now() - $2::interval, $1, 'on', 'test_v1', 'h', 'm',
                '{}'::jsonb, '{}'::jsonb, '{}'::jsonb, 'ok'
           FROM generate_series(1, $3)",
    )
    .bind(point)
    .bind(ago)
    .bind(count)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn turn_guard_corrected_in_the_window(db: &Db) -> anyhow::Result<()> {
    let session = db.session(Uuid::new_v4(), "1 minute").await?;
    let request = db.request(session, "2 hours", "primary").await?;
    let added = sqlx::query(
        "WITH turn AS (
             INSERT INTO memory.operator_turns (session_id, project_id, start_request_id, end_request_id)
             VALUES ($1, $2, $3, $3)
             RETURNING id
         )
         INSERT INTO steering.evaluations (steerer_id, session_id, operator_turn_id, status, dispatched_at)
         SELECT s.id, $1, turn.id, 'resolved_correction', now() - interval '2 hours'
           FROM steering.steerers s CROSS JOIN turn
          WHERE s.name = 'turn-guard'",
    )
    .bind(session)
    .bind(db.project)
    .bind(request)
    .execute(db.handle.pool())
    .await?;
    anyhow::ensure!(
        added.rows_affected() == 1,
        "the seed must hold the turn-guard steerer"
    );
    Ok(())
}

async fn fleet_at_work(db: &Db) -> anyhow::Result<()> {
    let run_id = format!("run-{}", Uuid::new_v4());
    sqlx::query("INSERT INTO launch.runs (run_id, backend) VALUES ($1, 'none')")
        .bind(&run_id)
        .execute(db.handle.pool())
        .await?;
    sqlx::query(
        "INSERT INTO launch.fleets (slug, project_path, state, run_id, started_at)
         VALUES ('decisions-health', '/wright/project', 'running', $1, now() - interval '3 hours')",
    )
    .bind(&run_id)
    .execute(db.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO launch.fleet_events (run_id, kind, occurred_at)
         VALUES ($1, 'commit_landed', now() - interval '2 hours')",
    )
    .bind(&run_id)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_fleet_point_is_silent_only_while_fleets_work() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    decisions(&db, "fleet_commit_message", "30 hours", 25).await?;
    decisions(&db, "turn_judge", "30 hours", 25).await?;
    turn_guard_corrected_in_the_window(&db).await?;
    assert_eq!(db.findings(CHECK).await?, Vec::new());

    fleet_at_work(&db).await?;
    let findings = db.findings(CHECK).await?;
    let resources: Vec<&str> = findings.iter().map(|f| f.resource.as_str()).collect();
    assert_eq!(resources, ["fleet_commit_message"]);
    assert_eq!(findings[0].evidence["calls"], 0);
    assert_eq!(findings[0].evidence["fleet_events"], 1);
    assert_eq!(findings[0].evidence["fleets"], 1);
    db.cleanup().await
}

#[tokio::test]
async fn the_silence_branch_judges_every_fleet_point() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let params: Value = sqlx::query_scalar("SELECT params FROM wright.checks WHERE name = $1")
        .bind(CHECK)
        .fetch_one(db.handle.pool())
        .await?;
    let listed: Vec<&str> = params["fleet_points"]
        .as_array()
        .map(|points| points.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let missing: Vec<&str> = FLEET_POINTS
        .iter()
        .map(|p| p.point)
        .filter(|point| !listed.contains(point))
        .collect();
    assert_eq!(
        missing,
        Vec::<&str>::new(),
        "add them to params.fleet_points"
    );
    db.cleanup().await
}
