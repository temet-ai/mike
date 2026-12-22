use sqlx::PgPool;
use uuid::Uuid;

use crate::store::persistence::test_support::{seed_machine, seed_project};

pub async fn delivery_due_an_hour_ago(pool: &PgPool) -> anyhow::Result<(Uuid, i64)> {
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
