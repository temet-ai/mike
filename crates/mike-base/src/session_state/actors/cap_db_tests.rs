use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::point::{Decider, noul};
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::llm::openrouter::test_support::{
    TestSink, TestVerdict, client_for, test_schema, valid_response,
};
use crate::llm::side_call::SideCallChain;
use crate::llm::{LlmCallContext, LlmCallOutcome, LlmError, LlmRole, LlmUsageSink};
use crate::settings::SettingsOverlay;
use crate::store::persistence::project_state::fixture::Fixture;

async fn session_row(pool: &sqlx::PgPool, project: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now() - interval '1 hour', now())
         RETURNING id",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(project)
    .fetch_one(pool)
    .await?)
}

async fn seed_calls(pool: &sqlx::PgPool, session_id: i64, calls: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor)
         SELECT 'steerer', 'test/model', 'ok', $1, 'fleet_steerer' FROM generate_series(1, $2)",
    )
    .bind(session_id)
    .bind(calls)
    .execute(pool)
    .await?;
    Ok(())
}

async fn answering_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(valid_response(true)))
        .mount(&server)
        .await;
    server
}

fn one_question() -> BTreeMap<String, crate::llm::decisions::Question> {
    BTreeMap::from([("q".to_owned(), noul("Is it so?", "yes", "no"))])
}

fn refused_with_cap(sink: &TestSink) -> usize {
    sink.recorded()
        .iter()
        .filter(|call| call.outcome == LlmCallOutcome::RefusedSessionCap)
        .count()
}

#[tokio::test]
async fn session_over_cap_gets_no_new_call_from_any_counting_actor() -> anyhow::Result<()> {
    calls::clear();
    let fx = Fixture::new().await?;
    let session = session_row(fx.handle.pool(), fx.sentinel).await?;
    seed_calls(fx.handle.pool(), session, DEFAULT_DAILY_CALL_CAP).await?;
    let views = views_for(&fx.handle, &[session]).await;
    assert_eq!(
        views.get(&session).map(|v| v.calls_24h),
        Some(DEFAULT_DAILY_CALL_CAP)
    );

    let server = answering_server().await;
    let sink = Arc::new(TestSink::default());
    let base = client_for(&server)?.with_usage_sink(sink.clone() as Arc<dyn LlmUsageSink>);
    let decider = Decider::with_mode(
        &base,
        &fx.handle,
        &SettingsOverlay::default(),
        "turn_judge",
        DecisionMode::On,
    )
    .ok_or_else(|| anyhow::anyhow!("no decider"))?;
    let subject = DecisionSubject {
        session_id: Some(session),
        ..DecisionSubject::default()
    };
    let asked = decider
        .ask("q_v1", json!({}), one_question(), subject, json!({}))
        .await;
    assert!(asked.error.is_some_and(|e| e.contains("daily_call_cap")));

    let judge = base
        .with_role(LlmRole::Steerer)
        .with_call_context(LlmCallContext::for_session(Some(session), "fleet_steerer"));
    let refused = judge.verdict::<TestVerdict>("s", "u", test_schema()).await;
    assert!(matches!(refused, Err(LlmError::SessionCapReached { .. })));

    let chain = SideCallChain::new(vec![base.with_role(LlmRole::SideCall)]).with_call_context(
        LlmCallContext::for_session(Some(session), "roster_side_call"),
    );
    let side = chain.verdict::<TestVerdict>("s", "u", test_schema()).await;
    assert!(matches!(side, Err(LlmError::SessionCapReached { .. })));

    assert_eq!(server.received_requests().await.map_or(0, |r| r.len()), 0);
    assert_eq!(refused_with_cap(&sink), 3);
    let views = fx.handle.actor_views(&[session]).await?;
    assert_eq!(
        views.first().map(|view| view.calls_24h),
        Some(DEFAULT_DAILY_CALL_CAP)
    );

    let rejudge = base
        .with_role(LlmRole::SessionJudge)
        .with_call_context(LlmCallContext::for_session(Some(session), "rejudge"));
    let allowed = rejudge
        .verdict::<TestVerdict>("s", "u", test_schema())
        .await;
    assert!(allowed.is_ok(), "{allowed:?}");
    assert_eq!(server.received_requests().await.map_or(0, |r| r.len()), 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn decider_call_record_carries_subject_session_and_point() -> anyhow::Result<()> {
    calls::clear();
    let fx = Fixture::new().await?;
    let session = session_row(fx.handle.pool(), fx.sentinel).await?;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "gen-1", "model": "typesafe/jev-1.14", "provider": "TypeSafe",
            "answers": {"q": {"type": "noul", "noul": 0.8}},
            "usage": {"cost": 0.00001, "input_tokens": 10, "output_tokens": 2}
        })))
        .mount(&server)
        .await;
    let sink = Arc::new(TestSink::default());
    let base = client_for(&server)?.with_usage_sink(sink.clone() as Arc<dyn LlmUsageSink>);
    let decider = Decider::with_mode(
        &base,
        &fx.handle,
        &SettingsOverlay::default(),
        "correction_classifier",
        DecisionMode::On,
    )
    .ok_or_else(|| anyhow::anyhow!("no decider"))?;
    let subject = DecisionSubject {
        session_id: Some(session),
        operator_turn_id: Some(77),
        ..DecisionSubject::default()
    };
    let asked = decider
        .ask("q_v1", json!({}), one_question(), subject, json!({}))
        .await;
    assert!(asked.error.is_none(), "{asked:?}");
    let recorded = sink.recorded();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].session_id, Some(session));
    assert_eq!(recorded[0].operator_turn_id, Some(77));
    assert_eq!(recorded[0].actor, Some("correction_classifier"));
    fx.db.cleanup().await
}

