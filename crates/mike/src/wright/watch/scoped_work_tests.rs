use sqlx::PgPool;
use uuid::Uuid;

use super::fixtures_tests::Db;
use crate::store::persistence::test_support::{seed_machine, seed_project};

pub(crate) async fn delivery_due_an_hour_ago(pool: &PgPool) -> anyhow::Result<(Uuid, i64)> {
    let machine = seed_machine(pool, Uuid::new_v4()).await?;
    let boot: i64 = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at)
         VALUES ($1, $2, 'shared', now() - interval '2 hours', now()) RETURNING id",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .fetch_one(pool)
    .await?;
    let project = seed_project(pool, &format!("/srv/scoped-work-{}", machine.simple())).await?;
    sqlx::query(
        "WITH hosted AS (
             INSERT INTO sessions.sessions
                    (session_uuid, project_id, first_seen, last_seen, machine_uuid)
             VALUES ($1, $2, now(), now(), $3) RETURNING id)
         SELECT state.queue_session_input(id, 'steering_delivery', 'request', 1, NULL, NULL,
                                          now() - interval '1 hour')
           FROM hosted",
    )
    .bind(Uuid::new_v4())
    .bind(project)
    .bind(machine)
    .execute(pool)
    .await?;
    Ok((machine, boot))
}

#[tokio::test]
async fn scoped_work_stuck_finds_old_ready_work_and_ignores_an_actor_that_is_off()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let pool = db.handle.pool();
    let (machine, boot) = delivery_due_an_hour_ago(pool).await?;
    let stuck = async || -> anyhow::Result<Option<serde_json::Value>> {
        let findings = db.findings("scoped_work_stuck").await?;
        Ok(findings
            .into_iter()
            .find(|finding| finding.resource == "steering_delivery")
            .map(|finding| finding.evidence))
    };
    let evidence = stuck()
        .await?
        .ok_or_else(|| anyhow::anyhow!("old ready work was not reported"))?;
    assert_eq!(evidence["problems"], serde_json::json!(["ready_not_taken"]));
    assert_eq!(evidence["ready"], 1);

    sqlx::query(
        "INSERT INTO state.workers
                (machine_uuid, worker, boot_id, cadence_kind, record_interval_secs, last_skip)
         VALUES ($1, 'session_job:steering_delivery', $2, 'event', 60, 'toggle_off')",
    )
    .bind(machine)
    .bind(boot)
    .execute(pool)
    .await?;
    assert_eq!(stuck().await?, None);
    db.cleanup().await
}
