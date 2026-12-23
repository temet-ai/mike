use sqlx::PgPool;

pub const NARRATED_ANSWER: &str = "The disk was full.\n\nI freed 4 GB.";
pub const NARRATED_TEXT: &str = "I'll read the log first.\n\nThe disk was full.\n\nI freed 4 GB.";

pub async fn seed_text_blocks(
    pool: &PgPool,
    request_id: i64,
    texts: &[&str],
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO responses.stream_blocks
             (request_id, session_id, seq_ord, content, byte_size, content_sha256, block_type_id)
         SELECT r.id, r.session_id, said.ord - 1, said.text, octet_length(said.text),
                encode(sha256(convert_to(said.text, 'UTF8')), 'hex'), bt.id
           FROM unnest($2::text[]) WITH ORDINALITY AS said(text, ord),
                responses.stream_block_types bt, requests.requests r
          WHERE bt.code = 'text' AND r.id = $1",
    )
    .bind(request_id)
    .bind(texts)
    .execute(pool)
    .await?;
    Ok(())
}

async fn seed_later_request(pool: &PgPool, turn_id: i64, origin: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
             operator_turn_id, created_at, completed_at)
         SELECT r.session_id, r.project_id, r.method_id, r.path, r.is_streaming, r.message_count,
                true, r.status_id, r.params, '', '', r.turn_type_id, o.id, t.id, r.created_at,
                r.completed_at
           FROM memory.operator_turns t
           JOIN requests.requests r ON r.id = t.start_request_id
           JOIN requests.turn_origins o ON o.code = $2
          WHERE t.id = $1
         RETURNING id",
    )
    .bind(turn_id)
    .bind(origin)
    .fetch_one(pool)
    .await?)
}

pub async fn narrate_turn(pool: &PgPool, turn_id: i64) -> anyhow::Result<()> {
    let opening: i64 = sqlx::query_scalar(
        "UPDATE requests.requests r SET operator_turn_id = t.id
           FROM memory.operator_turns t
          WHERE t.id = $1 AND r.id = t.start_request_id
        RETURNING r.id",
    )
    .bind(turn_id)
    .fetch_one(pool)
    .await?;
    seed_text_blocks(pool, opening, &["I'll read the log first."]).await?;
    let answer = seed_later_request(pool, turn_id, "primary").await?;
    seed_text_blocks(pool, answer, &["The disk was full.", "I freed 4 GB."]).await?;
    let side = seed_later_request(pool, turn_id, "monitor_sidecar").await?;
    seed_text_blocks(pool, side, &["All quiet."]).await?;
    sqlx::query("UPDATE memory.operator_turns SET final_assistant_text = $2 WHERE id = $1")
        .bind(turn_id)
        .bind(NARRATED_TEXT)
        .execute(pool)
        .await?;
    Ok(())
}
