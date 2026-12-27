use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, method};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::lesson_proposer::decider_stub::{Bench, EMBEDDER, StubDecider, embedder};
use crate::llm::OpenRouterClient;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons::write_time::NeighbourSearch;
use crate::store::persistence::{PersistHandle, test_support};

mod left_out;
mod older;

const PROJECT: &str = "/tmp/worked-examples";
const DRAFTING: &str = "## TOOL CALLS";
const COMPARING: &str = "## THE NEW EXAMPLE";

#[derive(sqlx::FromRow)]
struct Kept {
    topic: String,
    text: String,
    source_turn_id: Option<i64>,
    kept_out_of_rules: bool,
    worked_request_ids: Vec<i64>,
    worked_independent: bool,
    proposed: Value,
}

struct World {
    db: test_support::TestDbHandle,
    handle: PersistHandle,
    project_id: i64,
    models: MockServer,
    _embedder: MockServer,
    bench: Bench,
}

fn completion(answer: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "choices": [{ "message": { "content": answer.to_string() } }],
    }))
}

fn drafted(proof_quote: &str) -> Value {
    json!({
        "worth_keeping": true,
        "slug": "run it alone",
        "trigger": "the socket suite hangs on Linux",
        "method": "ran each file by itself and compared the open ports",
        "proof": "a full run passing afterwards",
        "limits": "one Linux machine",
        "method_quote": "run suite",
        "proof_quote": proof_quote,
        "reason": "It settled which file held the port",
    })
}

fn axis() -> Vec<f32> {
    let mut vector = vec![0.0; 768];
    vector[0] = 1.0;
    vector
}

