use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Fixture, OTHER_SESSION, fixture, seed_verdict, unit_embedding};
use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::lesson_proposer::decider_stub::{Bench, StubDecider, noul, pick, refusal};
use crate::lesson_proposer::dedupe::Embedded;
use crate::lesson_proposer::{
    ProposedLesson, ProposerReport, WriteOutcome, replay, shape_pass, write,
};
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const SHORT_CORRECTION: &str = "use uv, not pip";

async fn save_proposals(fx: &Fixture) -> anyhow::Result<Vec<SavedProposal>> {
    sqlx::query(
        "UPDATE requests.requests SET human_prompt = $1
          WHERE id IN (SELECT next_genuine_request_id FROM memory.turn_facts)",
    )
    .bind(SHORT_CORRECTION)
    .execute(fx.handle.pool())
    .await?;
    let since = chrono::Utc::now() - chrono::Duration::days(1);
    let candidates = fx
        .handle
        .lessons()
        .select_correction_candidates(since, 10)
        .await?;
    let mut proposals = Vec::new();
    for candidate in candidates {
        assert_eq!(
            candidate.correcting_message.as_deref(),
            Some(SHORT_CORRECTION)
        );
        let saved = SavedProposal {
            candidate,
            proposed: ProposedLesson {
                rule: "Install Python packages with uv, never with pip".to_owned(),
                kind: "correction".to_owned(),
                generalises: true,
                reason: "a standing choice of tool".to_owned(),
            },
            similar: json!([]),
            model: "test-model".to_owned(),
            cost_usd: None,
            generation_id: None,
        };
        fx.handle.lessons().save_lesson_proposal(&saved).await?;
        proposals.push(saved);
    }
    Ok(proposals)
}

async fn job(fx: &Fixture) -> anyhow::Result<(String, i32)> {
    Ok(sqlx::query_as(
        "SELECT status, retry_count FROM memory.lesson_proposal_jobs WHERE verdict_id = $1",
    )
    .bind(fx.verdict_id)
    .fetch_one(fx.handle.pool())
    .await?)
}

async fn judged_lessons(fx: &Fixture) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT l.text FROM memory.lesson_proposal_evidence e
           LEFT JOIN memory.lessons l ON l.id = e.lesson_id
          WHERE e.verdict_id = $1",
    )
    .bind(fx.verdict_id)
    .fetch_all(fx.handle.pool())
    .await?)
}

async fn embedder() -> (MockServer, EmbeddingService) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": [{ "embedding": unit_embedding() }] })),
        )
        .mount(&server)
        .await;
    let service = EmbeddingService::new(&EmbeddingConfig {
        enabled: true,
        url: server.uri(),
        model: "test-embedder".to_owned(),
        ..EmbeddingConfig::default()
    });
    (server, service)
}

