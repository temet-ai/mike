use std::time::Duration;

use serde_json::json;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::world::World;
use crate::lesson_proposer::{ProposerDeps, ProposerSettings};
use crate::llm::limiter::CallLimiter;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::project_review::review::{Desk, ModelReviewer, Outcome};
use crate::project_review::test_support::{claim, make_due, only_guessed, verdicts_in};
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
async fn only_receipts_reach_a_review_and_no_verdict_of_a_model_or_check_by_hand()
-> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/receipts").await?;
    let lesson = w
        .lesson(project, "Never run the whole test suite before a push.")
        .await?;
    let settled = w.judged((project, lesson), "ignored", 3, 30).await?;
    for (model, by_hand) in [
        ("local/qwen3-4b-decisions-2", None),
        ("claude/sonnet", None),
        ("typesafe/jev-1", None),
        ("test-model", None),
        ("claude/sonnet", Some("ignored")),
    ] {
        let guessed = w.judged((project, lesson), "ignored", 20, 25).await?;
        only_guessed(&w.persist, &guessed, model, by_hand).await?;
        assert_eq!(w.waiting(project).await?, 3, "{model} {by_hand:?}");
    }
    make_due(&w.persist, project).await?;
    let claimed = claim(&w.persist, w.executor).await?;
    assert!(claimed.is_none(), "guesses make no review due");

    sqlx::query(
        "INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text, hand_verdict,
                 hand_checked_by, hand_checked_at)
         SELECT id, 'used', 'a guess', 'claude/sonnet', '',
                CASE WHEN id = $2 THEN 'used' END, CASE WHEN id = $2 THEN 'someone' END,
                CASE WHEN id = $2 THEN now() END
           FROM unnest($1::bigint[]) AS s(id)",
    )
    .bind(&settled)
    .bind(settled[0])
    .execute(w.persist.pool())
    .await?;
    let left_out = "a receipt that a check by hand contradicts is not read";
    assert_eq!(w.waiting(project).await?, 2, "{left_out}");

    w.judged((project, lesson), "not_applicable", 20, 15)
        .await?;
    w.accepted(project).await?;
    let request = w.local.last();
    assert_eq!(verdicts_in(&request).len(), 22);
    let counts = "judged 22, used 0, corrected 0, ignored 2, not applicable 20";
    assert!(request.contains(counts), "{request}");
    let why = "The lesson forbids cargo test --workspace, and the session ran it after that.";
    assert!(request.contains(why) && !request.contains("a guess"));
    assert_a_first_review_reads_ninety_days(&w).await?;
    w.finish().await
}

async fn assert_a_first_review_reads_ninety_days(w: &World) -> anyhow::Result<()> {
    const DAY: i32 = 24 * 60;
    let project = w.project("/review/rare").await?;
    let lesson = w.lesson(project, "Tag the image before a push.").await?;
    for (sessions, days) in [(5, 100), (12, 60), (8, 20)] {
        w.judged((project, lesson), "not_applicable", sessions, days * DAY)
            .await?;
    }
    assert_eq!(w.waiting(project).await?, 20);
    w.accepted(project).await?;
    let request = w.local.last();
    assert_eq!(verdicts_in(&request).len(), 20);
    assert!(
        request.contains("By session: judged 25, used 0"),
        "every session counts, however long ago: {request}"
    );
    Ok(())
}
