use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, method};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::decider_stub::{Bench, EMBEDDER, StubDecider, embedder, noul};
use super::no_answer_tests::Fixture;
use super::shape_pass;
use crate::llm::OpenRouterClient;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const DATED_RULE: &str = "Since 2026-12-01 deploy with scripts/ship, never by hand.";

impl Fixture {
    async fn lesson_from(&self, source: &str, text: &str) -> anyhow::Result<i64> {
        let id = self.lesson(text).await?;
        sqlx::query(
            "UPDATE memory.lessons l SET source_id = s.id FROM memory.lesson_sources s
              WHERE l.id = $1 AND s.code = $2",
        )
        .bind(id)
        .bind(source)
        .execute(self.handle.pool())
        .await?;
        Ok(id)
    }

    async fn is_archived(&self, id: i64) -> anyhow::Result<bool> {
        Ok(
            sqlx::query_scalar("SELECT archived_at IS NOT NULL FROM memory.lessons WHERE id = $1")
                .bind(id)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }

    async fn claimed(&self) -> anyhow::Result<Vec<i64>> {
        let work = self.handle.lessons().claim_shape_work(10).await?;
        Ok(work.into_iter().map(|work| work.lesson_id).collect())
    }
}

#[tokio::test]
async fn persons_lesson_stays_in_use_when_the_rule_and_the_model_call_it_a_status()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let recorded = fx.lesson(DATED_RULE).await?;
    let approved = fx
        .lesson_from("judge", "Done means the log is empty.")
        .await?;
    fx.handle
        .lessons()
        .approve_lesson_candidate(approved, None, "operator")
        .await?;
    let directive = fx
        .lesson_from("directive", "From 2026-12-20 ask before you push to main.")
        .await?;
    sqlx::query(
        "UPDATE memory.lessons l SET stage_id = s.id FROM memory.lesson_stages s
          WHERE l.id = $1 AND s.code = 'daily'",
    )
    .bind(directive)
    .execute(fx.handle.pool())
    .await?;
    let judged = fx
        .lesson_from("judge", "Merged today, nothing left.")
        .await?;
    let decider = StubDecider::answering(|_, _| noul(0.05)).await;
    let mut bench = Bench::new(decider.env(&fx.handle)?)?;
    bench.settings.maintenance_max_per_day = 0;

    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!(report.kept, 3, "{report:?}");
    for lesson in [recorded, approved, directive] {
        let finding = fx.handle.lessons().shape_finding(lesson).await?;
        assert_eq!(finding.and_then(|f| f.resolution).as_deref(), Some("kept"));
        assert!(!fx.is_archived(lesson).await?);
    }
    assert_eq!(fx.claimed().await?, vec![judged]);
    let injected = fx
        .handle
        .lessons()
        .list_project_injectable_lessons()
        .await?;
    let ids: Vec<i64> = injected.iter().map(|lesson| lesson.id).collect();
    assert!(
        [recorded, approved, directive]
            .iter()
            .all(|id| ids.contains(id)),
        "{ids:?}"
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn judged_lesson_with_a_date_or_a_hash_is_asked_about() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let dated = fx.lesson_from("judge", DATED_RULE).await?;
    let hashed = fx
        .lesson_from(
            "judge",
            "Build from d723bc97ab or later, older ones lose mail.",
        )
        .await?;
    let decider = StubDecider::answering(|_, _| noul(0.9)).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    shape_pass::run_pass(&bench.deps()).await;

    assert_eq!(decider.calls().await, 1);
    for lesson in [dated, hashed] {
        assert_eq!(fx.shape(lesson).await?.as_deref(), Some("rule"));
    }
    assert!(fx.claimed().await?.is_empty());
    fx.db.cleanup().await
}

fn completion(answer: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "choices": [{ "message": { "content": answer.to_string() } }],
    }))
}

async fn models(
    rewrite: Value,
    comparison: Value,
) -> anyhow::Result<(MockServer, OpenRouterClient)> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("## WHY IT WAS FLAGGED"))
        .respond_with(completion(&rewrite))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(completion(&comparison))
        .mount(&server)
        .await;
    let llm = OpenRouterClient::new(
        "sk-test".to_owned(),
        "test-model".to_owned(),
        Some(server.uri()),
        None,
    )?;
    Ok((server, llm))
}

#[tokio::test]
async fn persons_long_lesson_stays_in_use_when_the_rewriter_finds_no_rule() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let long = "Verify every claim against the running system. ".repeat(20);
    let recorded = fx.lesson(&long).await?;
    let judged = fx.lesson_from("judge", &long).await?;
    let decider = StubDecider::answering(|_, _| noul(0.9)).await;
    let mut bench = Bench::new(decider.env(&fx.handle)?)?;
    let (_server, llm) =
        models(json!({ "rules": [], "reason": "no rule in it" }), json!({})).await?;
    bench.llm = llm;

    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.kept, report.failed), (1, 1), "{report:?}");
    let finding = fx.handle.lessons().shape_finding(recorded).await?;
    assert_eq!(finding.and_then(|f| f.resolution).as_deref(), Some("kept"));
    assert!(!fx.is_archived(recorded).await?);
    let finding = fx.handle.lessons().shape_finding(judged).await?;
    assert_eq!(finding.and_then(|f| f.resolution), None);
    let injected = fx
        .handle
        .lessons()
        .list_project_injectable_lessons()
        .await?;
    assert_eq!(
        injected.iter().map(|lesson| lesson.id).collect::<Vec<_>>(),
        vec![recorded]
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn persons_long_lesson_stays_in_use_when_every_rewritten_rule_repeats_another()
-> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let mut vector = vec![0.0; 768];
    vector[0] = 1.0;
    let twin = fx.lesson("Verify a claim before you report it.").await?;
    let long = "Verify every claim against the running system. ".repeat(20);
    let recorded = fx.lesson(&long).await?;
    for lesson in [twin, recorded] {
        fx.handle
            .lessons()
            .seed_daily(lesson, &vector, EMBEDDER)
            .await?;
    }
    let decider = StubDecider::answering(|_, _| noul(0.9)).await;
    let mut bench = Bench::new(decider.env(&fx.handle)?)?;
    let (_models, llm) = models(
        json!({ "rules": ["Check a claim before you report it."], "reason": "one rule" }),
        json!({
            "decisions": [{ "lesson_id": twin, "decision": "skip", "reason": "says the same" }],
            "replacement": "",
        }),
    )
    .await?;
    bench.llm = llm;
    let (_embedder, embedding) = embedder(vector).await;
    bench.embedding = embedding;

    let report = shape_pass::run_pass(&bench.deps()).await;

    assert_eq!((report.kept, report.rewritten), (1, 0), "{report:?}");
    assert!(!fx.is_archived(recorded).await?);
    let finding = fx.handle.lessons().shape_finding(recorded).await?;
    assert_eq!(finding.and_then(|f| f.resolution).as_deref(), Some("kept"));
    fx.db.cleanup().await
}
