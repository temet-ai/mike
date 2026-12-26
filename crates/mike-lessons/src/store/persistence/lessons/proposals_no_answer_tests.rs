use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

use super::{Fixture, OTHER_SESSION, fixture, seed_verdict, unit_embedding};
use crate::lesson_proposer::decider_stub::{
    Bench, StubDecider, embedder, let_the_wait_after_unusable_answers_pass, noul, pick, refusal,
};
use crate::lesson_proposer::dedupe::Embedded;
use crate::lesson_proposer::{
    ProposedLesson, ProposerReport, WriteOutcome, replay, shape_pass, write,
};
use crate::llm::decisions::trace;
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{NARRATED_ANSWER, NARRATED_TEXT, narrate_turn};

const SHORT_CORRECTION: &str = "use uv, not pip";

async fn save_proposals(fx: &Fixture) -> anyhow::Result<Vec<SavedProposal>> {
    sqlx::query(
        "UPDATE requests.requests SET human_prompt = $1
          WHERE id IN (SELECT next_genuine_request_id FROM memory.turn_facts)",
    )
    .bind(SHORT_CORRECTION)
    .execute(fx.handle.pool())
    .await?;
    save_candidates(fx).await
}

async fn next_message_is(fx: &Fixture, message: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE requests.requests SET human_prompt = $2
          WHERE id = (SELECT next_genuine_request_id FROM memory.turn_facts
                       WHERE operator_turn_id = $1)",
    )
    .bind(fx.turn_id)
    .bind(message)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn save_candidates(fx: &Fixture) -> anyhow::Result<Vec<SavedProposal>> {
    let since = chrono::Utc::now() - chrono::Duration::days(1);
    let candidates = fx
        .handle
        .lessons()
        .select_correction_candidates(since, 10)
        .await?;
    let mut proposals = Vec::new();
    for candidate in candidates {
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

async fn used_nudge_answers(fx: &Fixture) -> anyhow::Result<Vec<(String, Option<String>)>> {
    trace::settled(&fx.handle).await;
    Ok(sqlx::query_as(
        "SELECT destination, receipt FROM decisions.effects
          WHERE consumer = 'lesson_proposer' AND status = 'delivered'",
    )
    .fetch_all(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn prod_detect_without_an_answer_keeps_the_short_correction_queued_until_one_comes()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    narrate_turn(fx.handle.pool(), fx.turn_id).await?;
    let proposals = save_proposals(&fx).await?;
    assert_eq!(
        proposals[0].candidate.final_assistant_text.as_deref(),
        Some(NARRATED_TEXT),
        "the saved proposal keeps all text for the lesson prompt"
    );
    let decider = StubDecider::failing().await;
    let mut bench = Bench::new(decider.env(&fx.handle)?)?;
    let (_server, embedding) = embedder(unit_embedding()).await;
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
    assert!(used_nudge_answers(&fx).await?.is_empty());
    assert_eq!(
        fx.handle
            .lessons()
            .pending_lesson_proposals(10)
            .await?
            .len(),
        1
    );

    let replies: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = Arc::clone(&replies);
    decider
        .now_answers(move |key, state| {
            if key == "only_nudge" {
                seen.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(state["previous_reply_tail"].clone());
            }
            match key {
                "home" => pick("memory"),
                _ => noul(0.05),
            }
        })
        .await;
    let mut report = ProposerReport::default();
    replay::retry_pending(&bench.deps(), &mut report).await;

    assert_eq!((report.created, report.errors), (1, 0), "{report:?}");
    let replies = replies
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(
        replies,
        [json!(NARRATED_ANSWER)],
        "the question gets the closing reply, not what was said between tool calls"
    );
    assert_eq!(job(&fx).await?.0, "applied");
    assert_eq!(
        judged_lessons(&fx).await?,
        vec!["Install Python packages with uv, never with pip"]
    );
    assert_eq!(
        used_nudge_answers(&fx).await?,
        [(
            format!("turn:{}/keep", fx.turn_id),
            Some(format!("lesson_proposal:{}", fx.verdict_id))
        )]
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
async fn prod_detect_switched_off_drops_a_listed_nudge_and_keeps_a_short_correction()
-> anyhow::Result<()> {
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    let project = fx.project_id;
    seed_verdict(&fx.handle, OTHER_SESSION, project, 0.9, "resolved", true).await?;
    next_message_is(&fx, "continue").await?;
    assert_eq!(save_candidates(&fx).await?.len(), 2);
    let decider = StubDecider::failing().await;
    let bench = Bench::new(decider.env_in_mode(&fx.handle, "off")?)?;

    let mut report = ProposerReport::default();
    replay::retry_pending(&bench.deps(), &mut report).await;

    assert_eq!(
        (report.evidence_only, report.awaiting_embedding),
        (1, 1),
        "{report:?}"
    );
    assert_eq!(job(&fx).await?.0, "rejected");
    assert_eq!(decider.calls().await, 0);
    fx.db.cleanup().await
}

async fn retry(bench: &Bench) -> ProposerReport {
    let mut report = ProposerReport::default();
    replay::retry_pending(&bench.deps(), &mut report).await;
    assert_eq!(report.errors, 0, "{report:?}");
    report
}

#[tokio::test]
async fn prod_detect_refused_for_three_days_goes_on_with_a_short_correction() -> anyhow::Result<()>
{
    let Some(fx) = fixture(0.9, "resolved", true).await? else {
        return Ok(());
    };
    save_proposals(&fx).await?;
    let decider = StubDecider::answering(|_, _| refusal()).await;
    let bench = Bench::new(decider.env(&fx.handle)?)?;

    for day in 1..=3 {
        assert_eq!(retry(&bench).await.awaiting_answer, 1);
        assert_eq!(decider.calls().await, day);
        assert_eq!(retry(&bench).await.awaiting_answer, 1);
        assert_eq!(decider.calls().await, day);
        assert_eq!(job(&fx).await?.0, "awaiting_embedding");
        let_the_wait_after_unusable_answers_pass(&fx.handle).await?;
    }

    let report = retry(&bench).await;
    assert_eq!(
        (report.awaiting_answer, report.awaiting_embedding),
        (0, 1),
        "{report:?}"
    );
    assert_eq!(decider.calls().await, 4);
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
