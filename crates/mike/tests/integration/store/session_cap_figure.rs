use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use sqlx::PgPool;

use crate::test_db::TestDb;

async fn session(pool: &PgPool) -> anyhow::Result<i64> {
    let uuid = uuid::Uuid::new_v4();
    let path = format!("/srv/cap-figure-{}", uuid.simple());
    let project = mike::store::persistence::test_support::seed_project(pool, &path).await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(pool)
    .await?)
}

async fn call(
    pool: &PgPool,
    session_id: i64,
    actor: &str,
    at: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.calls (created_at, role, model, outcome, session_id, actor)
         VALUES ($1, 'judge_worker', 'test/model', 'ok', $2, $3)",
    )
    .bind(at)
    .bind(session_id)
    .bind(actor)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn cap_figure_counts_a_rolling_day_like_admission() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    let pool = persist.pool();
    let session_id = session(pool).await?;
    let midnight = Utc
        .with_ymd_and_hms(2026, 12, 10, 0, 0, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("no such time"))?;
    let before = midnight - TimeDelta::hours(1);
    let after = midnight + TimeDelta::hours(1);
    for minute in 0..3 {
        call(
            pool,
            session_id,
            "turn_judge",
            before + TimeDelta::minutes(minute),
        )
        .await?;
        call(
            pool,
            session_id,
            "turn_judge",
            after + TimeDelta::minutes(minute),
        )
        .await?;
    }
    let last = after + TimeDelta::minutes(2);
    call(pool, session_id, "turn_judge", last - TimeDelta::hours(25)).await?;
    call(pool, session_id, "rejudge", after).await?;

    let figure: i64 = sqlx::query_scalar(
        "SELECT value FROM state.session_actor_figures($1, $2)
          WHERE measure = 'max_calls_one_session_24h'",
    )
    .bind(midnight)
    .bind(midnight + TimeDelta::days(1))
    .fetch_one(pool)
    .await?;
    let admitted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM llm.call_attempts
          WHERE session_id = $1 AND created_at > $2::timestamptz - interval '24 hours'
            AND created_at <= $2 AND actor IS DISTINCT FROM 'rejudge'",
    )
    .bind(session_id)
    .bind(last)
    .fetch_one(pool)
    .await?;
    assert_eq!((figure, admitted), (6, 6));
    db.cleanup().await?;
    Ok(())
}
