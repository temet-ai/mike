use crate::llm::text_origin::Captured;
use crate::llm::text_origin::captured::{continues, reply_text};
use crate::store::persistence::PersistHandle;

const PROMPTS_SQL: &str = "SELECT r.human_prompt FROM requests.requests r \
      WHERE r.session_id = (SELECT session_id FROM requests.requests WHERE id = $1) \
        AND r.id < $1 AND r.turn_origin_id IN (1, 6) AND r.claude_code_agent_id IS NULL \
        AND r.human_prompt <> '' \
      ORDER BY r.id DESC";

const SCHEDULED_SQL: &str = "SELECT u.tool_name, u.input->>'prompt' AS prompt FROM tools.uses u \
      WHERE u.session_id = (SELECT session_id FROM requests.requests WHERE id = $1) \
        AND u.request_id < $1 AND u.tool_name IN ('CronCreate', 'ScheduleWakeup') \
        AND u.input ? 'prompt'";

async fn prompts(persist: &PersistHandle, request_id: i64) -> Vec<String> {
    sqlx::query_scalar::<_, String>(PROMPTS_SQL)
        .bind(request_id)
        .fetch_all(persist.pool())
        .await
        .unwrap_or_default()
}

async fn scheduled(persist: &PersistHandle, request_id: i64) -> Vec<(String, String)> {
    sqlx::query_as::<_, (String, String)>(SCHEDULED_SQL)
        .bind(request_id)
        .fetch_all(persist.pool())
        .await
        .unwrap_or_default()
}

async fn continued_reply(persist: &PersistHandle, request_id: i64) -> String {
    let Some(predecessor) = persist
        .conversation_step(request_id)
        .await
        .ok()
        .flatten()
        .and_then(|step| step.predecessor)
    else {
        return String::new();
    };
    persist
        .conversation_step(predecessor)
        .await
        .ok()
        .flatten()
        .and_then(|step| step.reply)
        .map(|reply| reply_text(&reply))
        .unwrap_or_default()
}

pub(super) async fn captured(persist: &PersistHandle, request_id: i64, body: &[u8]) -> Captured {
    if !continues(body) {
        return Captured::default();
    }
    Captured {
        prompts: prompts(persist, request_id).await,
        reply: continued_reply(persist, request_id).await,
        scheduled: scheduled(persist, request_id).await,
    }
}

#[cfg(test)]
#[path = "text_origin_captured_db_tests.rs"]
mod db_tests;
