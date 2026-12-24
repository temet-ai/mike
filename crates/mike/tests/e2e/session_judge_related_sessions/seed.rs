use chrono::Utc;
use sqlx::PgPool;

use mike::store::persistence::operator_turns::vector_to_text_literal;
pub(super) use mike::store::test_support::seed_project;

pub(super) async fn seed_session(
    pool: &PgPool,
    project_id: i64,
    title: Option<&str>,
    last_seen: chrono::DateTime<Utc>,
) -> anyhow::Result<(i64, uuid::Uuid)> {
    let session_uuid = uuid::Uuid::new_v4();
    let now = Utc::now();
    let pk: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, title, first_seen, last_seen)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id",
    )
    .bind(session_uuid)
    .bind(project_id)
    .bind(title)
    .bind(now)
    .bind(last_seen)
    .fetch_one(pool)
    .await?;
    Ok((pk, session_uuid))
}

pub(super) async fn seed_closed_turn(
    pool: &PgPool,
    session_pk: i64,
    project_id: i64,
    user_prompt: &str,
    final_assistant_text: &str,
) -> anyhow::Result<i64> {
    let now = Utc::now();
    let request_id: i64 = sqlx::query_scalar(
        "INSERT INTO requests.requests (
            session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
            status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
            created_at
         ) VALUES (
            $1, $2,
            (SELECT id FROM requests.methods WHERE code = 'POST'),
            '/v1/messages', false, 1, false,
            (SELECT id FROM requests.statuses WHERE code = 'complete'),
            '{}'::jsonb, $3, $3,
            (SELECT id FROM requests.turn_types WHERE code = 'user_prompt'),
            (SELECT id FROM requests.turn_origins WHERE code = 'primary'),
            $4
         ) RETURNING id",
    )
    .bind(session_pk)
    .bind(project_id)
    .bind(user_prompt)
    .bind(now)
    .fetch_one(pool)
    .await?;

    let turn_id = sqlx::query_scalar(
        "INSERT INTO memory.operator_turns
            (session_id, project_id, start_request_id, end_request_id, closed_at,
             user_prompt, final_assistant_text)
         VALUES ($1, $2, $3, $3, $4, $5, $6)
         RETURNING id",
    )
    .bind(session_pk)
    .bind(project_id)
    .bind(request_id)
    .bind(now)
    .bind(user_prompt)
    .bind(final_assistant_text)
    .fetch_one(pool)
    .await?;
    Ok(turn_id)
}

pub(super) async fn seed_chunk(pool: &PgPool, turn_id: i64, angle_deg: f32) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.operator_turn_chunks
            (turn_id, chunk_idx, chunk_role_id, chunk_text, chunk_embedding, embedding_model)
         SELECT $1, 0, r.id, 'mailbox work', $2::text::vector, 'test-model'
           FROM memory.chunk_roles r WHERE r.code = 'prompt'",
    )
    .bind(turn_id)
    .bind(vector_to_text_literal(&planar_unit(angle_deg)))
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn leave_to_the_machine(pool: &PgPool, turn_id: i64) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.operator_turns SET opened_by = 'machine' WHERE id = $1")
        .bind(turn_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub(super) fn planar_unit(angle_deg: f32) -> Vec<f32> {
    let mut v = vec![0.0_f32; 768];
    let rad = angle_deg.to_radians();
    v[0] = rad.cos();
    v[1] = rad.sin();
    v
}

pub(super) async fn count_lessons(pool: &PgPool) -> anyhow::Result<i64> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memory.lessons")
        .fetch_one(pool)
        .await?;
    Ok(count)
}
