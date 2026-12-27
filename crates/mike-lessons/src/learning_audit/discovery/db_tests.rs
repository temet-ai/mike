use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use serde_json::json;
use uuid::Uuid;

use super::evidence::{Span, read};
use super::{Discovery, discover, overtaken};
use crate::learning_audit::fetch::Window;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    TestDb, TestDbHandle, seed_project, seed_session_turns,
};

const FAILED: &str = "Summary [ 1.0s] 9 tests run: 7 passed, 2 failed, 0 skipped";
const PASSED: &str = "Summary [ 1.0s] 9 tests run: 9 passed, 0 skipped";

struct Fixture {
    _db: TestDbHandle,
    handle: PersistHandle,
    project: i64,
    session: i64,
    requests: Vec<i64>,
    base: DateTime<Utc>,
}

async fn new_session(handle: &PersistHandle, project: i64, turns: i64) -> anyhow::Result<i64> {
    let uuid = Uuid::new_v4();
    let id = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(handle.pool())
    .await?;
    seed_session_turns(handle.pool(), &uuid.to_string(), project, turns).await?;
    Ok(id)
}

impl Fixture {
    async fn boot(day: u32) -> anyhow::Result<Self> {
        let db = TestDb::bootstrap()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?
            .acquire()
            .await?;
        let handle = db.persist().await?;
        let project =
            seed_project(handle.pool(), &format!("/discovery/{}", Uuid::new_v4())).await?;
        let session = new_session(&handle, project, 3).await?;
        let base = Utc
            .with_ymd_and_hms(2001, 1, day, 12, 0, 0)
            .single()
            .ok_or_else(|| anyhow::anyhow!("invalid test instant"))?;
        let requests: Vec<i64> = sqlx::query_scalar(
            "WITH placed AS (
                 UPDATE requests.requests r SET operator_turn_id = t.id, created_at = $2
                   FROM memory.operator_turns t
                  WHERE t.session_id = $1 AND t.start_request_id = r.id
                 RETURNING r.id
             ), dated AS (
                 UPDATE memory.operator_turns SET created_at = $2 WHERE session_id = $1
             )
             SELECT id FROM placed ORDER BY id",
        )
        .bind(session)
        .bind(base)
        .fetch_all(handle.pool())
        .await?;
        Ok(Self {
            _db: db,
            handle,
            project,
            session,
            requests,
            base,
        })
    }

    fn at(&self, minute: i64) -> DateTime<Utc> {
        self.base + TimeDelta::minutes(minute)
    }

    async fn call(
        &self,
        request: usize,
        tool: &str,
        input: serde_json::Value,
        answer: (&str, i64, i64),
    ) -> anyhow::Result<i64> {
        let (output, asked, answered) = answer;
        let used: i64 = sqlx::query_scalar(
            "INSERT INTO tools.uses
                 (wire_tool_use_id, request_id, ord, tool_name, input, file_path, session_id, created_at)
             VALUES ('toolu_discovery_' || $1, $1, 0, $2, $3, $3 ->> 'file_path', $4, $5)
             RETURNING id",
        )
        .bind(self.requests[request])
        .bind(tool)
        .bind(input)
        .bind(self.session)
        .bind(self.at(asked))
        .fetch_one(self.handle.pool())
        .await?;
        sqlx::query(
            "INSERT INTO tools.results
                 (request_id, ord, tool_use_id, session_id, is_error, content, content_sha256,
                  content_bytes, created_at)
             VALUES ($1, 0, $2, $3, false, to_jsonb($4::text), 'sha', 1, $5)",
        )
        .bind(self.requests[request])
        .bind(used)
        .bind(self.session)
        .bind(output)
        .bind(self.at(answered))
        .execute(self.handle.pool())
        .await?;
        Ok(used)
    }

    async fn failure_then_pass(&self) -> anyhow::Result<()> {
        let check = json!({"command": "cargo nextest run -p app | tail -1"});
        let file = json!({"file_path": "/work/app/src/lib.rs"});
        self.call(0, "Bash", check.clone(), (FAILED, 1, 2)).await?;
        self.call(1, "Edit", file, ("done", 10, 11)).await?;
        self.call(2, "Bash", check, (PASSED, 58, 62)).await?;
        Ok(())
    }

    async fn between(&self, from: i64, until: i64) -> anyhow::Result<Vec<Discovery>> {
        Ok(discover(&self.handle, self.at(from), self.at(until))
            .await?
            .into_iter()
            .filter(|found| found.session_id == self.session)
            .collect())
    }

    async fn hand_to_a_worker(&self, request: usize) -> anyhow::Result<()> {
        sqlx::query(
            "WITH worker AS (
                 INSERT INTO agents.instances (session_id) VALUES ($1) RETURNING id
             )
             UPDATE requests.requests r SET agent_instance_id = worker.id, turn_origin_id = o.id
               FROM worker, requests.turn_origins o
              WHERE r.id = $2 AND o.code = 'subagent'",
        )
        .bind(self.session)
        .bind(self.requests[request])
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    async fn requests_read(&self, finds_since: Option<i64>) -> anyhow::Result<Vec<i64>> {
        let span = Span {
            session_id: self.session,
            since: self.at(0),
            until: self.at(120),
            finds_since: finds_since.map(|minute| self.at(minute)),
        };
        Ok(read(self.handle.pool(), &[span])
            .await?
            .values()
            .flat_map(|session| &session.steps)
            .map(|step| step.request_id)
            .collect())
    }

    async fn warning(&self) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO memory.lessons
                 (project_id, kind_id, text, stage_id, session_id, request_id, created_at)
             SELECT $1, k.id, 'Do not trust nextest here', 2, $2, $3, $4
               FROM memory.lesson_kinds k WHERE k.code = 'warning'
             RETURNING id",
        )
        .bind(self.project)
        .bind(self.session)
        .bind(self.requests[1])
        .bind(self.at(5))
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn supply_elsewhere(&self, lesson: i64, minute: i64) -> anyhow::Result<()> {
        let other = new_session(&self.handle, self.project, 1).await?;
        sqlx::query(
            "INSERT INTO memory.supplied_items
                 (session_id, request_id, item_kind, lesson_id, route, item_text, supplied_at)
             SELECT $1, r.id, 'lesson', $2, 'tether', 'Do not trust nextest here', $3
               FROM requests.requests r WHERE r.session_id = $1",
        )
        .bind(other)
        .bind(lesson)
        .bind(self.at(minute))
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }
}

