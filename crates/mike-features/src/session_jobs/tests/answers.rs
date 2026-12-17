use super::recovery::{Model, make_due, number, pause};
use super::*;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::noul;
use crate::llm::decisions::record::{DecisionContext, DecisionMode};
use crate::llm::decisions::{DecisionOutcome, DecisionRequest};
use std::collections::BTreeMap;

const STEERER: &str = "openrouter/steerer";

struct Held {
    fx: Fixture,
    model: Model,
    llm: OpenRouterClient,
}

impl Held {
    async fn new() -> anyhow::Result<Self> {
        let fx = Fixture::new().await?;
        let (sid, _) = fx.session("interactive").await?;
        fx.enqueue(sid, 1).await?;
        let model = Model::start().await;
        let llm = model.client(&fx.persist, LlmRole::Steerer).await?;
        Ok(Self { fx, model, llm })
    }

    async fn refuse(&self) {
        let error = LlmError::RateLimited { limit: 30 };
        execution::refused(&error, Provider::OpenRouter, LlmRole::Steerer).await;
    }

    async fn finish(&self, job: &Input, outcome: Completion) -> anyhow::Result<Input> {
        assert!(job.finish(&self.fx.persist, outcome).await?);
        pause(&self.fx.persist, "openrouter", 0.0).await?;
        pause(&self.fx.persist, STEERER, 0.0).await?;
        make_due(&self.fx.persist, job).await?;
        self.fx.take().await
    }
}

async fn decided(llm: &OpenRouterClient) -> DecisionOutcome {
    let request = DecisionRequest {
        model: "test/model".to_owned(),
        state: serde_json::json!({"ending": "done"}),
        questions: BTreeMap::from([("ends".to_owned(), noul("Does it end?", "yes", "no"))]),
    };
    let context = DecisionContext::new("unit_test", DecisionMode::On, "unit_test_v1");
    llm.decide(&request, &context).await
}

#[tokio::test]
async fn a_kept_decision_keeps_its_record() -> anyhow::Result<()> {
    let held = Held::new().await?;
    let db = &held.fx.persist;
    let decider = held.llm.with_decision_store(db.clone());
    let job = held.fx.take().await?;
    let mut first = None;
    let waited = execution::scoped(db, &job, async {
        first = decided(&decider).await.record_id;
        held.refuse().await;
        Completion::Empty
    })
    .await;
    assert!(first.is_some());
    let retry = held.finish(&job, waited).await?;
    let mut again = None;
    let done = execution::scoped(db, &retry, async {
        let outcome = decided(&decider).await;
        assert!(outcome.result.is_ok_and(|r| r.noul("ends") == Some(0.9)));
        again = outcome.record_id;
        Completion::Empty
    })
    .await;
    assert!(matches!(done, Completion::Empty), "{done:?}");
    assert_eq!(again, first);
    assert_eq!(held.model.asked("Does it end?").await, 1);
    held.fx.db.cleanup().await
}

#[tokio::test]
async fn identical_votes_are_kept_apart() -> anyhow::Result<()> {
    let held = Held::new().await?;
    let db = &held.fx.persist;
    let job = held.fx.take().await?;
    let mut votes = Vec::new();
    let waited = execution::scoped(db, &job, async {
        votes.push(number(&held.llm, "block?").await);
        votes.push(number(&held.llm, "block?").await);
        held.refuse().await;
        votes.push(number(&held.llm, "block?").await);
        Completion::Empty
    })
    .await;
    assert_eq!(votes, [Some(1), Some(2), None]);
    let retry = held.finish(&job, waited).await?;
    let mut votes = Vec::new();
    execution::scoped(db, &retry, async {
        for _ in 0..3 {
            votes.push(number(&held.llm, "block?").await);
        }
        Completion::Empty
    })
    .await;
    assert_eq!(votes, [Some(1), Some(2), Some(3)]);
    assert_eq!(held.model.asked("block?").await, 3);
    held.fx.db.cleanup().await
}

#[tokio::test]
async fn a_failed_input_asks_again() -> anyhow::Result<()> {
    let held = Held::new().await?;
    let db = &held.fx.persist;
    let job = held.fx.take().await?;
    let waited = execution::scoped(db, &job, async {
        number(&held.llm, "block?").await;
        held.refuse().await;
        Completion::Empty
    })
    .await;
    let retry = held.finish(&job, waited).await?;
    assert!(retry.answers.is_some());
    let failed = execution::scoped(db, &retry, async {
        assert_eq!(number(&held.llm, "block?").await, Some(1));
        Completion::Failure("unreadable")
    })
    .await;
    assert_eq!(held.model.asked("block?").await, 1);
    let last = held.finish(&retry, failed).await?;
    assert!(last.answers.is_none());
    let done = execution::scoped(db, &last, async {
        assert_eq!(number(&held.llm, "block?").await, Some(2));
        Completion::Empty
    })
    .await;
    assert!(last.finish(db, done).await?);
    held.fx.db.cleanup().await
}

async fn refusal_of(db: &PersistHandle, job: &Input) -> anyhow::Result<(Option<String>, i32)> {
    Ok(
        sqlx::query_as("SELECT refused_by,refusals FROM state.session_inputs WHERE id=$1")
            .bind(job.item)
            .fetch_one(db.pool())
            .await?,
    )
}

#[tokio::test]
async fn a_wait_records_the_resource_and_the_limit() -> anyhow::Result<()> {
    let held = Held::new().await?;
    let db = &held.fx.persist;
    let (other, _) = held.fx.session("interactive").await?;
    let direct = held.fx.take().await?;
    held.fx.enqueue(other, 2).await?;
    let met = held.fx.take().await?;
    let waited = execution::scoped(db, &direct, async {
        held.refuse().await;
        Completion::Empty
    })
    .await;
    assert!(matches!(waited, Completion::Wait("resource_refused", 60)));
    let cause: String =
        sqlx::query_scalar("SELECT cause FROM state.session_resource_pause WHERE resource=$1")
            .bind("openrouter")
            .fetch_one(db.pool())
            .await?;
    assert_eq!(cause, "rate_limit");
    execution::scoped(db, &met, async {
        assert_eq!(number(&held.llm, "block?").await, None);
        Completion::Empty
    })
    .await;
    let named = Some("openrouter: rate_limit".to_owned());
    assert_eq!(refusal_of(db, &direct).await?, (named.clone(), 1));
    assert_eq!(refusal_of(db, &met).await?, (named, 1));
    let again = held.finish(&direct, waited).await?;
    execution::scoped(db, &again, async {
        held.refuse().await;
        Completion::Empty
    })
    .await;
    assert_eq!(refusal_of(db, &again).await?.1, 2);
    held.fx.db.cleanup().await
}
