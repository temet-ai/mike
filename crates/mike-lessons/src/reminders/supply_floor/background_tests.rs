use std::time::Duration;

use serde_json::{Value, json};

use super::super::{Candidate, Context, POINT, apply, decided, rows_tests};
use crate::api::test_support::BlockedModel;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::settings::SettingsOverlay;
use crate::store::persistence::test_support::{TestDb, acquire_ephemeral_db};

async fn deferred_fallback(mode: DecisionMode, status: u16, body: Value) -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test DB required"))?;
    let persist = db.persist().await?;
    let server = BlockedModel::start(status, body).await?;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.base.clone()),
        None,
    )?;
    let decider = Decider::with_mode(&client, &persist, &SettingsOverlay::default(), POINT, mode)
        .ok_or_else(|| anyhow::anyhow!("no decider"))?;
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
        },
        Candidate {
            id: 2,
            kind: "correction",
            text: "never cargo clean",
            situational: false,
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
    let db = TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test DB required"))?
        .acquire()
        .await?;
    let persist = db.persist().await?;
    let answer = rows_tests::reply_with_situations(&[(1, 0.9, Some(0.9))]);
    let server = BlockedModel::start(200, answer).await?;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.base.clone()),
        None,
    )?;
    let overlay = SettingsOverlay::default();
    let decider = Decider::with_mode(&client, &persist, &overlay, POINT, DecisionMode::On)
        .ok_or_else(|| anyhow::anyhow!("no decider"))?;
    let session = rows_tests::ready_session(&persist).await?;
    let lesson = [Candidate {
        id: 1,
        kind: "correction",
        text: "On a release build, check the packaged binary",
        situational: true,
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
    server.started().await;
    assert!(apply(&decider, &second, &lesson).await.is_empty());
    server.release();
    rows_tests::wait_background(&session).await?;
    assert!(
        apply(&decider, &second, &lesson).await.is_empty(),
        "the answer was about the first prompt"
    );
    server.started().await;
    server.release();
    rows_tests::wait_background(&session).await?;
    assert_eq!(server.calls(), 2, "the second prompt is asked about itself");
    assert_eq!(apply(&decider, &second, &lesson).await, [1]);
    Ok(())
}
