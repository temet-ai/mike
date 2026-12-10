use mike::store::test_support::seed_project_once;
use sqlx::PgPool;

pub(super) async fn ensure_session(
    pool: &PgPool,
    session_id: &str,
    project_path: &str,
) -> anyhow::Result<()> {
    let now = chrono::Utc::now();
    let project_id = seed_project_once(pool, project_path).await?;

    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1::text::uuid, $2, $3, $3) ON CONFLICT (session_uuid) DO NOTHING",
    )
    .bind(session_id)
    .bind(project_id)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}
