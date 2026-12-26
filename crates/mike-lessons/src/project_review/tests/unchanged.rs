use std::time::Duration;

use serde_json::json;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::world::World;
use crate::lesson_proposer::{ProposerDeps, ProposerSettings};
use crate::llm::limiter::CallLimiter;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::project_review::review::{Desk, ModelReviewer, Outcome};
use crate::project_review::test_support::{claim, make_due};
use crate::semantic::SemanticConfig;

fn client(server: &MockServer) -> anyhow::Result<OpenRouterClient> {
    let limiter = CallLimiter::new(100, Duration::from_secs(60), 100, Duration::from_secs(3600));
    Ok(OpenRouterClient::new_with_limiter(
        "test-key".to_owned(),
        "test-model".to_owned(),
        Some(server.uri()),
        Some(Duration::from_secs(2)),
        std::sync::Arc::new(limiter),
    )?
    .with_role(LlmRole::LessonProposer))
}

async fn review_with_the_model(
    w: &World,
    server: &MockServer,
    project: i64,
    calls_a_day: i64,
) -> anyhow::Result<Option<Outcome>> {
    make_due(&w.persist, project).await?;
    let Some(claim) = claim(&w.persist, w.executor).await? else {
        return Ok(None);
    };
    let settings = ProposerSettings {
        maintenance_max_per_day: calls_a_day,
        ..ProposerSettings::default()
    };
    let deps = ProposerDeps {
        persist: &w.persist,
        llm: &client(server)?,
        embedding: &w.embedding,
        semantic: &SemanticConfig::default(),
        settings: &settings,
        decisions: None,
    };
    let desk = Desk {
        persist: &w.persist,
        embedding: &w.embedding,
        max_chars: 500,
    };
    Ok(Some(
        desk.review(&claim, &ModelReviewer { deps: &deps }).await?,
    ))
}

#[tokio::test]
async fn unchanged_evidence_makes_no_call() -> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/unchanged").await?;
    let lesson = w.lesson(project, "Run the narrow test first.").await?;
    w.judged((project, lesson), "not_applicable", 30, 900)
        .await?;
    let server = MockServer::start().await;
    let answer = json!({"lessons": [{"lesson": lesson, "decision": "keep", "evidence": [],
        "reason": "", "text": "", "question": "", "waits_for": ""}],
        "answered": [], "standing": [], "findings": []});
    Mock::given(wiremock::matchers::method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": answer.to_string()}}]})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let refused = review_with_the_model(&w, &server, project, 0).await?;
    assert!(matches!(refused, Some(Outcome::Refused(_))), "{refused:?}");
    let state = "SELECT attempts::int8 FROM state.project_work";
    assert_eq!(w.count(state).await?, 0);
    assert_eq!(w.waiting(project).await?, 30);
    let noted =
        "SELECT count(*) FROM memory.lesson_maintenance_refusals WHERE pass = 'project_review'";
    assert_eq!(w.count(noted).await?, 1);

    let reviewed = review_with_the_model(&w, &server, project, 5).await?;
    assert!(
        matches!(reviewed, Some(Outcome::Accepted(_))),
        "{reviewed:?}"
    );
    let none = review_with_the_model(&w, &server, project, 5).await?;
    assert_eq!(none, None, "there is no new verdict");

    w.judged((project, lesson), "ignored", 25, 800).await?;
    let passed = review_with_the_model(&w, &server, project, 5).await?;
    assert_eq!(passed, Some(Outcome::NothingToAsk { verdicts: 25 }));
    assert_eq!(w.waiting(project).await?, 0);
    assert_eq!(w.saved(project).await?.version, 1);
    assert_eq!(w.due_in_hours(project).await?, 0);
    server.verify().await;
    w.finish().await
}

#[tokio::test]
async fn a_review_does_not_wait_for_verdicts_by_our_own_model() -> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("ours").await?;
    let lesson = w
        .lesson(project, "Drain the queue before a restart.")
        .await?;
    w.judged((project, lesson), "ignored", 3, 30).await?;
    let ours = w.judged((project, lesson), "ignored", 2, 20).await?;
    sqlx::query(
        "UPDATE memory.supplied_item_verdicts SET model = 'local/qwen3-4b-decisions-2'
          WHERE supplied_item_id = ANY($1)",
    )
    .bind(&ours)
    .execute(w.persist.pool())
    .await?;
    assert_eq!(w.waiting(project).await?, 3);
    w.finish().await
}
