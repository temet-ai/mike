use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::typed_stub;
use crate::semantic::SemanticConfig;
use crate::semantic::tag_job::{TagReport, tag_tick};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_project, seed_session_turns,
};

const NEAREST: &str = "wrong-file";
const CHOSEN: &str = "stale-build";

#[derive(Clone, Default)]
enum Model {
    #[default]
    Down,
    Chooses,
    Refuses(i64),
}

struct World {
    db: TestDbHandle,
    persist: PersistHandle,
    model: Arc<Mutex<Model>>,
    server: MockServer,
    env: DecisionEnv,
}

fn answer(model: &Model, request: &Request) -> ResponseTemplate {
    let refused = match model {
        Model::Down => return ResponseTemplate::new(500),
        Model::Chooses => None,
        Model::Refuses(item) => Some(format!("correction_{item}")),
    };
    let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let answers: BTreeMap<String, Value> = body["questions"]
        .as_object()
        .into_iter()
        .flat_map(|asked| asked.keys())
        .map(|key| {
            let answer = if refused.as_ref() == Some(key) {
                json!({"type": "refusal"})
            } else {
                json!({"type": "choice", "choice": CHOSEN, "probabilities": {CHOSEN: 0.9}})
            };
            (key.clone(), answer)
        })
        .collect();
    ResponseTemplate::new(200).set_body_json(json!({
        "model": "small-1", "answers": answers, "usage": {}
    }))
}

impl World {
    async fn with_corrections(count: i64) -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let persist = db.persist().await?;
        seed_corrections(persist.pool(), count).await?;
        let model = Arc::new(Mutex::new(Model::default()));
        let server = MockServer::start().await;
        let answers = Arc::clone(&model);
        Mock::given(method("POST"))
            .and(path(typed_stub::PATH))
            .respond_with(move |request: &Request| {
                let model = answers.lock().map(|m| m.clone()).unwrap_or_default();
                answer(&model, request)
            })
            .mount(&server)
            .await;
        let overlay = Arc::new(typed_stub::overlay(&server.uri()));
        let env = DecisionEnv::new(persist.clone(), true, overlay);
        Ok(Self {
            db,
            persist,
            model,
            server,
            env,
        })
    }

    fn model_is(&self, model: Model) {
        if let Ok(mut current) = self.model.lock() {
            *current = model;
        }
    }

    async fn pass(&self, env: Option<&DecisionEnv>) -> anyhow::Result<TagReport> {
        let embedder = self
            .persist
            .knowledge()
            .current_semantic_embedder()
            .await?
            .ok_or_else(|| anyhow::anyhow!("no embedder"))?;
        Ok(tag_tick(&self.persist, &SemanticConfig::default(), &embedder, env).await?)
    }

    async fn stored(&self, pattern: &str) -> anyhow::Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT correction_item_id FROM memory.pattern_assignments
              WHERE pattern = $1 ORDER BY 1",
        )
        .bind(pattern)
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn corrections(&self) -> anyhow::Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM memory.semantic_items WHERE kind = 'turn_prompt' ORDER BY 1",
        )
        .fetch_all(self.persist.pool())
        .await?)
    }

    async fn calls(&self) -> usize {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .len()
    }

    async fn close(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

async fn seed_corrections(pool: &PgPool, count: i64) -> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let project = seed_project(pool, &format!("/tag-no-answer/{session}")).await?;
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind)
         VALUES ($1::text::uuid, $2, NOW(), NOW(), 'interactive')",
    )
    .bind(&session)
    .bind(project)
    .execute(pool)
    .await?;
    seed_session_turns(pool, &session, project, count + 1).await?;
    sqlx::query("UPDATE memory.operator_turns SET opened_by = 'operator'")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO memory.turn_facts
                (operator_turn_id, session_id, builder_version, built_at, max_request_id,
                 prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
                 next_genuine_turn_id, next_genuine_request_id, text_chars, text_cut_at,
                 aborted, interrupted, close_cause, ended_on, ended_on_version)
         SELECT t.id, t.session_id, 'test', NOW(), t.start_request_id, 'genuine', 'genuine',
                CASE WHEN next.id IS NULL THEN 'pending' ELSE 'resolved' END, 'pending',
                next.id, next.start_request_id, 0, 0, false, false, 'next_prompt', 'report', 'test'
           FROM memory.operator_turns t
           LEFT JOIN LATERAL (
                SELECT n.id, n.start_request_id FROM memory.operator_turns n
                 WHERE n.session_id = t.session_id AND n.id > t.id ORDER BY n.id LIMIT 1) next ON true",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.turn_verdicts
                (operator_turn_id, session_id, mode, rubric_version, input_builder_version, model,
                 reaction, delivery, confidence, rationale, unmet_ask, evidence_quality, projected,
                 as_of, input_text, next_genuine_request_id)
         SELECT f.operator_turn_id, f.session_id, 'live', 'test', 'test', 'test', 'corrected',
                'none', 0.9, 'r', '', 'absent', true, NOW(), 'input', f.next_genuine_request_id
           FROM memory.turn_facts f WHERE f.next_genuine_turn_id IS NOT NULL",
    )
    .execute(pool)
    .await?;
    seed_vectors(pool).await
}