impl World {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let handle = db.persist().await?;
        let project_id = test_support::seed_project(handle.pool(), PROJECT).await?;
        let models = MockServer::start().await;
        let decider = StubDecider::failing().await;
        let mut bench = Bench::new(decider.env(&handle)?)?;
        bench.llm = OpenRouterClient::new(
            "sk-test".to_owned(),
            "test-model".to_owned(),
            Some(models.uri()),
            None,
        )?;
        let (embedder, embedding) = embedder(axis()).await;
        bench.embedding = embedding;
        Ok(Some(Self {
            db,
            handle,
            project_id,
            models,
            _embedder: embedder,
            bench,
        }))
    }

    async fn answers(&self, draft: Value, comparison: Value) {
        self.models.reset().await;
        for (asked, answer) in [(DRAFTING, draft), (COMPARING, comparison)] {
            Mock::given(method("POST"))
                .and(body_string_contains(asked))
                .respond_with(completion(&answer))
                .mount(&self.models)
                .await;
        }
    }

    async fn model_calls(&self) -> usize {
        self.models
            .received_requests()
            .await
            .map_or(0, |requests| requests.len())
    }

    async fn worked(&self, parent: Option<i64>) -> anyhow::Result<WorkedFind> {
        let pool = self.handle.pool();
        let session = uuid::Uuid::new_v4().to_string();
        let session_id: i64 = sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                    (session_uuid, project_id, first_seen, last_seen, parent_session_id, parent_via)
             VALUES ($1::uuid, $2, now(), now(), $3, CASE WHEN $3::bigint IS NULL THEN NULL ELSE 'resume' END)
             RETURNING id",
        )
        .bind(uuid::Uuid::parse_str(&session)?)
        .bind(self.project_id)
        .bind(parent)
        .fetch_one(pool)
        .await?;
        test_support::seed_session_turns(pool, &session, self.project_id, 1).await?;
        let (turn_id, request_id): (i64, i64) = sqlx::query_as(
            "SELECT id, start_request_id FROM memory.operator_turns WHERE session_id = $1",
        )
        .bind(session_id)
        .fetch_one(pool)
        .await?;
        sqlx::query(
            "WITH used AS (
                 INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id)
                 VALUES ($1::text, $2, 0, 'Bash', '{\"command\": \"run suite\"}', $3)
                 RETURNING id, request_id, session_id)
             INSERT INTO tools.results (request_id, tool_use_id, ord, is_error, content,
                                        content_sha256, content_bytes, session_id)
             SELECT request_id, id, 0, false, '\"12 passed\"', $1::text, 9, session_id FROM used",
        )
        .bind(&session)
        .bind(request_id)
        .bind(session_id)
        .execute(pool)
        .await?;
        Ok(WorkedFind {
            project_id: self.project_id,
            session_id,
            turn_id,
            request_id,
            signal: "clean_success".to_owned(),
            kind: "clean_success".to_owned(),
            request_ids: vec![request_id],
        })
    }

    async fn read(&self, find: &WorkedFind) -> TechniqueReport {
        let mut report = TechniqueReport::default();
        let mut room = Room::for_recent();
        let finds = vec![find.clone()];
        read(&self.bench.deps(), &mut report, finds, &mut room).await;
        report
    }

    async fn corroborated(&self) -> u64 {
        let mut report = TechniqueReport::default();
        promote_corroborated(&self.bench.deps(), &mut report).await;
        report.corroborated
    }

    async fn ordinary_lesson(&self, text: &str) -> anyhow::Result<i64> {
        let row = self
            .handle
            .lessons()
            .create_lesson_with_topic(NewLessonWrite {
                project_id: self.project_id,
                kind: "warning",
                text,
                topic: None,
                source_turn_id: None,
                agent_id: None,
                session_db_id: None,
                request_id: None,
            })
            .await?;
        let lessons = self.handle.lessons();
        lessons.seed_daily(row.id, &axis(), EMBEDDER).await?;
        Ok(row.id)
    }

    async fn example(&self) -> anyhow::Result<(i64, String)> {
        Ok(sqlx::query_as(
            "SELECT l.id, st.code
               FROM memory.lessons l
               JOIN memory.lesson_stages st ON st.id = l.stage_id
               JOIN memory.lesson_sources so ON so.id = l.source_id
              WHERE so.code = 'worked_example'",
        )
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn offered(&self) -> anyhow::Result<Vec<i64>> {
        let lessons = self.handle.lessons();
        let offered = lessons.list_project_injectable_lessons().await?;
        Ok(offered.iter().map(|lesson| lesson.id).collect())
    }

    async fn turned_down(&self, find: &WorkedFind) -> anyhow::Result<(String, Value, String)> {
        Ok(sqlx::query_as(
            "SELECT j.status, j.proposed, e.reason
               FROM memory.lesson_proposal_jobs j
               JOIN memory.lesson_proposal_evidence e USING (worked_turn_id, worked_kind)
              WHERE j.worked_turn_id = $1 AND e.lesson_id IS NULL",
        )
        .bind(find.turn_id)
        .fetch_one(self.handle.pool())
        .await?)
    }
}

#[tokio::test]
async fn one_proven_method_is_found_by_search_only_and_is_read_once() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    world.answers(drafted("12 passed"), json!({})).await;
    let find = world.worked(None).await?;

    let report = world.read(&find).await;

    assert_eq!((report.drafted, report.created), (1, 1), "{report:?}");
    let (example, stage) = world.example().await?;
    assert_eq!(stage, "raw");
    let kept: Kept = sqlx::query_as(
        "SELECT l.topic, l.text, l.source_turn_id, r.prompt_only_at IS NOT NULL AS kept_out_of_rules,
                e.worked_request_ids, e.worked_independent, j.proposed
           FROM memory.lessons l
           JOIN memory.lesson_routes r ON r.lesson_id = l.id AND r.route = 'injection'
           JOIN memory.lesson_proposal_evidence e ON e.lesson_id = l.id
           JOIN memory.lesson_proposal_jobs j USING (worked_turn_id, worked_kind)
          WHERE l.id = $1 AND e.verdict_id IS NULL",
    )
    .bind(example)
    .fetch_one(world.handle.pool())
    .await?;
    assert_eq!(kept.topic, "technique:run-it-alone");
    assert!(
        kept.text
            .starts_with("Previously, when the socket suite hangs on Linux, ")
    );
    assert_eq!(kept.source_turn_id, Some(find.turn_id));
    assert_eq!(kept.worked_request_ids, find.request_ids);
    assert!(kept.kept_out_of_rules && kept.worked_independent);
    for quote in ["method_quote", "proof_quote"] {
        assert_eq!(kept.proposed[quote], json!(""), "{quote}");
    }
    assert_eq!(world.offered().await?, Vec::<i64>::new());
    assert_eq!(world.corroborated().await, 0);

    let calls = world.model_calls().await;
    assert_eq!(world.read(&find).await.drafted, 0);
    assert_eq!(world.model_calls().await, calls);

    sqlx::query(
        "UPDATE memory.lessons SET embedding = NULL, embedding_model = NULL, embedded_at = NULL",
    )
    .execute(world.handle.pool())
    .await?;
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM state.project_lessons_waiting")
        .fetch_one(world.handle.pool())
        .await?;
    assert_eq!(
        waiting, 0,
        "consolidation would make the single example daily"
    );
    world.db.cleanup().await
}

async fn shared_note(
    world: &World,
    writer: &WorkedFind,
    reader: &WorkedFind,
) -> anyhow::Result<()> {
    let note = "/home/test/.claude/projects/-project/memory/fixture.md";
    sqlx::query(
        "WITH calls AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id, created_at)
             SELECT gen_random_uuid()::text, r.id, 1, 'Bash', jsonb_build_object('command', cmd),
                    r.session_id, now() - ago
               FROM (VALUES ($1::bigint, $2::text, interval '4 minutes'),
                            ($3::bigint, $4::text, interval '2 minutes')) AS fixture(req, cmd, ago)
               JOIN requests.requests r ON r.id = req
             RETURNING id, request_id, session_id, created_at)
         INSERT INTO tools.results (request_id, tool_use_id, ord, session_id, created_at,
                                    is_error, content, content_sha256, content_bytes)
         SELECT request_id, id, 1, session_id, created_at + interval '1 second',
                false, '\"done\"', 'sha', 4 FROM calls",
    )
    .bind(writer.request_id)
    .bind(format!("p='{note}'\nopen(p,'w').write(text)"))
    .bind(reader.request_id)
    .bind(format!("cat {note}"))
    .execute(world.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn passing_on_a_project_note_does_not_prove_the_method_independently() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let same = json!({ "relation": "same_method", "lesson": "L1", "document": "", "reason": "" });
    world.answers(drafted("12 passed"), same).await;
    let first = world.worked(None).await?;
    assert_eq!(world.read(&first).await.created, 1);

    let reader = world.worked(None).await?;
    shared_note(&world, &first, &reader).await?;
    assert_eq!(world.read(&reader).await.backed, 1);
    assert_eq!(world.corroborated().await, 0, "the method was passed on");

    world.db.cleanup().await
}

