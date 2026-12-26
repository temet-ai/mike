use uuid::Uuid;

use super::selection::FitRow;
use super::shape_apply::{RewrittenRule, ShapeRewrite, Terms, rewrite_on};
use crate::lesson_use::evidence::Evidence;
use crate::lesson_use::examples::records_at;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{
    TestDb, TestDbHandle, seed_project, seed_session_turns,
};

pub const TURNS: usize = 5;
const OTHER_AXIS: usize = 700;

pub struct SituationFixture {
    pub db: TestDbHandle,
    pub handle: PersistHandle,
    pub project: i64,
    pub session: Uuid,
    pub requests: Vec<i64>,
    pub model: String,
    pub embedder_key: String,
}

pub fn axis(at: usize) -> Vec<f32> {
    axes(&[(at, 1.0)])
}

pub fn axes(parts: &[(usize, f32)]) -> Vec<f32> {
    let mut vector = vec![0.0; 768];
    for (at, value) in parts {
        if let Some(slot) = vector.get_mut(*at) {
            *slot = *value;
        }
    }
    vector
}

impl SituationFixture {
    pub async fn shared() -> anyhow::Result<Self> {
        Self::on(Self::server().await?.acquire().await?, "retired").await
    }

    pub async fn isolated() -> anyhow::Result<Self> {
        Self::on(Self::server().await?.acquire_isolated().await?, "current").await
    }

    pub async fn put_in_force(&self, fit: &FitRow) -> anyhow::Result<i64> {
        let id = self.handle.lessons().store_selection_fit(fit).await?;
        let trial = ("a test", &serde_json::json!({}));
        let done = self.handle.lessons().put_in_force(id, trial).await?;
        anyhow::ensure!(done, "fit {id} did not come in force");
        Ok(id)
    }