async fn seed_vectors(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.semantic_embedders
                (embedder_key, model, dim, chunk_max_chars, prefix_version, urls_seen,
                 canary_version, canary_vectors, status)
         VALUES ('k', 'test-model', 768, 1024, 'doc-prefix-v1', '{}', 'v1', '{}'::jsonb, 'current')",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.semantic_floors
                (embedder_key, pair, quantile, floor, n_pairs, p50, p95, p99, p999, sample,
                 builder_version, status)
         VALUES ('k', 'corr:corr', 0.999, 0.5, 10000, 0.1, 0.2, 0.3, 0.5, '{}', 'test', 'in_force')",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.semantic_items
                (kind, session_id, operator_turn_id, source_ref, text, text_chars, embedding,
                 embedder_key, vector_source, builder_version, effective_at)
         SELECT 'turn_prompt', f.session_id, f.next_genuine_turn_id,
                'memory.operator_turns:' || f.next_genuine_turn_id, 'text', 4,
                (ARRAY[1::real] || array_fill(0::real, ARRAY[767]))::vector,
                'k', 'embedded', 'test', NOW()
           FROM memory.turn_facts f WHERE f.next_genuine_turn_id IS NOT NULL
          ORDER BY f.operator_turn_id",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.semantic_items
                (kind, origin_session_uuid, origin_turn_id, source_ref, pattern, text, text_chars,
                 embedding, embedder_key, vector_source, builder_version, effective_at, data)
         SELECT 'anchor', gen_random_uuid(), 1, 'mirror:p:' || a.n, a.pattern, 'other words', 11,
                (ARRAY[1::real, a.off::real] || array_fill(0::real, ARRAY[766]))::vector,
                'k', 'embedded', 'test', NOW(), '{\"text_source\": \"operator_quote\"}'
           FROM (VALUES (1, $1, 0.1), (2, $2, 0.5)) AS a(n, pattern, off)",
    )
    .bind(NEAREST)
    .bind(CHOSEN)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn tag_tick_with_a_model_that_is_down_stores_no_pattern_and_later_passes_store_its_answers()
-> anyhow::Result<()> {
    let world = World::with_corrections(50).await?;
    let corrections = world.corrections().await?;

    let down = world.pass(Some(&world.env)).await?;

    assert_eq!((down.written, down.unanswered), (0, 50));
    assert_eq!(world.calls().await, 1, "the pass ends at the first failure");
    world.model_is(Model::Chooses);

    let up = world.pass(Some(&world.env)).await?;
    let last = world.pass(Some(&world.env)).await?;

    assert_eq!((up.written, up.unanswered), (48, 2));
    assert_eq!((last.written, last.unanswered), (2, 0));
    assert_eq!(world.stored(CHOSEN).await?, corrections);
    world.close().await
}

