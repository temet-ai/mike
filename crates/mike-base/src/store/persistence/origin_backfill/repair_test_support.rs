use chrono::{DateTime, Duration, SubsecRound, Utc};

use super::super::typed_prompts::Window;
use super::RepairOutcome;
use crate::store::models::{InterceptedRequest, RequestId};
use crate::store::persistence::{HeldPolicy, PersistHandle, test_support};
use crate::types::ToolCall;

const MAIN_SYSTEM: &str = "You are Claude Code, Anthropic's official CLI for Claude.\n\
     You are an agent working with the user toward their goals.";
pub(super) const PROMPT_HEADER: &str = "x-claude-code-prompt-id";
pub(super) const EARLY_AGENT: &str = "a1111111111111111";
pub(super) const LATE_AGENT: &str = "a2222222222222222";

pub(super) struct Session {
    pub(super) db: test_support::TestDbHandle,
    pub(super) handle: PersistHandle,
    pub(super) uuid: String,
    pub(super) start: DateTime<Utc>,
}

impl Session {
    pub(super) async fn new() -> anyhow::Result<Option<Self>> {
        Self::begun(Duration::hours(1)).await
    }

    pub(super) async fn begun(ago: Duration) -> anyhow::Result<Option<Self>> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let handle = db.persist().await?;
        Ok(Some(Self {
            db,
            handle,
            uuid: uuid::Uuid::new_v4().to_string(),
            start: (Utc::now() - ago).trunc_subsecs(0),
        }))
    }

    pub(super) fn window(&self) -> Window {
        (self.start - Duration::hours(1), Utc::now())
    }

    pub(super) fn request(
        &self,
        id: u64,
        origin: &str,
        turn_type: &str,
        prompt: &str,
    ) -> InterceptedRequest {
        let at = self.start + Duration::seconds(id as i64 % 1000);
        let mut req = crate::store::tests::make_test_request_with_timestamp(
            Some(RequestId::from_raw(id)),
            &self.uuid,
            at,
        );
        let body = serde_json::json!({
            "max_tokens": 32000,
            "system": [{"type": "text", "text": MAIN_SYSTEM}],
            "messages": [{"role": "user", "content": format!("{id}: {prompt}")}],
        });
        req.request_body = Some(body.to_string().into());
        req.turn_origin = origin.into();
        req.turn_type = turn_type.into();
        req.is_tool_loop = turn_type == "tool_loop";
        req.human_prompt = prompt.into();
        req.last_user_message = prompt.into();
        req.completed_at = Some(at);
        req
    }

    pub(super) async fn capture(&self, req: InterceptedRequest) -> anyhow::Result<()> {
        self.handle
            .record_request(&req, HeldPolicy::WriteNow)
            .await?;
        sqlx::query(
            "UPDATE memory.operator_turns t
                SET created_at = s.created_at, closed_at = coalesce(e.created_at, t.closed_at)
               FROM requests.requests s, memory.operator_turns own
               LEFT JOIN requests.requests e ON e.id = own.outcome_evidence_request_id
              WHERE own.id = t.id AND s.id = t.start_request_id",
        )
        .execute(&self.handle.pool)
        .await?;
        Ok(())
    }

    pub(super) async fn turn_start_of(&self, id: u64) -> anyhow::Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT t.start_request_id FROM requests.requests r
               JOIN memory.operator_turns t ON t.id = r.operator_turn_id WHERE r.id = $1",
        )
        .bind(id as i64)
        .fetch_optional(&self.handle.pool)
        .await?)
    }

    pub(super) async fn end_of(&self, start: i64) -> anyhow::Result<(i64, i64, Option<i64>)> {
        let (end, closed_at, evidence): (i64, DateTime<Utc>, Option<i64>) = sqlx::query_as(
            "SELECT end_request_id, closed_at, outcome_evidence_request_id
               FROM memory.operator_turns WHERE start_request_id = $1",
        )
        .bind(start)
        .fetch_one(&self.handle.pool)
        .await?;
        Ok((end, (closed_at - self.start).num_seconds(), evidence))
    }

    pub(super) async fn end_turn(&self, start: i64, second: i64) -> anyhow::Result<()> {
        sqlx::query("UPDATE memory.operator_turns SET closed_at = $2 WHERE start_request_id = $1")
            .bind(start)
            .bind(self.start + Duration::seconds(second))
            .execute(&self.handle.pool)
            .await?;
        Ok(())
    }

    pub(super) async fn hang_on(&self, request_ids: &[i64], start: i64) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE requests.requests r SET operator_turn_id = t.id
               FROM memory.operator_turns t
              WHERE t.start_request_id = $2 AND r.id = ANY($1)",
        )
        .bind(request_ids)
        .bind(start)
        .execute(&self.handle.pool)
        .await?;
        Ok(())
    }

    pub(super) fn request_of(
        &self,
        prompt_id: &str,
        id: u64,
        origin: &str,
        prompt: &str,
    ) -> InterceptedRequest {
        let turn_type = if prompt.is_empty() {
            "tool_loop"
        } else {
            "user_prompt"
        };
        let mut req = self.request(id, origin, turn_type, prompt);
        req.request_headers = vec![(PROMPT_HEADER.into(), prompt_id.into())];
        req
    }

    pub(super) async fn typed_as(
        &self,
        request_ids: &[i64],
        prompt_id: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE requests.requests r
                SET request_headers = jsonb_build_array(jsonb_build_array($3::text, $2::text)),
                    human_prompt = 'only the slow ones',
                    last_user_message = 'only the slow ones', author_kind_id = a.id
               FROM requests.author_kinds a
              WHERE a.code = 'operator' AND r.id = ANY($1)",
        )
        .bind(request_ids)
        .bind(prompt_id)
        .bind(PROMPT_HEADER)
        .execute(&self.handle.pool)
        .await?;
        Ok(())
    }

    pub(super) async fn repair(&self) -> anyhow::Result<RepairOutcome> {
        let page = self
            .handle
            .mislabelled_prompts_page(self.window(), (self.window().0, 0), 100)
            .await?;
        let mut outcome = self.handle.repair_typed_prompts(&page.prompts).await?;
        let in_loops = self.handle.prompts_typed_in_loops(self.window()).await?;
        outcome.absorb(self.handle.repair_typed_prompts(&in_loops).await?);
        Ok(outcome)
    }
}