#[tokio::test]
async fn decider_with_policy_skips_print_session_without_call() -> anyhow::Result<()> {
    calls::clear();
    static PRODS: Policy = Policy::new("prod_detect", PEOPLE).within(DAY);
    let fx = Fixture::new().await?;
    let session = session_row(fx.handle.pool(), fx.sentinel).await?;
    sqlx::query("UPDATE sessions.sessions SET kind = 'print', kind_rule = 'path' WHERE id = $1")
        .bind(session)
        .execute(fx.handle.pool())
        .await?;
    let _loaded = views_for(&fx.handle, &[session]).await;
    let server = answering_server().await;
    let sink = Arc::new(TestSink::default());
    let base = client_for(&server)?.with_usage_sink(sink.clone() as Arc<dyn LlmUsageSink>);
    let decider = Decider::with_mode(
        &base,
        &fx.handle,
        &SettingsOverlay::default(),
        "prod_detect",
        DecisionMode::On,
    )
    .ok_or_else(|| anyhow::anyhow!("no decider"))?
    .with_policy(&PRODS);
    let subject = DecisionSubject {
        session_id: Some(session),
        ..DecisionSubject::default()
    };
    let asked = decider
        .ask("q_v1", json!({}), one_question(), subject, json!({}))
        .await;
    assert!(
        asked
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with(crate::llm::decisions::point::SKIPPED_PREFIX)),
        "{asked:?}"
    );
    assert!(sink.recorded().is_empty());
    assert_eq!(server.received_requests().await.map_or(0, |r| r.len()), 0);
    fx.db.cleanup().await
}

#[tokio::test]
async fn side_call_chain_record_carries_session_and_actor() -> anyhow::Result<()> {
    calls::clear();
    let server = answering_server().await;
    let sink = Arc::new(TestSink::default());
    let client = client_for(&server)?
        .with_role(LlmRole::SideCall)
        .with_usage_sink(sink.clone() as Arc<dyn LlmUsageSink>);
    let chain = SideCallChain::new(vec![client])
        .with_call_context(LlmCallContext::for_session(Some(41), "roster_side_call"));
    assert!(
        chain
            .contexts()
            .iter()
            .all(|c| c.session_id == Some(41) && c.actor == Some("roster_side_call"))
    );
    let answered = chain.verdict::<TestVerdict>("s", "u", test_schema()).await;
    assert!(answered.is_ok(), "{answered:?}");
    let recorded = sink.recorded();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].session_id, Some(41));
    assert_eq!(recorded[0].actor, Some("roster_side_call"));
    Ok(())
}

#[test]
fn claude_cli_call_record_carries_session() -> anyhow::Result<()> {
    let sink = Arc::new(TestSink::default());
    let client =
        crate::llm::OpenRouterClient::new(String::new(), "claude/haiku".to_owned(), None, None)?
            .with_role(LlmRole::SideCall)
            .with_usage_sink(sink.clone() as Arc<dyn LlmUsageSink>)
            .with_call_context(LlmCallContext::for_session(Some(9), "roster_side_call"));
    let body = client.cli_sent_body("claude", "s", "u", "low");
    let payload = valid_response(true);
    let verdict =
        client.finish_cli_verdict::<TestVerdict>(std::time::Instant::now(), &body, Ok(payload));
    assert!(verdict.is_ok(), "{verdict:?}");
    let recorded = sink.recorded();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].session_id, Some(9));
    assert_eq!(recorded[0].actor, Some("roster_side_call"));
    Ok(())
}
