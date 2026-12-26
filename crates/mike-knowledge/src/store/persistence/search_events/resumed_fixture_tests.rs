use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixture_tests::{Fixture, SEARCH_TOOL};
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;

pub const ANSWER: &str = "lesson:tides";

pub struct Seen {
    pub uuid: Uuid,
    pub id: i64,
}

pub struct Process {
    pub fixture: Fixture,
    pub startup: Seen,
    now: DateTime<Utc>,
}

impl Process {
    pub async fn started() -> anyhow::Result<Self> {
        let fixture = Fixture::boot(1).await?;
        let mut process = Self {
            startup: Seen {
                uuid: fixture.session,
                id: 0,
            },
            fixture,
            now: Utc::now(),
        };
        process.startup = process.session().await?;
        Ok(process)
    }

    pub fn ago(&self, secs: i64) -> DateTime<Utc> {
        self.now - Duration::seconds(secs)
    }

    pub async fn session(&self) -> anyhow::Result<Seen> {
        let uuid = Uuid::new_v4();
        let id = sqlx::query_scalar(
            "INSERT INTO sessions.sessions (session_uuid, project_id, launcher, first_seen, last_seen)
             SELECT $1, project_id, 'person', now(), now() FROM sessions.sessions
              WHERE session_uuid = $2
             RETURNING id",
        )
        .bind(uuid)
        .bind(self.fixture.session)
        .fetch_one(self.fixture.handle.pool())
        .await?;
        Ok(Seen { uuid, id })
    }

    pub async fn started_by_ask(&self, session: &Seen) -> anyhow::Result<()> {
        self.set(
            session.id,
            "UPDATE sessions.sessions SET launcher = 'ask_kit' WHERE id = $1",
        )
        .await
    }

    pub async fn runs_in_codex(&self, session: &Seen) -> anyhow::Result<()> {
        self.set(
            session.id,
            "UPDATE sessions.sessions SET kind = 'codex' WHERE id = $1",
        )
        .await
    }

    pub async fn ended_just_now(&self, request: i64) -> anyhow::Result<()> {
        self.set(
            request,
            "UPDATE requests.requests SET completed_at = now() WHERE id = $1",
        )
        .await
    }

    pub async fn made_on_the_side(&self, request: i64) -> anyhow::Result<()> {
        self.set(
            request,
            "UPDATE requests.requests r SET turn_origin_id = o.id FROM requests.turn_origins o
              WHERE r.id = $1 AND o.code = 'title_sidecar'",
        )
        .await
    }

    async fn set(&self, id: i64, update: &'static str) -> anyhow::Result<()> {
        sqlx::query(update)
            .bind(id)
            .execute(self.fixture.handle.pool())
            .await?;
        Ok(())
    }

    pub async fn probe(&self, session: &Seen, secs: i64) -> anyhow::Result<i64> {
        self.sent(session, secs, json!({"max_tokens": 1})).await
    }

    pub async fn request(&self, session: &Seen, secs: i64) -> anyhow::Result<i64> {
        self.sent(session, secs, json!({"max_tokens": 32_000}))
            .await
    }

    async fn sent(&self, session: &Seen, secs: i64, params: Value) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO requests.requests (
                session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
                status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
                created_at, completed_at)
             SELECT s.id, s.project_id, m.id, '/v1/messages', false, 0, false, st.id, $3, '', '',
                    tt.id, o.id, $2, $2
               FROM sessions.sessions s, requests.methods m, requests.statuses st,
                    requests.turn_types tt, requests.turn_origins o
              WHERE s.id = $1 AND m.code = 'POST' AND st.code = 'complete'
                AND tt.code = 'user_prompt' AND o.code = 'primary'
             RETURNING id",
        )
        .bind(session.id)
        .bind(self.ago(secs))
        .bind(params)
        .fetch_one(self.fixture.handle.pool())
        .await?)
    }

    pub async fn turn(&self, request: i64, reply: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.operator_turns (session_id, project_id, start_request_id,
                end_request_id, outcome_id, classified_at, closed_at, created_at, final_assistant_text)
             SELECT r.session_id, r.project_id, r.id, r.id, o.id, now(), now(), r.created_at, $2
               FROM requests.requests r, memory.turn_outcomes o
              WHERE r.id = $1 AND o.code = 'unknown'",
        )
        .bind(request)
        .bind(reply)
        .execute(self.fixture.handle.pool())
        .await?;
        Ok(())
    }

    pub async fn call(&self, request: i64, query: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO tools.uses (wire_tool_use_id, request_id, session_id, ord, tool_name,
                input, created_at)
             SELECT 'toolu_' || gen_random_uuid(), r.id, r.session_id,
                    (SELECT count(*) FROM tools.uses u WHERE u.request_id = r.id), $2, $3, r.created_at
               FROM requests.requests r WHERE r.id = $1",
        )
        .bind(request)
        .bind(SEARCH_TOOL)
        .bind(json!({"project": "p", "query": query}))
        .execute(self.fixture.handle.pool())
        .await?;
        Ok(())
    }

    pub async fn background_task(&self, request: i64) -> anyhow::Result<()> {
        self.background_task_in(&self.startup, request).await
    }

    pub async fn background_task_in(&self, process: &Seen, request: i64) -> anyhow::Result<()> {
        let output = format!(
            "/tmp/claude-1000/-srv-projects-garden/{}/tasks/b2yaft8hl.output",
            process.uuid
        );
        sqlx::query(
            "INSERT INTO agents.work_items (session_id, wire_tool_use_id, kind, task_id,
                output_path, launched_request_id, launched_at)
             SELECT r.session_id, 'toolu_' || gen_random_uuid(), 'bash', 'b2yaft8hl', $2, r.id,
                    r.created_at
               FROM requests.requests r WHERE r.id = $1",
        )
        .bind(request)
        .bind(output)
        .execute(self.fixture.handle.pool())
        .await?;
        Ok(())
    }

    pub async fn lookup(&self, query: &str, secs: i64) -> anyhow::Result<i64> {
        self.lookup_by(&self.startup, query, secs).await
    }

    pub async fn lookup_by(&self, caller: &Seen, query: &str, secs: i64) -> anyhow::Result<i64> {
        self.fixture
            .record_asked((Some(caller.uuid), self.ago(secs)), query, &[ANSWER])
            .await
    }

    pub async fn lookup_by_a_slow_clock(&self, query: &str, secs: i64) -> anyhow::Result<i64> {
        let stamped = self.ago(secs) - Duration::milliseconds(500);
        self.fixture
            .record_asked((Some(self.startup.uuid), stamped), query, &[ANSWER])
            .await
    }

    pub async fn pass(&self) -> anyhow::Result<u64> {
        let knowledge = self.fixture.handle.knowledge();
        let attributed = knowledge.attribute_search_callers().await?;
        knowledge.mark_used_search_references(100).await?;
        Ok(attributed)
    }

    pub async fn unattributed(&self) -> anyhow::Result<Vec<(i64, Uuid, bool)>> {
        Ok(sqlx::query_as(
            "SELECT id, caller_session_uuid, used_checked_at IS NOT NULL
               FROM memory.search_events WHERE session_id IS NULL ORDER BY id",
        )
        .fetch_all(self.fixture.handle.pool())
        .await?)
    }
}
