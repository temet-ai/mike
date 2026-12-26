use std::time::Duration;

use serde_json::{Value, json};

use super::super::{Candidate, Context, POINT, apply, decided, rows_tests};
use crate::api::test_support::BlockedModel;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;

async fn deferred_fallback(mode: DecisionMode, status: u16, body: Value) -> anyhow::Result<()> {
    let db = rows_tests::shared_db().await?;
    let persist = db.persist().await?;
    let server = BlockedModel::start(status, body).await?;
    let decider = Decider::with_mode(&persist, &typed_stub::overlay(&server.base), POINT, mode);
    let session = rows_tests::ready_session(&persist).await?;
    let context = Context {
        session: &session,
        request_id: 1,
        text: "editing the parser",
        defer: true,
        ..Context::default()
    };
    let candidates = [
        Candidate {
            id: 1,
            kind: "correction",
            text: "use scripts/cx",
            situational: false,
            topic_line: false,
        },
        Candidate {
            id: 2,
            kind: "correction",
            text: "never cargo clean",
            situational: false,
            topic_line: false,
        },
    ];
    assert_reused(&decider, &context, &candidates, &server).await?;
    db.cleanup().await
}

async fn assert_reused(
    decider: &Decider,
    context: &Context<'_>,
    candidates: &[Candidate<'_>],
    server: &BlockedModel,
) -> anyhow::Result<()> {
    let limit = Duration::from_secs(10);
    assert_pending(decider, context, candidates).await?;
    tokio::time::timeout(limit, server.started()).await?;
    for _ in 0..3 {
        assert_pending(decider, context, candidates).await?;
    }
    assert_eq!(server.calls(), 1);
    server.release();
    tokio::time::timeout(
        limit,
        super::wait_for(context.session, decided::context_of(context.session)),
    )
    .await?;
    for _ in 0..2 {
        assert_eq!(apply(decider, context, candidates).await, vec![1, 2]);
    }
    assert_eq!(server.calls(), 1);
    assert!(!super::super::is_held(context.session, 1));
    assert!(!super::super::is_held(context.session, 2));
    Ok(())
}

async fn assert_pending(
    decider: &Decider,
    context: &Context<'_>,
    candidates: &[Candidate<'_>],
) -> anyhow::Result<()> {
    assert!(
        tokio::time::timeout(Duration::from_secs(10), apply(decider, context, candidates))
            .await?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn deferred_shadow_while_model_blocked_coalesces_and_reuses_fallback() -> anyhow::Result<()> {
    deferred_fallback(
        DecisionMode::Shadow,
        200,
        rows_tests::reply(&[(1, 0.9), (2, 0.2)]),
    )
    .await
}

#[tokio::test]
async fn deferred_error_while_model_blocked_coalesces_and_reuses_fallback() -> anyhow::Result<()> {
    deferred_fallback(
        DecisionMode::On,
        400,
        json!({ "error": "invalid test reply" }),
    )
    .await
}

#[tokio::test]
async fn situation_answer_counts_only_for_its_prompt() -> anyhow::Result<()> {
    let db = rows_tests::shared_db().await?;
    let persist = db.persist().await?;
    let answer = rows_tests::reply_with_situations(&[(1, 0.9, Some(0.9))]);
    let server = BlockedModel::start(200, answer).await?;
    let overlay = typed_stub::overlay(&server.base);
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let session = rows_tests::ready_session(&persist).await?;
    let lesson = [Candidate {
        id: 1,
        kind: "correction",
        text: "On a release build, check the packaged binary",
        situational: true,
        topic_line: false,
    }];
    let asking = |text| Context {
        session: &session,
        request_id: 1,
        text,
        defer: true,
        situations: true,
        ..Context::default()
    };
    let (first, second) = (asking("start the release"), asking("tidy the docs"));

    assert!(apply(&decider, &first, &lesson).await.is_empty());
    tokio::time::timeout(Duration::from_secs(10), server.started()).await?;
    assert!(apply(&decider, &second, &lesson).await.is_empty());
    server.release();
    rows_tests::wait_background(&session).await?;
    assert!(
        apply(&decider, &second, &lesson).await.is_empty(),
        "the answer was about the first prompt"
    );
    tokio::time::timeout(Duration::from_secs(10), server.started()).await?;
    server.release();
    rows_tests::wait_background(&session).await?;
    assert_eq!(server.calls(), 2, "the second prompt is asked about itself");
    assert_eq!(apply(&decider, &second, &lesson).await, [1]);
    Ok(())
}

#[tokio::test]
async fn a_pending_question_about_a_topic_does_not_push_out_one_about_a_lesson()
-> anyhow::Result<()> {
    let db = rows_tests::shared_db().await?;
    let persist = db.persist().await?;
    let server = BlockedModel::start(200, rows_tests::reply(&[(1, 0.9), (2, 0.9)])).await?;
    let overlay = typed_stub::overlay(&server.base);
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let session = rows_tests::ready_session(&persist).await?;
    let candidate = |id, topic_line| Candidate {
        id,
        kind: "correction",
        text: "Check the packaged binary",
        situational: false,
        topic_line,
    };
    let context = Context {
        session: &session,
        request_id: 1,
        text: "start the release",
        defer: true,
        ..Context::default()
    };
    for (id, topic_line) in [(1, true), (2, false)] {
        assert!(
            apply(&decider, &context, &[candidate(id, topic_line)])
                .await
                .is_empty()
        );
        tokio::time::timeout(Duration::from_secs(10), server.started()).await?;
    }
    assert_eq!(server.calls(), 2);
    server.release();
    server.release();
    rows_tests::wait_background(&session).await?;
    assert_eq!(apply(&decider, &context, &[candidate(2, false)]).await, [2]);
    Ok(())
}
