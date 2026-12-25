use crate::llm::text_origin::Captured;
use crate::llm::text_origin::captured::{Arrival, captured_before};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_captured_request, seed_project,
};

const PROMPT: &str = "check the nightly run";

async fn continuation_after(persist: &PersistHandle, first: i64) -> anyhow::Result<(i64, Vec<u8>)> {
    let body = serde_json::to_vec(&serde_json::json!({
        "thread": {"type": "continue", "previous_message_id": "msg_first"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": PROMPT}]}]
    }))?;
    let second: i64 = sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count,
             is_tool_loop, status_id, params, last_user_message, human_prompt,
             turn_type_id, turn_origin_id, request_body, created_at, completed_at,
             predecessor_request_id
         )
         SELECT session_id, project_id, method_id, path, is_streaming, message_count,
                is_tool_loop, status_id, params, last_user_message, $3,
                turn_type_id, turn_origin_id, $2, created_at, completed_at, id
           FROM requests.requests WHERE id = $1
         RETURNING id",
    )
    .bind(first)
    .bind(&body)
    .bind(PROMPT)
    .fetch_one(persist.pool())
    .await?;
    Ok((second, body))
}

#[tokio::test]
async fn captured_retried_continuation_not_written_yet_reads_earlier_prompts_once_and_the_scheduler()
-> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/test/replay-captured").await?;
    let session = uuid::Uuid::new_v4().to_string();
    let first = seed_captured_request(persist.pool(), &session, project, "primary", b"{}").await?;
    sqlx::query("UPDATE requests.requests SET human_prompt = $2 WHERE id = $1")
        .bind(first)
        .bind(PROMPT)
        .execute(persist.pool())
        .await?;
    sqlx::query(
        "INSERT INTO tools.uses (wire_tool_use_id, request_id, session_id, ord, tool_name, input)
         SELECT $2, id, session_id, 0, 'ScheduleWakeup', jsonb_build_object('prompt', $3::text)
           FROM requests.requests WHERE id = $1",
    )
    .bind(first)
    .bind(format!("toolu_{session}"))
    .bind(PROMPT)
    .execute(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO responses.responses (request_id, response_status, upstream_message_id, completed_at)
         VALUES ($1, 200, 'msg_first', now())",
    )
    .bind(first)
    .execute(persist.pool())
    .await?;
    let session_db_id =
        sqlx::query_scalar("SELECT session_id FROM requests.requests WHERE id = $1")
            .bind(first)
            .fetch_one(persist.pool())
            .await?;
    let (_, body) = continuation_after(&persist, first).await?;
    let not_written_yet = Arrival {
        session_db_id,
        request_id: i64::MAX,
        text: PROMPT,
        body: &body,
    };

    let captured = captured_before(&persist, &not_written_yet, async { None }).await;
    let latest = persist.latest_prompts(session.parse()?, 4).await?;
    let signals = crate::llm::text_origin::signals_with(&body, PROMPT, &captured);
    let prior = crate::llm::text_origin::prior_with(&body, &captured);

    assert_eq!(captured.prompts, vec![PROMPT.to_owned()]);
    assert_eq!(latest, vec![PROMPT.to_owned()]);
    assert_eq!(signals.sent_before, 1);
    assert_eq!(signals.scheduled_by.as_deref(), Some("ScheduleWakeup"));
    assert_eq!(prior.user_message, PROMPT);

    let (request_id, _) = continuation_after(&persist, first).await?;
    let written = Arrival {
        request_id,
        ..not_written_yet
    };
    assert_eq!(super::captured(&persist, &written).await, captured);
    let full = Arrival {
        body: b"{}",
        ..not_written_yet
    };
    assert_eq!(super::captured(&persist, &full).await, Captured::default());
    db.cleanup().await?;
    Ok(())
}
