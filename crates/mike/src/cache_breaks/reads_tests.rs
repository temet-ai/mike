use super::*;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

#[tokio::test]
async fn rows_of_a_session_with_a_cwd_and_project_return_both() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let pool = handle.pool();
    let project = seed_project(pool, "/nonexistent/checkouts/repo").await?;
    let session_id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions(session_uuid, project_id, cwd, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, '/nonexistent/checkouts/repo/crates', now(), now())
         RETURNING id",
    )
    .bind(project)
    .fetch_one(pool)
    .await?;
    let request_id: i64 = sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id)
         SELECT $1, $2, rm.id, '/v1/messages', true, 1, false, rs.id, '{}'::jsonb, '', '',
                rtt.id, rto.id
           FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                requests.turn_origins rto
          WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
            AND rto.code = 'primary'
         RETURNING id",
    )
    .bind(session_id)
    .bind(project)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "INSERT INTO prompt_cache.breaks (
             request_id, session_id, kind, cause, ttl_seconds, gap_seconds, expected_read,
             cache_read, tokens_rewritten, detail, occurred_at)
         VALUES ($1, $2, 'break', 'client', 3600, 10, 100, 0, 100, '{}'::jsonb, now())",
    )
    .bind(request_id)
    .bind(session_id)
    .execute(pool)
    .await?;

    let found = rows(pool, Some(session_id), DateTime::<Utc>::UNIX_EPOCH, 10, 0).await?;

    let [row] = found.as_slice() else {
        anyhow::bail!("expected one break, got {}", found.len());
    };
    assert_eq!(
        row.session_cwd.as_deref(),
        Some("/nonexistent/checkouts/repo/crates")
    );
    assert_eq!(
        row.session_project.as_deref(),
        Some("/nonexistent/checkouts/repo")
    );
    db.cleanup().await
}
