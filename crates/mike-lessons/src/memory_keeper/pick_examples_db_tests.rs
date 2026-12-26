use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

const ASKED_SQL: &str = "INSERT INTO decisions.records
       (created_at, point, mode, question_set, question_set_hash, model_requested, state,
        questions, request_body, outcome, answers)
SELECT t.created_at + interval '1 second', 'thread_pick', 'on', 'thread_pick_v3', 'h', 'local/m', $2,
       '{}'::jsonb, '{}'::jsonb, 'ok', $3
  FROM memory.operator_turns t
 WHERE t.id = $1
RETURNING id";
const PROMPT_SQL: &str = "WITH said AS (
    UPDATE memory.operator_turns SET user_prompt = $2, opened_by = 'operator'
     WHERE id = $1 RETURNING id, start_request_id)
UPDATE requests.requests r SET operator_turn_id = said.id
  FROM said WHERE r.id = said.start_request_id RETURNING r.id";
const THREAD_SQL: &str = "INSERT INTO work.threads (project_id, slug, title, status, created_at)
VALUES ($1, $2, $2, 'active', now() - interval '9 days') RETURNING id";
const USED_SQL: &str = "INSERT INTO tools.uses
       (wire_tool_use_id, request_id, ord, tool_name, input, session_id, created_at)
SELECT $1, r.id, 0, 'mcp__tether__work_thread_get', jsonb_build_object('slug', $3::text),
       r.session_id, r.created_at + interval '1 minute'
  FROM requests.requests r WHERE r.id = $2";
const CARD_SQL: &str = "INSERT INTO memory.keeper_supplies
       (session_uuid, thread_id, carrier, arm, resolution, signals, block_hash, created_at)
SELECT $1, id, 'tether', 'keeper', 'one', '[]'::jsonb, 'h', now() - interval '1 hour'
  FROM work.threads WHERE id = $2";
const LINKED_SQL: &str = "INSERT INTO work.thread_sessions (thread_id, session_uuid, first_seen_at)
VALUES ($1, $2, now() - interval '2 days')";

struct World {
    db: crate::store::persistence::test_support::TestDbHandle,
    persist: PersistHandle,
    project: i64,
    session: Uuid,
    turns: Vec<i64>,
    tag: String,
}

impl World {
    async fn with_turns(count: i64) -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
            return Ok(None);
        };
        let db = factory.acquire().await?;
        let persist = db.persist().await?;
        let session = Uuid::new_v4();
        let tag = session.simple().to_string();
        let project = seed_project(persist.pool(), &format!("/srv/{tag}")).await?;
        sqlx::query(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             VALUES ($1, $2, now(), now())",
        )
        .bind(session)
        .bind(project)
        .execute(persist.pool())
        .await?;
        seed_session_turns(persist.pool(), &session.to_string(), project, count).await?;
        let turns = sqlx::query_scalar(
            "SELECT t.id FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
              WHERE s.session_uuid = $1 ORDER BY t.id",
        )
        .bind(session)
        .fetch_all(persist.pool())
        .await?;
        Ok(Some(Self {
            db,
            persist,
            project,
            session,
            turns,
            tag,
        }))
    }

    async fn thread(&self, slug: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(THREAD_SQL)
            .bind(self.project)
            .bind(slug)
            .fetch_one(self.persist.pool())
            .await?)
    }

    async fn asked(&self, turn: i64, offered: &[&str]) -> anyhow::Result<i64> {
        let message = format!("go on with part {turn} of {}", self.tag);
        let request: i64 = sqlx::query_scalar(PROMPT_SQL)
            .bind(turn)
            .bind(&message)
            .fetch_one(self.persist.pool())
            .await?;
        let cards: Vec<Value> = offered
            .iter()
            .map(|slug| json!({ "slug": slug, "title": slug, "goal": "", "days_since_checkpoint": 1.0 }))
            .collect();
        sqlx::query_scalar::<_, i64>(ASKED_SQL)
            .bind(turn)
            .bind(json!({
                "operator_message": message,
                "recent_turns_newest_first": [],
                "candidate_threads": cards,
            }))
            .bind(json!({
                QUESTION: { "type": "choice", "choice": "none", "probabilities": { "none": 0.9 } },
                ABOUT: { "type": "noul", "noul": 0.1 },
            }))
            .fetch_one(self.persist.pool())
            .await?;
        Ok(request)
    }

    async fn opened(&self, request: i64, slug: &str) -> anyhow::Result<()> {
        sqlx::query(USED_SQL)
            .bind(format!("toolu_{}_{request}", self.tag))
            .bind(request)
            .bind(slug)
            .execute(self.persist.pool())
            .await?;
        Ok(())
    }

    async fn kept(&self) -> anyhow::Result<Vec<(String, String, String, bool)>> {
        Ok(sqlx::query_as(
            "SELECT e.source, e.axis, e.target, e.withdrawn
               FROM decisions.learning_examples e JOIN sessions.sessions s ON s.id = e.session_id
              WHERE s.session_uuid = $1 ORDER BY e.axis, e.target, e.revision",
        )
        .bind(self.session)
        .fetch_all(self.persist.pool())
        .await?)
    }
}

#[tokio::test]
async fn what_a_session_opened_by_itself_becomes_examples_once_and_a_card_it_was_sent_does_not()
-> anyhow::Result<()> {
    let Some(world) = World::with_turns(3).await? else {
        return Ok(());
    };
    let own = world.thread("harbour-map").await?;
    let carded = world.thread("tide-table").await?;
    sqlx::query(LINKED_SQL)
        .bind(own)
        .bind(world.session)
        .execute(world.persist.pool())
        .await?;
    sqlx::query(CARD_SQL)
        .bind(world.session)
        .bind(carded)
        .execute(world.persist.pool())
        .await?;
    let offered = ["harbour-map", "tide-table"];
    let first = world.asked(world.turns[0], &offered).await?;
    world.opened(first, "harbour-map").await?;
    let second = world.asked(world.turns[1], &offered).await?;
    world.opened(second, "tide-table").await?;
    world.asked(world.turns[2], &offered).await?;

    sync_thread_pick_examples(&world.persist).await?;
    let kept = world.kept().await?;
    let row = |axis: &str, target: &str| {
        (
            "thread_opened".to_owned(),
            axis.to_owned(),
            target.to_owned(),
            false,
        )
    };
    assert_eq!(kept, vec![row(ABOUT, "true"), row(QUESTION, "harbour-map")]);
    let linked: f64 = sqlx::query_scalar(
        "SELECT (e.features ->> 'opt/harbour-map/linked')::float8
           FROM decisions.learning_examples e JOIN sessions.sessions s ON s.id = e.session_id
          WHERE s.session_uuid = $1 AND e.axis = 'thread'",
    )
    .bind(world.session)
    .fetch_one(world.persist.pool())
    .await?;
    assert!((linked - 1.0).abs() < 1e-9);

    sync_thread_pick_examples(&world.persist).await?;
    assert_eq!(world.kept().await?, kept);
    world.db.cleanup().await
}
