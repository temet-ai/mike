use chrono::{DateTime, Duration, Utc};

use super::super::typed_prompts::Window;
use super::RepairOutcome;
use crate::store::models::{InterceptedRequest, RequestId};
use crate::store::persistence::dispatch_instances_pairing_tests::launched;
use crate::store::persistence::{HeldPolicy, PersistHandle, test_support};
use crate::types::ToolCall;

const MAIN_SYSTEM: &str = "You are Claude Code, Anthropic's official CLI for Claude.\n\
     You are an agent working with the user toward their goals.";
const PROMPT_HEADER: &str = "x-claude-code-prompt-id";
const EARLY_AGENT: &str = "a1111111111111111";
const LATE_AGENT: &str = "a2222222222222222";

struct Session {
    db: test_support::TestDbHandle,
    handle: PersistHandle,
    uuid: String,
    start: DateTime<Utc>,
}

impl Session {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let handle = db.persist().await?;
        Ok(Some(Self {
            db,
            handle,
            uuid: uuid::Uuid::new_v4().to_string(),
            start: Utc::now() - Duration::hours(1),
        }))
    }

    fn window(&self) -> Window {
        (self.start - Duration::hours(1), Utc::now())
    }

    fn request(&self, id: u64, origin: &str, turn_type: &str, prompt: &str) -> InterceptedRequest {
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

    async fn capture(&self, req: InterceptedRequest) -> anyhow::Result<()> {
        self.handle
            .record_request(&req, HeldPolicy::WriteNow)
            .await?;
        Ok(())
    }

    async fn turn_start_of(&self, id: u64) -> anyhow::Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT t.start_request_id FROM requests.requests r
               JOIN memory.operator_turns t ON t.id = r.operator_turn_id WHERE r.id = $1",
        )
        .bind(id as i64)
        .fetch_optional(&self.handle.pool)
        .await?)
    }

    async fn end_of(&self, start: i64) -> anyhow::Result<(i64, i64, Option<i64>)> {
        let (end, closed_at, evidence): (i64, DateTime<Utc>, Option<i64>) = sqlx::query_as(
            "SELECT end_request_id, closed_at, outcome_evidence_request_id
               FROM memory.operator_turns WHERE start_request_id = $1",
        )
        .bind(start)
        .fetch_one(&self.handle.pool)
        .await?;
        Ok((end, (closed_at - self.start).num_seconds(), evidence))
    }

    async fn end_turn(&self, start: i64, second: i64) -> anyhow::Result<()> {
        sqlx::query("UPDATE memory.operator_turns SET closed_at = $2 WHERE start_request_id = $1")
            .bind(start)
            .bind(self.start + Duration::seconds(second))
            .execute(&self.handle.pool)
            .await?;
        Ok(())
    }

    async fn hang_on(&self, request_ids: &[i64], start: i64) -> anyhow::Result<()> {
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

    async fn typed_as(&self, request_ids: &[i64], prompt_id: &str) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE requests.requests r
                SET claude_code_prompt_id = $2, human_prompt = 'only the slow ones',
                    last_user_message = 'only the slow ones', author_kind_id = a.id
               FROM requests.author_kinds a
              WHERE a.code = 'operator' AND r.id = ANY($1)",
        )
        .bind(request_ids)
        .bind(prompt_id)
        .execute(&self.handle.pool)
        .await?;
        Ok(())
    }

    async fn repair(&self) -> anyhow::Result<RepairOutcome> {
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

fn agent_call(tool_id: &str) -> ToolCall {
    ToolCall {
        tool_id: tool_id.to_string(),
        name: "Agent".to_string(),
        input_json: serde_json::json!({"subagent_type": "general-purpose"}).to_string(),
        complete: true,
    }
}

#[tokio::test]
async fn repair_agents_requests_follow_the_prompt_that_started_their_agent() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    let mut first = s.request(903_001, "primary", "user_prompt", "look into the menu");
    first.tool_calls = vec![agent_call("tu-early")];
    s.capture(first).await?;
    let mut started = s.request(903_002, "primary", "tool_loop", "");
    started.tool_results_in_body = vec![launched("tu-early", EARLY_AGENT)];
    s.capture(started).await?;

    let mut typed = s.request(903_003, "subagent", "user_prompt", "and check the footer");
    typed.tool_calls = vec![agent_call("tu-late")];
    s.capture(typed).await?;
    let mut typed_loop = s.request(903_004, "subagent", "tool_loop", "");
    typed_loop.tool_results_in_body = vec![launched("tu-late", LATE_AGENT)];
    s.capture(typed_loop).await?;
    for (id, agent) in [(903_005, EARLY_AGENT), (903_006, LATE_AGENT)] {
        let mut worker = s.request(id, "subagent", "tool_loop", "");
        worker.claude_code_agent_id = Some(agent.to_string());
        s.capture(worker).await?;
    }
    s.capture(s.request(903_007, "primary", "user_prompt", "thanks"))
        .await?;
    assert_eq!(s.turn_start_of(903_003).await?, Some(903_001));

    let outcome = s.repair().await?;
    assert_eq!((outcome.relabelled, outcome.turns_opened), (2, 1));
    let mut starts = Vec::new();
    for id in 903_001..=903_007 {
        starts.push(s.turn_start_of(id).await?);
    }
    assert_eq!(
        starts,
        [
            903_001, 903_001, 903_003, 903_003, 903_001, 903_003, 903_007
        ]
        .map(Some),
        "each agent's request stays with the prompt whose call started that agent"
    );
    let instances: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM agents.instances i JOIN sessions.sessions s ON s.id = i.session_id
          WHERE s.session_uuid = $1::text::uuid",
    )
    .bind(&s.uuid)
    .fetch_one(&s.handle.pool)
    .await?;
    assert_eq!(instances, 2, "only the two real agents are left");
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_prompt_typed_into_a_running_turn_gets_its_own_turn_once() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    for (id, turn_type, prompt) in [
        (903_101, "user_prompt", "run the tests"),
        (903_102, "tool_loop", ""),
        (903_103, "tool_loop", ""),
        (903_104, "tool_loop", ""),
        (903_105, "user_prompt", "good"),
    ] {
        let mut req = s.request(id, "primary", turn_type, prompt);
        let prompt_id = if id == 903_105 { "p-3" } else { "p-1" };
        req.request_headers = vec![(PROMPT_HEADER.into(), prompt_id.into())];
        s.capture(req).await?;
    }
    s.typed_as(&[903_103, 903_104], "p-2").await?;

    let outcome = s.repair().await?;
    assert_eq!(outcome.turns_opened, 1, "one prompt id opens one turn");
    assert_eq!(s.turn_start_of(903_102).await?, Some(903_101));
    assert_eq!(s.turn_start_of(903_103).await?, Some(903_103));
    assert_eq!(s.turn_start_of(903_104).await?, Some(903_103));
    assert_eq!(s.repair().await?, RepairOutcome::default());
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_session_with_an_open_turn_waits_for_a_later_run() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    s.capture(s.request(903_201, "primary", "user_prompt", "start"))
        .await?;
    s.capture(s.request(903_202, "subagent", "user_prompt", "stop doing that"))
        .await?;

    let waiting = s.repair().await?;
    assert_eq!((waiting.relabelled, waiting.turns_opened), (0, 0));
    assert_eq!(waiting.sessions_waiting.len(), 1);

    s.capture(s.request(903_203, "primary", "user_prompt", "next"))
        .await?;
    let done = s.repair().await?;
    assert_eq!((done.relabelled, done.turns_opened), (1, 1));
    assert_eq!(s.turn_start_of(903_202).await?, Some(903_202));
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_prompt_after_an_idle_end_leaves_that_end_and_goes_idle_itself() -> anyhow::Result<()>
{
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    let with_prompt_id = |id, origin, turn_type, prompt, prompt_id: &str| {
        let mut req = s.request(id, origin, turn_type, prompt);
        req.request_headers = vec![(PROMPT_HEADER.into(), prompt_id.into())];
        req
    };
    s.capture(with_prompt_id(
        903_301,
        "primary",
        "user_prompt",
        "start",
        "p-1",
    ))
    .await?;
    s.end_turn(903_301, 302).await?;
    s.capture(with_prompt_id(
        903_310,
        "subagent",
        "user_prompt",
        "and the header",
        "p-9",
    ))
    .await?;
    let mut in_loop = with_prompt_id(903_311, "primary", "tool_loop", "", "p-1");
    in_loop.tool_calls = vec![agent_call("tu-idle")];
    s.capture(in_loop).await?;
    let mut started = with_prompt_id(903_312, "primary", "tool_loop", "", "p-1");
    started.tool_results_in_body = vec![launched("tu-idle", LATE_AGENT)];
    s.capture(started).await?;
    let mut worker = s.request(903_313, "subagent", "tool_loop", "");
    worker.claude_code_agent_id = Some(LATE_AGENT.to_string());
    s.capture(worker).await?;
    s.typed_as(&[903_311, 903_312], "p-2").await?;
    s.capture(with_prompt_id(
        903_950,
        "primary",
        "user_prompt",
        "back again",
        "p-3",
    ))
    .await?;
    sqlx::query(
        "UPDATE requests.requests
            SET created_at = created_at + interval '30 minutes',
                completed_at = completed_at + interval '30 minutes'
          WHERE id = 903950",
    )
    .execute(&s.handle.pool)
    .await?;
    assert_eq!(s.turn_start_of(903_313).await?, None);

    let outcome = s.repair().await?;
    assert_eq!((outcome.turns_opened, outcome.turns_shortened), (2, 1));
    let idle = 313 + 30 * 60;
    assert_eq!(s.end_of(903_301).await?, (903_301, 302, None));
    assert_eq!(s.end_of(903_310).await?, (903_310, 311, Some(903_311)));
    assert_eq!(s.end_of(903_311).await?, (903_312, idle, None));
    assert_eq!(
        s.turn_start_of(903_313).await?,
        Some(903_311),
        "the agent follows the prompt whose call started it, which had no turn"
    );
    s.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn repair_two_runs_at_once_cut_the_turn_that_was_running_once() -> anyhow::Result<()> {
    let Some(s) = Session::new().await? else {
        return Ok(());
    };
    for (id, origin, turn_type, prompt) in [
        (903_401, "primary", "user_prompt", "first"),
        (903_402, "primary", "user_prompt", "second"),
        (903_403, "subagent", "user_prompt", "and the footer"),
        (903_404, "primary", "user_prompt", "third"),
        (903_405, "subagent", "tool_loop", ""),
        (903_406, "primary", "user_prompt", "fourth"),
    ] {
        s.capture(s.request(id, origin, turn_type, prompt)).await?;
    }
    s.hang_on(&[903_403, 903_405], 903_401).await?;
    s.end_turn(903_401, 402).await?;
    s.end_turn(903_402, 404).await?;
    s.end_turn(903_404, 406).await?;
    s.end_turn(903_406, 407).await?;
    let kept = search_row(&s, 903_401, "turn_prompt").await?;
    assign_pattern(&s, kept).await?;
    for (start, kind) in [
        (903_401, "turn_ending"),
        (903_402, "turn_prompt"),
        (903_402, "turn_ending"),
        (903_406, "turn_prompt"),
    ] {
        search_row(&s, start, kind).await?;
    }

    let page = s
        .handle
        .mislabelled_prompts_page(s.window(), (s.window().0, 0), 100)
        .await?;
    let (one, other) = tokio::try_join!(
        s.handle.repair_typed_prompts(&page.prompts),
        s.handle.repair_typed_prompts(&page.prompts),
    )?;
    assert_eq!(one.turns_opened + other.turns_opened, 1);
    assert_eq!(one.relabelled + other.relabelled, 2);
    assert_eq!(s.end_of(903_401).await?, (903_401, 402, Some(903_402)));
    assert_eq!(s.end_of(903_402).await?, (903_402, 403, Some(903_403)));
    assert_eq!(s.end_of(903_403).await?, (903_403, 404, Some(903_404)));
    assert_eq!(s.end_of(903_404).await?, (903_405, 406, Some(903_406)));
    assert_eq!(s.turn_start_of(903_405).await?, Some(903_404));
    let left: Vec<(i64, String)> = sqlx::query_as(
        "SELECT t.start_request_id, i.kind FROM memory.semantic_items i
           JOIN memory.operator_turns t ON t.id = i.operator_turn_id ORDER BY 1",
    )
    .fetch_all(&s.handle.pool)
    .await?;
    assert_eq!(
        left,
        [
            (903_401, "turn_prompt".to_string()),
            (903_406, "turn_prompt".to_string())
        ],
        "a changed turn's search rows go, except a prompt an assigned pattern rests on"
    );
    s.db.cleanup().await?;
    Ok(())
}

async fn search_row(s: &Session, start: i64, kind: &str) -> anyhow::Result<i64> {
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

async fn assign_pattern(s: &Session, correction_item_id: i64) -> anyhow::Result<()> {
    sqlx::query(
        "WITH floor AS (
             INSERT INTO memory.semantic_floors
                    (embedder_key, pair, quantile, floor, n_pairs, p50, p95, p99, p999, sample,
                     builder_version, status)
             VALUES ('repair-test', 'a:b', 0.9, 0.5, 1, 0, 0, 0, 0, '{}', 'test', 'insufficient')
             RETURNING id)
         INSERT INTO memory.pattern_assignments
                (corrected_turn_id, correction_item_id, qualification, qualification_ref, score,
                 similarity, top_anchors, floor_id, tagger_version, embedder_key)
         SELECT i.operator_turn_id, i.id, 'gold', 'eval.labels:1', 1, 1, '[]', floor.id, 'test',
                'repair-test'
           FROM memory.semantic_items i, floor WHERE i.id = $1",
    )
    .bind(correction_item_id)
    .execute(&s.handle.pool)
    .await?;
    Ok(())
}