pub(super) fn agent_call(tool_id: &str) -> ToolCall {
    ToolCall {
        tool_id: tool_id.to_string(),
        name: "Agent".to_string(),
        input_json: serde_json::json!({"subagent_type": "general-purpose"}).to_string(),
        complete: true,
    }
}

pub(super) async fn search_row(s: &Session, start: i64, kind: &str) -> anyhow::Result<i64> {
    sqlx::query(
        "INSERT INTO memory.semantic_embedders
                (embedder_key, model, dim, chunk_max_chars, prefix_version, urls_seen,
                 canary_version, canary_vectors, status)
         SELECT 'repair-test', 'test-model', 768, 1024, 'doc-prefix-v1', '{}', 'v1', '{}', 'retired'
          WHERE NOT EXISTS (
                SELECT 1 FROM memory.semantic_embedders WHERE embedder_key = 'repair-test')",
    )
    .execute(&s.handle.pool)
    .await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.semantic_items
                (kind, session_id, operator_turn_id, project_id, source_ref, text, text_chars,
                 embedding, embedder_key, vector_source, builder_version, effective_at)
         SELECT $2, t.session_id, t.id, t.project_id, 'memory.operator_turns:' || t.id, 'a', 1,
                array_fill(1::real, ARRAY[768])::vector, 'repair-test', 'embedded', 'test',
                t.created_at
           FROM memory.operator_turns t WHERE t.start_request_id = $1
         RETURNING id",
    )
    .bind(start)
    .bind(kind)
    .fetch_one(&s.handle.pool)
    .await?)
}