#[tokio::test]
async fn an_example_is_offered_once_an_unrelated_session_proves_it_too() -> anyhow::Result<()> {
    let Some(mut world) = World::new().await? else {
        return Ok(());
    };
    let same = json!({ "relation": "same_method", "lesson": "L1", "document": "", "reason": "" });
    world.answers(drafted("12 passed"), same).await;
    let first = world.worked(None).await?;
    assert_eq!(world.read(&first).await.created, 1);

    let resumed = world.worked(Some(first.session_id)).await?;
    assert_eq!(world.read(&resumed).await.backed, 1);
    assert_eq!(
        world.corroborated().await,
        0,
        "a resumed session is the same work"
    );

    let other = world.worked(None).await?;
    assert_eq!(world.read(&other).await.backed, 1);
    world.bench.settings.auto_promote_min_evidence = 0;
    assert_eq!(world.corroborated().await, 0, "promotion is switched off");
    world.bench.settings.auto_promote_min_evidence = 1;
    assert_eq!(world.corroborated().await, 1);

    let (example, stage) = world.example().await?;
    assert_eq!(stage, "daily");
    assert_eq!(world.offered().await?, vec![example]);
    world.db.cleanup().await
}

#[tokio::test]
async fn a_disagreement_is_recorded_and_leaves_the_older_lesson_in_use() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let older = world
        .ordinary_lesson("The socket suite cannot run here.")
        .await?;
    let disagrees =
        json!({ "relation": "contradicts", "lesson": "L1", "document": "", "reason": "it ran" });
    world.answers(drafted("12 passed"), disagrees).await;

    let report = world.read(&world.worked(None).await?).await;

    assert_eq!(report.created, 1, "{report:?}");
    let (example, _) = world.example().await?;
    let relation: (i64, i64, String, String) = sqlx::query_as(
        "SELECT r.from_lesson_id, r.to_lesson_id, k.code, s.code
           FROM memory.lesson_relations r
           JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id
           JOIN memory.lesson_relation_statuses s ON s.id = r.status_id",
    )
    .fetch_one(world.handle.pool())
    .await?;
    assert_eq!(
        relation,
        (
            example,
            older,
            "contradicts".to_owned(),
            "proposed".to_owned()
        )
    );
    assert_eq!(world.offered().await?, vec![older]);
    let near = world
        .handle
        .lessons()
        .find_lesson_neighbours(NeighbourSearch {
            project_id: world.project_id,
            embedding: &axis(),
            embedding_model: EMBEDDER,
            stage_role: None,
            max_distance: 0.5,
            limit: 5,
        })
        .await?;
    assert_eq!(
        near.iter().map(|lesson| lesson.id).collect::<Vec<_>>(),
        vec![older],
        "a new correction must not be folded into an example"
    );
    world.db.cleanup().await
}

#[tokio::test]
async fn a_find_turned_down_keeps_a_code_and_none_of_the_draft() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    world.answers(drafted("13 passed"), json!({})).await;
    let unproven = world.worked(None).await?;
    assert_eq!(world.read(&unproven).await.turned_down, 1);
    assert_eq!(
        world.turned_down(&unproven).await?,
        (
            "rejected".to_owned(),
            json!({}),
            Refusal::ProofNotShown.to_string()
        )
    );

    let corrected = world.worked(None).await?;
    let saved = SavedExample {
        find: corrected.clone(),
        draft: serde_json::from_value(drafted(""))?,
        model: "test-model".to_owned(),
        cost_usd: None,
        generation_id: None,
    };
    world.handle.lessons().save_worked_draft(&saved).await?;
    sqlx::query("UPDATE memory.operator_turns SET reaction = 'corrected' WHERE id = $1")
        .bind(corrected.turn_id)
        .execute(world.handle.pool())
        .await?;
    let calls = world.model_calls().await;
    let mut report = TechniqueReport::default();
    assert_eq!(
        place::waiting(&world.bench.deps(), &mut report).await,
        Next::Continue
    );
    assert_eq!((report.turned_down, report.created), (1, 0), "{report:?}");
    assert_eq!(world.model_calls().await, calls);
    assert_eq!(
        world.turned_down(&corrected).await?,
        (
            "rejected".to_owned(),
            json!({}),
            Refusal::MovedOrCorrected.to_string()
        )
    );
    world.db.cleanup().await
}