#[tokio::test]
async fn prod_detect_without_an_answer_keeps_the_short_correction_queued_until_one_comes()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    save_proposals(&fx).await?;
    let decider = StubDecider::failing().await;
    let mut bench = Bench::new(decider.env(&fx.handle)?)?;
    let (_server, embedding) = embedder().await;
    bench.embedding = embedding;

    let mut report = ProposerReport::default();
    replay::retry_pending(&bench.deps(), &mut report).await;

    assert_eq!(
        (report.awaiting_answer, report.errors),
        (1, 0),
        "{report:?}"
    );
    assert_eq!(job(&fx).await?, ("awaiting_embedding".to_owned(), 0));
    assert!(judged_lessons(&fx).await?.is_empty());
    assert_eq!(
        fx.handle
            .lessons()
            .pending_lesson_proposals(10)
            .await?
            .len(),
        1
    );

    decider
        .now_answers(|key, _| match key {
            "home" => pick("memory"),
            _ => noul(0.05),
        })
        .await;
    let mut report = ProposerReport::default();
    replay::retry_pending(&bench.deps(), &mut report).await;

    assert_eq!((report.created, report.errors), (1, 0), "{report:?}");
    assert_eq!(job(&fx).await?.0, "applied");
    assert_eq!(
        judged_lessons(&fx).await?,
        vec!["Install Python packages with uv, never with pip"]
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn prod_detect_unanswered_proposal_goes_behind_the_ones_that_wait() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    seed_verdict(
        &fx.handle,
        OTHER_SESSION,
        fx.project_id,
        0.9,
        "resolved",
        true,
    )
    .await?;
    let proposals = save_proposals(&fx).await?;
    let [first, second] = proposals.as_slice() else {
        anyhow::bail!("two proposals expected, got {}", proposals.len());
    };
    let decider = StubDecider::failing().await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    let outcome = replay::apply_saved(&bench.deps(), first)
        .await
        .map_err(anyhow::Error::msg)?;

    assert_eq!(outcome, WriteOutcome::AwaitingAnswer);
    let order: Vec<_> = fx
        .handle
        .lessons()
        .pending_lesson_proposals(10)
        .await?
        .into_iter()
        .map(|saved| saved.candidate.source)
        .collect();
    assert_eq!(
        order,
        vec![
            second.candidate.source.clone(),
            first.candidate.source.clone()
        ]
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn prod_detect_switched_off_keeps_the_length_rule() -> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    save_proposals(&fx).await?;
    let decider = StubDecider::failing().await;
    let bench = Bench::new(decider.env_in_mode(&fx.handle, "off")?)?;

    let mut report = ProposerReport::default();
    replay::retry_pending(&bench.deps(), &mut report).await;

    assert_eq!(report.evidence_only, 1, "{report:?}");
    assert_eq!(job(&fx).await?.0, "rejected");
    assert_eq!(decider.calls().await, 0);
    fx.db.cleanup().await
}

async fn make_due(fx: &Fixture) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.lesson_proposal_jobs SET next_attempt_at = now()")
        .execute(fx.handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn prod_detect_refused_waits_longer_each_time_and_ends_with_the_length_rule()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    save_proposals(&fx).await?;
    let decider = StubDecider::answering(|_, _| refusal()).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    for refused in 1..5 {
        let mut report = ProposerReport::default();
        replay::retry_pending(&bench.deps(), &mut report).await;
        assert_eq!(report.awaiting_answer, 1, "{report:?}");
        assert_eq!(job(&fx).await?, ("awaiting_embedding".to_owned(), refused));
        let due = fx.handle.lessons().pending_lesson_proposals(10).await?;
        assert!(due.is_empty());
        make_due(&fx).await?;
    }
    let mut report = ProposerReport::default();
    replay::retry_pending(&bench.deps(), &mut report).await;

    assert_eq!(report.evidence_only, 1, "{report:?}");
    assert_eq!(job(&fx).await?.0, "rejected");
    assert_eq!(decider.calls().await, 5);
    fx.db.cleanup().await
}

#[tokio::test]
async fn judged_lesson_worded_like_a_status_waits_for_the_shape_answer_before_promotion()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let mut proposals = save_proposals(&fx).await?;
    let mut saved = proposals.remove(0);
    saved.proposed.rule = "Committed migrations are never edited.".to_owned();
    let decider = StubDecider::failing().await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;
    let deps = bench.deps();
    let embedded = Embedded {
        vector: unit_embedding(),
        model: "test-embedder".to_owned(),
    };
    let decision = write::Decision {
        prod: false,
        candidate: &saved.candidate,
        proposed: &saved.proposed,
        embedding: Some(&embedded),
        verdict: None,
        model: &saved.model,
        cost_usd: None,
        generation_id: None,
        similar: &saved.similar,
    };

    let outcome = write::decide(&fx.handle, deps.settings, deps.decisions, &decision).await?;

    let WriteOutcome::Created {
        lesson_id,
        promoted,
    } = outcome
    else {
        anyhow::bail!("a lesson expected, got {outcome:?}");
    };
    assert!(!promoted);
    assert_eq!(fx.handle.lessons().shape_finding(lesson_id).await?, None);
    shape_pass::run_pass(&deps).await;
    assert_eq!(write::promote_waiting(&fx.handle, deps.settings).await?, 0);

    decider.now_answers(|_, _| noul(0.9)).await;
    shape_pass::run_pass(&deps).await;
    assert_eq!(write::promote_waiting(&fx.handle, deps.settings).await?, 1);
    fx.db.cleanup().await
}
