use crate::analysis::EmbeddingService;
use crate::project_review::accept::Accepted;
use crate::project_review::assessment::Assessment;
use crate::project_review::review::Outcome;
use crate::project_review::test_support::{
    Judged, Local, boot, judge, lessons, make_due, no_embedder, review_once,
};
use crate::scoped_work::Executor;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_review::last_version;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

pub struct World {
    pub db: TestDbHandle,
    pub persist: PersistHandle,
    pub executor: Executor,
    pub embedding: EmbeddingService,
    pub local: Local,
}

impl World {
    pub async fn new() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let persist = db.persist().await?;
        let executor = boot(&persist).await?;
        Ok(Self {
            db,
            persist,
            executor,
            embedding: no_embedder(),
            local: Local::default(),
        })
    }

    pub async fn project(&self, name: &str) -> anyhow::Result<i64> {
        seed_project(self.persist.pool(), name).await
    }

    pub async fn lesson(&self, project: i64, text: &str) -> anyhow::Result<i64> {
        let ids = lessons(&self.persist, project, &[text.to_owned()]).await?;
        Ok(ids[0])
    }

    pub async fn judged(
        &self,
        (project, lesson): (i64, i64),
        label: &str,
        sessions: i32,
        minutes_ago: i32,
    ) -> anyhow::Result<Vec<i64>> {
        self.judged_each((project, &[lesson]), label, sessions, minutes_ago)
            .await
    }

    pub async fn judged_each(
        &self,
        (project, lessons): (i64, &[i64]),
        label: &str,
        sessions: i32,
        minutes_ago: i32,
    ) -> anyhow::Result<Vec<i64>> {
        let judged = Judged {
            project,
            lessons,
            label,
            sessions,
            minutes_ago,
        };
        judge(&self.persist, judged).await
    }

    pub async fn disputed_by_a_model(&self, items: &[i64]) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.supplied_item_verdicts
                    (supplied_item_id, verdict, rationale, model, input_text, evidence)
             SELECT id, 'came_back', 'a guess', 'claude-judge', '', 'a guessed quote'
               FROM unnest($1::bigint[]) AS i(id)",
        )
        .bind(items)
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    pub async fn checked_by_hand(&self, items: &[i64]) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE memory.supplied_item_verdicts
                SET hand_verdict = verdict, hand_checked_by = 'someone', hand_checked_at = now()
              WHERE supplied_item_id = ANY($1)",
        )
        .bind(items)
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    pub async fn approved_by_the_operator(&self, lesson: i64) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO config.change_log (subject_kind, subject_key, op, new_value, via)
             VALUES ('lesson_decision', $1::bigint::text, 'update',
                     '{\"stage\": \"daily\", \"decided_by\": \"operator\"}', 'mike')",
        )
        .bind(lesson)
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    pub async fn review(&self, project: i64) -> anyhow::Result<Outcome> {
        make_due(&self.persist, project).await?;
        let (reviewed, outcome) =
            review_once(&self.persist, self.executor, &self.embedding, &self.local).await?;
        anyhow::ensure!(reviewed == project, "project {reviewed} was claimed");
        Ok(outcome)
    }

    pub async fn accepted(&self, project: i64) -> anyhow::Result<Accepted> {
        match self.review(project).await? {
            Outcome::Accepted(accepted) => Ok(accepted),
            other => anyhow::bail!("not accepted: {other:?}"),
        }
    }

    pub async fn waiting(&self, project: i64) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM state.project_verdicts_waiting WHERE project_id = $1",
        )
        .bind(project)
        .fetch_one(self.persist.pool())
        .await?)
    }

    pub async fn due_in_hours(&self, project: i64) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT round(extract(epoch FROM due_at - now()) / 3600)::int8 FROM state.project_work
              WHERE project_id = $1 AND purpose = 'memory_review'",
        )
        .bind(project)
        .fetch_one(self.persist.pool())
        .await?)
    }

    pub async fn work(&self, project: i64) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM state.project_work WHERE project_id = $1 AND purpose = 'memory_review'",
        )
        .bind(project)
        .fetch_one(self.persist.pool())
        .await?)
    }

    pub async fn saved(&self, project: i64) -> anyhow::Result<Assessment> {
        let work = self.work(project).await?;
        let mut conn = self.persist.pool().acquire().await?;
        last_version(&mut conn, work)
            .await?
            .ok_or_else(|| anyhow::anyhow!("no review was saved"))
    }

    pub async fn count(&self, sql: &'static str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(sql)
            .fetch_one(self.persist.pool())
            .await?)
    }

    pub async fn finish(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}