#[tokio::test]
async fn discover_waits_for_the_result_and_reports_it_once_in_the_next_window() -> anyhow::Result<()>
{
    let fixture = Fixture::boot(4).await?;
    fixture.failure_then_pass().await?;
    assert!(fixture.between(0, 60).await?.is_empty());
    let found = fixture.between(60, 120).await?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, "recovered_cargo_test");
    assert_eq!(found[0].request_ids, fixture.requests);
    assert_eq!(found[0].project_id, fixture.project);
    assert!(fixture.between(120, 180).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn read_leaves_out_an_actor_with_no_answer_since_the_window_opened() -> anyhow::Result<()> {
    let fixture = Fixture::boot(9).await?;
    fixture.failure_then_pass().await?;
    fixture.hand_to_a_worker(1).await?;
    let [failed, edited, passed] = fixture.requests[..] else {
        anyhow::bail!("expected three requests");
    };
    assert_eq!(fixture.requests_read(None).await?, [failed, passed, edited]);
    assert_eq!(fixture.requests_read(Some(60)).await?, [failed, passed]);
    assert!(fixture.requests_read(Some(63)).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn discover_and_overtaken_follow_a_warning_past_the_fix() -> anyhow::Result<()> {
    let fixture = Fixture::boot(14).await?;
    fixture.failure_then_pass().await?;
    let lesson = fixture.warning().await?;
    fixture.supply_elsewhere(lesson, 30).await?;
    fixture.supply_elsewhere(lesson, 60).await?;
    fixture.supply_elsewhere(lesson, 90).await?;
    fixture.supply_elsewhere(lesson, 300).await?;
    let found = fixture.between(0, 120).await?;
    assert_eq!(found[0].earlier_lessons.len(), 1);
    assert_eq!(found[0].earlier_lessons[0].lesson_id, lesson);
    assert_eq!(found[0].earlier_lessons[0].later_sessions, 1);
    let window = Window {
        start: fixture.at(0),
        end: fixture.at(120),
    };
    let advice = overtaken(fixture.handle.pool(), &window).await?;
    let advice = advice.iter().find(|advice| advice.lesson_id == lesson);
    assert_eq!(advice.map(|advice| advice.sessions), Some(3));
    assert!(advice.is_some_and(|advice| advice.later_result.is_some()));
    Ok(())
}

#[tokio::test]
async fn discover_reads_a_verdict_only_after_it_was_given() -> anyhow::Result<()> {
    let fixture = Fixture::boot(24).await?;
    let changed = fixture
        .call(
            0,
            "Edit",
            json!({"file_path": "/work/app/src/lib.rs"}),
            ("done", 1, 2),
        )
        .await?;
    let seen = fixture
        .call(
            1,
            "Bash",
            json!({"command": "curl http://box:80/state"}),
            ("200", 3, 4),
        )
        .await?;
    sqlx::query(
        "INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id,
             prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
             text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on, ended_on_version,
             steering_facts_version, observed_after_change, last_change_use_id, last_change_at,
             last_observation_use_id, last_observation_at, observation_kind)
         SELECT t.id, t.session_id, 'test', $4, t.end_request_id, 'genuine', 'genuine',
                'none_session_settled', 'none_session_settled', 0, 0, false, false,
                'next_prompt', 'none', 'test', 2, true, $2, $4, $3, $4, 'http'
           FROM memory.operator_turns t WHERE t.start_request_id = $1",
    )
    .bind(fixture.requests[0])
    .bind(changed)
    .bind(seen)
    .bind(fixture.at(4))
    .execute(fixture.handle.pool())
    .await?;
    let verdict: i64 = sqlx::query_scalar(
        "INSERT INTO memory.turn_verdicts
             (operator_turn_id, session_id, mode, rubric_version, input_builder_version, model,
              reaction, delivery, confidence, rationale, unmet_ask, evidence_quality, projected,
              as_of, input_text, created_at)
         SELECT t.id, t.session_id, 'live', 'test', 'test', 'test', 'accepted', 'delivered', 0.9,
                'r', '', 'verified', true, $2, 'input', $2
           FROM memory.operator_turns t WHERE t.start_request_id = $1
         RETURNING id",
    )
    .bind(fixture.requests[0])
    .bind(fixture.at(90))
    .fetch_one(fixture.handle.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.operator_turns SET live_verdict_id = $2 WHERE start_request_id = $1",
    )
    .bind(fixture.requests[0])
    .bind(verdict)
    .execute(fixture.handle.pool())
    .await?;
    assert!(fixture.between(0, 60).await?.is_empty());
    let found = fixture.between(60, 120).await?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, "clean_success");
    assert_eq!(found[0].request_ids, fixture.requests[..2]);
    Ok(())
}
