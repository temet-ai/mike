use super::world::World;
use crate::project_review::assessment::Decision;
use crate::project_review::prompt::Answer;
use crate::project_review::review::{Desk, Outcome, Reviewer, Unanswered};
use crate::project_review::test_support::{
    Local, boot, claim, decide_all, make_due, no_embedder, review_once,
};
use crate::store::persistence::PersistHandle;

struct LosesItsClaim<'a> {
    persist: &'a PersistHandle,
}

impl Reviewer for LosesItsClaim<'_> {
    fn model(&self) -> &str {
        "late"
    }

    async fn ask(&self, user: &str) -> Result<Answer, Unanswered> {
        sqlx::query("UPDATE state.project_work SET expires_at = now() - interval '1 second'")
            .execute(self.persist.pool())
            .await
            .map_err(|error| Unanswered::Failed(error.to_string()))?;
        let mut answer = decide_all(user, Decision::Watch);
        answer.lessons[0].question = "Was this saved?".to_owned();
        Ok(answer)
    }
}

const STATE: &str = "SELECT jsonb_build_object(
    'work', (SELECT jsonb_agg(to_jsonb(w) - 'expires_at') FROM state.project_work w),
    'versions', (SELECT jsonb_agg(to_jsonb(c) ORDER BY c.id) FROM state.actor_checkpoints c),
    'questions', (SELECT jsonb_agg(to_jsonb(q)) FROM state.project_review_questions q))::text";

#[tokio::test]
async fn a_review_survives_a_restart_and_rejects_a_lost_claim() -> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/moves").await?;
    let lesson = w.lesson(project, "Run the narrow test first.").await?;
    w.judged((project, lesson), "ignored", 20, 900).await?;
    w.local.next(|user| Ok(decide_all(user, Decision::Watch)));
    w.accepted(project).await?;
    let first = w.saved(project).await?;
    w.judged((project, lesson), "ignored", 20, 800).await?;

    let restarted = w.db.persist().await?;
    make_due(&restarted, project).await?;
    let embedding = no_embedder();
    let held = claim(&restarted, w.executor)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the project was not claimed"))?;
    let desk = Desk {
        persist: &restarted,
        embedding: &embedding,
        max_chars: 500,
    };
    let before: String = sqlx::query_scalar(STATE)
        .fetch_one(w.persist.pool())
        .await?;
    let late = LosesItsClaim {
        persist: &restarted,
    };
    assert_eq!(desk.review(&held, &late).await?, Outcome::Dropped);
    let after: String = sqlx::query_scalar(STATE)
        .fetch_one(w.persist.pool())
        .await?;
    assert_eq!(before, after);

    let elsewhere = boot(&restarted).await?;
    let local = Local::default();
    let (reviewed, outcome) = review_once(&restarted, elsewhere, &embedding, &local).await?;
    assert_eq!(reviewed, project);
    assert!(matches!(outcome, Outcome::Accepted(a) if a.version == 2));
    assert!(local.last().contains(&first.render()));
    assert!(!first.render().is_empty());
    assert_eq!(
        desk.review(&held, &Local::default()).await?,
        Outcome::Dropped
    );
    restarted.pool().close().await;
    w.finish().await
}