#[tokio::test]
async fn tag_tick_past_its_call_budget_leaves_the_rest_to_the_next_pass() -> anyhow::Result<()> {
    let world = World::with_corrections(50).await?;
    world.model_is(Model::Chooses);

    let first = world.pass(Some(&world.env)).await?;
    let second = world.pass(Some(&world.env)).await?;

    assert_eq!((first.written, first.unanswered), (48, 2));
    assert_eq!((second.written, second.unanswered), (2, 0));
    assert_eq!(world.stored(CHOSEN).await?, world.corrections().await?);
    assert!(world.stored(NEAREST).await?.is_empty());
    world.close().await
}

#[tokio::test]
async fn tag_tick_with_one_refused_question_leaves_only_that_correction_open() -> anyhow::Result<()>
{
    let world = World::with_corrections(8).await?;
    let corrections = world.corrections().await?;
    world.model_is(Model::Refuses(corrections[0]));

    let refused = world.pass(Some(&world.env)).await?;

    assert_eq!((refused.written, refused.unanswered), (7, 1));
    assert_eq!(world.stored(CHOSEN).await?, corrections[1..]);
    world.model_is(Model::Chooses);

    let answered = world.pass(Some(&world.env)).await?;

    assert_eq!((answered.written, answered.unanswered), (1, 0));
    assert_eq!(world.stored(CHOSEN).await?, corrections);
    world.close().await
}

#[tokio::test]
async fn tag_tick_with_the_point_switched_off_stores_the_nearest_pattern_that_is_no_copy()
-> anyhow::Result<()> {
    let world = World::with_corrections(3).await?;
    let corrections = world.corrections().await?;
    sqlx::query(
        "UPDATE memory.semantic_items c SET text = ' ' || upper(a.text), text_chars = a.text_chars + 1
           FROM memory.semantic_items a
          WHERE c.id = $1 AND a.kind = 'anchor' AND a.pattern = $2",
    )
    .bind(corrections[0])
    .bind(NEAREST)
    .execute(world.persist.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.semantic_items SET text = 'words of its own', text_chars = 16
          WHERE kind = 'anchor' AND pattern = $1",
    )
    .bind(CHOSEN)
    .execute(world.persist.pool())
    .await?;

    let report = world.pass(None).await?;

    assert_eq!((report.written, report.unanswered), (3, 0));
    assert_eq!(world.stored(CHOSEN).await?, corrections[..1]);
    assert_eq!(world.stored(NEAREST).await?, corrections[1..]);
    assert_eq!(world.calls().await, 0);
    world.close().await
}

#[tokio::test]
async fn tag_tick_asks_only_about_messages_known_to_be_the_operators_own() -> anyhow::Result<()> {
    let world = World::with_corrections(4).await?;
    world.model_is(Model::Chooses);
    let corrections = world.corrections().await?;
    sqlx::query(
        "UPDATE memory.operator_turns t SET opened_by = a.author
           FROM unnest($1::bigint[], $2::text[]) AS a (item, author)
           JOIN memory.semantic_items i ON i.id = a.item
          WHERE t.id = i.operator_turn_id",
    )
    .bind(&corrections[..3])
    .bind(vec![Some("machine"), Some("launcher"), None])
    .execute(world.persist.pool())
    .await?;

    let first = world.pass(Some(&world.env)).await?;

    assert_eq!((first.corrections, first.written), (1, 1));
    assert_eq!(world.stored(CHOSEN).await?, corrections[3..]);
    let known: Vec<bool> = sqlx::query_scalar(
        "SELECT decisions.is_typed_correction('correction:' || i.id)
           FROM memory.semantic_items i WHERE i.kind = 'turn_prompt' ORDER BY i.id",
    )
    .fetch_all(world.persist.pool())
    .await?;
    assert_eq!(known, [false, false, false, true]);

    sqlx::query("UPDATE memory.operator_turns SET opened_by = 'operator' WHERE opened_by IS NULL")
        .execute(world.persist.pool())
        .await?;
    let once_known = world.pass(Some(&world.env)).await?;

    assert_eq!((once_known.corrections, once_known.written), (1, 1));
    assert_eq!(world.stored(CHOSEN).await?, corrections[2..]);
    world.close().await
}
