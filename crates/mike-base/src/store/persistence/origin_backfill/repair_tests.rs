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
    sqlx::query(
        "UPDATE requests.requests r
            SET claude_code_prompt_id = 'p-2', human_prompt = 'only the slow ones',
                last_user_message = 'only the slow ones', author_kind_id = a.id
           FROM requests.author_kinds a
          WHERE a.code = 'operator' AND r.id = ANY($1)",
    )
    .bind(vec![903_103_i64, 903_104])
    .execute(&s.handle.pool)
    .await?;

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