    async fn server() -> anyhow::Result<TestDb> {
        TestDb::bootstrap()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))
    }

    async fn on(db: TestDbHandle, record: &str) -> anyhow::Result<Self> {
        let handle = db.persist().await?;
        let session = Uuid::new_v4();
        let project = seed_project(handle.pool(), &format!("/situations/{session}")).await?;
        sqlx::query(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             VALUES ($1, $2, now(), now())",
        )
        .bind(session)
        .bind(project)
        .execute(handle.pool())
        .await?;
        seed_session_turns(
            handle.pool(),
            &session.to_string(),
            project,
            i64::try_from(TURNS)?,
        )
        .await?;
        let requests: Vec<i64> = sqlx::query_scalar(
            "SELECT r.id FROM requests.requests r JOIN sessions.sessions s ON s.id = r.session_id
              WHERE s.session_uuid = $1 ORDER BY r.id",
        )
        .bind(session)
        .fetch_all(handle.pool())
        .await?;
        let model = format!("model-{session}");
        let fixture = Self {
            db,
            handle,
            project,
            session,
            requests,
            embedder_key: format!("{model}|768"),
            model,
        };
        fixture
            .embedder(&fixture.embedder_key, &fixture.model, record)
            .await?;
        for turn in 0..TURNS {
            fixture
                .turn_vector(turn, &fixture.embedder_key, &axis(turn))
                .await?;
        }
        Ok(fixture)
    }

    pub async fn turn_on_another_model(&self, turn: usize) -> anyhow::Result<()> {
        let other = format!("another-{}", self.model);
        self.embedder(&other, &other, "retired").await?;
        self.turn_vector(turn, &other, &axis(OTHER_AXIS)).await
    }

    fn request(&self, turn: usize) -> anyhow::Result<i64> {
        self.requests
            .get(turn)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("no turn {turn}"))
    }

    async fn turn_vector(&self, turn: usize, key: &str, vector: &[f32]) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.semantic_items
                    (kind, session_id, operator_turn_id, project_id, source_ref, text, text_chars,
                     embedding, embedder_key, vector_source, builder_version, effective_at)
             SELECT 'turn_prompt', t.session_id, t.id, $2, 'memory.operator_turns:' || t.id,
                    'fix it', 6, $3::real[]::vector, $4, 'embedded', 'test', t.created_at
               FROM memory.operator_turns t WHERE t.start_request_id = $1",
        )
        .bind(self.request(turn)?)
        .bind(self.project)
        .bind(vector)
        .bind(key)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    async fn embedder(&self, key: &str, model: &str, status: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.semantic_embedders
                    (embedder_key, model, dim, chunk_max_chars, prefix_version, urls_seen,
                     canary_version, canary_vectors, status)
             VALUES ($1, $2, 768, 1024, 'doc-prefix-v1', '{}', 'v1', '{}'::jsonb, $3)",
        )
        .bind(key)
        .bind(model)
        .bind(status)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    pub async fn lesson(&self, text: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
             SELECT $1, k.id, $2, s.id
               FROM memory.lesson_kinds k, memory.lesson_stages s
              WHERE k.code = 'correction' AND s.code = 'daily'
             RETURNING id",
        )
        .bind(self.project)
        .bind(text)
        .fetch_one(self.handle.pool())
        .await?)
    }

    pub async fn judged(
        &self,
        lesson: i64,
        turn: usize,
        verdict: &str,
        hand: Option<&str>,
    ) -> anyhow::Result<()> {
        self.judged_times(lesson, turn, (verdict, hand), 1).await
    }

    pub async fn judged_times(
        &self,
        lesson: i64,
        turn: usize,
        verdict: (&str, Option<&str>),
        times: i32,
    ) -> anyhow::Result<()> {
        self.supplied_and_judged(lesson, turn, verdict, times, "proxy")
            .await
    }

    pub async fn judged_in_rules_file(
        &self,
        lesson: i64,
        turn: usize,
        verdict: &str,
    ) -> anyhow::Result<()> {
        self.supplied_and_judged(lesson, turn, (verdict, None), 1, "standing")
            .await
    }

    pub async fn rewritten(
        &self,
        lesson: i64,
        text: &str,
        decided_by: &str,
    ) -> anyhow::Result<i64> {
        let rules = [RewrittenRule {
            text: text.to_owned(),
            embedding: None,
        }];
        let rewrite = ShapeRewrite {
            lesson_id: lesson,
            rules: &rules,
            model: "test",
            original_chars: text.len(),
            rationale: "test",
        };
        let terms = Terms {
            decided_by,
            detector: "test",
            revision: None,
            keeps_delivery: false,
        };
        let mut tx = self.handle.pool().begin().await?;
        let ids = rewrite_on(&mut tx, &rewrite, &terms).await?;
        tx.commit().await?;
        ids.and_then(|ids| ids.first().copied())
            .ok_or_else(|| anyhow::anyhow!("lesson {lesson} was not rewritten"))
    }

    pub async fn taken_out_of_rules_file(&self, lesson: i64) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.lesson_routes
                    (lesson_id, project_id, route, revision, prompt_only_at)
             VALUES ($1, $2, 'injection', 1, now())",
        )
        .bind(lesson)
        .bind(self.project)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    pub async fn received(&self, lesson: i64, turn: usize, verdict: &str) -> anyhow::Result<i64> {
        self.received_on(lesson, turn, verdict, "tether").await
    }

    pub async fn received_on(
        &self,
        lesson: i64,
        turn: usize,
        verdict: &str,
        route: &str,
    ) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "WITH item AS (
                 INSERT INTO memory.supplied_items
                        (session_id, request_id, item_kind, lesson_id, route, item_text, supplied_at)
                 SELECT s.id, $2, 'lesson', l.id, $5, l.text, now() - interval '2 hours'
                   FROM sessions.sessions s, memory.lessons l
                  WHERE s.session_uuid = $1 AND l.id = $3
                 RETURNING id, supplied_at)
             INSERT INTO decisions.lesson_receipts
                    (supplied_item_id, revision, verdict, unsettled, applicable, both_ways,
                     available_at,
                     writer, source, source_key, exposed_at)
             SELECT id, 1, nullif($4, 'applied'),
                    CASE WHEN $4 = 'applied' THEN 'adherence_unknown' END, $4 <> 'not_applicable', true,
                    now() - interval '1 hour', 'session', 'lesson_action_v1', 'tool:' || id,
                    supplied_at
               FROM item
             RETURNING supplied_item_id",
        )
        .bind(self.session)
        .bind(self.request(turn)?)
        .bind(lesson)
        .bind(verdict)
        .bind(route)
        .fetch_one(self.handle.pool())
        .await?)
    }

    pub async fn checked_by_hand(&self, item: i64, verdict: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.supplied_item_verdicts
                    (supplied_item_id, verdict, rationale, model, input_text, hand_verdict,
                     hand_checked_by, hand_checked_at)
             VALUES ($1, 'ignored', 'test', 'claude/sonnet', '', $2, 'operator',
                     now() - interval '30 minutes')",
        )
        .bind(item)
        .bind(verdict)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    pub async fn database_now(&self) -> anyhow::Result<chrono::DateTime<chrono::Utc>> {
        Ok(sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(self.handle.pool())
            .await?)
    }

    pub async fn rebuilt(&self) -> anyhow::Result<Evidence> {
        let lessons = self.handle.lessons();
        let known_at = self.database_now().await?;
        let evidence = lessons
            .selection_evidence(known_at, (&self.embedder_key, &self.model))
            .await?;
        lessons
            .replace_lesson_receipt_records(
                &records_at(&evidence, known_at),
                known_at,
                &self.model,
                &evidence.basis,
            )
            .await?;
        Ok(evidence)
    }

    async fn supplied_and_judged(
        &self,
        lesson: i64,
        turn: usize,
        (verdict, hand): (&str, Option<&str>),
        times: i32,
        route: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "WITH item AS (
                 INSERT INTO memory.supplied_items
                        (session_id, request_id, item_kind, lesson_id, route, item_text)
                 SELECT s.id, $2, 'lesson', $3, $7, 'a lesson'
                   FROM sessions.sessions s, generate_series(1, $6)
                  WHERE s.session_uuid = $1
                 RETURNING id)
             INSERT INTO memory.supplied_item_verdicts
                    (supplied_item_id, verdict, rationale, model, input_text, hand_verdict,
                     hand_checked_by, hand_checked_at)
             SELECT id, $4, 'test', 'test', '', $5, 'test', CASE WHEN $5 IS NOT NULL THEN now() END
               FROM item",
        )
        .bind(self.session)
        .bind(self.request(turn)?)
        .bind(lesson)
        .bind(verdict)
        .bind(hand)
        .bind(times)
        .bind(route)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }
}
