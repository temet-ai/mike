use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::LivePoll;
use crate::actor_test_support::{SessionShape, seed_shaped_session};
use crate::analysis::EmbeddingService;
use crate::analysis::embeddings::EmbeddingConfig;
use crate::judge_worker::session_end::run::SessionJudgementV3;
use crate::judge_worker::session_end::schema::SessionVerdictV3;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::session_state::SessionKind;
use crate::store::test_support::TestDb;

fn judged_by_model() -> SessionJudgementV3 {
    SessionJudgementV3 {
        verdict: SessionVerdictV3 {
            outcome: "partial".to_owned(),
            quality_score: 0.4,
            rationale: "the model's reading".to_owned(),
            overview: "overview text".to_owned(),
            topics: Vec::new(),
            learnings: Vec::new(),
            end_label: "done".to_owned(),
            end_evidence: String::new(),
            end_confidence: "high".to_owned(),
            failure: String::new(),
            failure_tags: Vec::new(),
            severity: "none".to_owned(),
        },
        facts: None,
        rule_fired: None,
        end: None,
        input_text: "the end of the session".to_owned(),
        digest_version: "v1".to_owned(),
        as_of: chrono::Utc::now(),
        usage: crate::llm::CallUsage::default(),
        quality_unknown: false,
    }
}

fn answered() -> Value {
    json!({
        "model": "small-1",
        "answers": {
            "outcome": {"type": "choice", "choice": "success",
                "probabilities": {"success": 0.9, "partial": 0.05, "failure": 0.03, "unknown": 0.02}},
            "quality": {"type": "score", "score": 4.0,
                "probabilities": {"0": 0.0, "1": 0.0, "2": 0.0, "3": 0.0, "4": 1.0}}
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

async fn stub(status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

async fn assert_original_exchange(server: &MockServer) {
    let sent = server.received_requests().await.unwrap_or_default();
    assert_eq!(sent.len(), 1);
    let sent = String::from_utf8_lossy(&sent[0].body);
    assert!(sent.contains("Please implement the retry"));
    assert!(!sent.contains("Now undo it"), "sent after the cutoff");
}

async fn apply(reply: Option<(u16, Value)>) -> anyhow::Result<Option<(bool, SessionJudgementV3)>> {
    let Some(databases) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = databases.acquire_shared().await?;
    let persist = db.persist().await?;
    let session = seed_shaped_session(
        persist.pool(),
        persist.sentinel_project_id().await?,
        SessionShape::live(SessionKind::Interactive),
    )
    .await?;
    let updated = sqlx::query(
        "WITH asked AS (
             UPDATE memory.operator_turns
                SET user_prompt = 'Please implement the retry',
                    final_assistant_text = 'Implemented and tested the retry.',
                    created_at = now() - interval '2 hours'
              WHERE session_id = $1
             RETURNING session_id, project_id, start_request_id, end_request_id)
         INSERT INTO memory.operator_turns
             (session_id, project_id, start_request_id, end_request_id, user_prompt, created_at)
         SELECT session_id, project_id, start_request_id, end_request_id, 'Now undo it',
                now() - interval '1 minute'
           FROM asked",
    )
    .bind(session.id)
    .execute(persist.pool())
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    let server = match reply {
        Some((status, body)) => Some(stub(status, body).await),
        None => None,
    };
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "test/model".to_owned(),
        Some("http://127.0.0.1:1".to_owned()),
        None,
    )?;
    let decider = server.as_ref().map(|server| {
        Decider::with_mode(
            &persist,
            &typed_stub::overlay(&server.uri()),
            crate::judge_worker::session_poll::jev::POINT,
            DecisionMode::On,
        )
    });
    let poll = LivePoll {
        persist: &persist,
        llm: &client,
        embedding: &EmbeddingService::new(&EmbeddingConfig::default()),
        bundle_id: 0,
        lookback_hours: 24,
        max_attempts_per_day: 5,
        batch: 10,
        turn_judge_live_bundle_id: 0,
        turn_confidence_threshold: 0.5,
        jev: decider.as_ref(),
        config_memo: Default::default(),
    };
    let mut judged = SessionJudgementV3 {
        as_of: chrono::Utc::now() - chrono::Duration::hours(1),
        ..judged_by_model()
    };
    let decided = poll.apply_jev(session.id, &mut judged).await.is_some();
    if let Some(server) = server {
        assert_original_exchange(&server).await;
    }
    persist.pool().close().await;
    db.cleanup().await?;
    Ok(Some((decided, judged)))
}

#[tokio::test]
async fn live_poll_with_the_point_off_keeps_the_models_outcome() -> anyhow::Result<()> {
    let Some((decided, judged)) = apply(None).await? else {
        return Ok(());
    };
    assert!(!decided);
    assert_eq!(judged.verdict.outcome, "partial");
    assert!((judged.verdict.quality_score - 0.4).abs() < 1e-9);
    Ok(())
}

#[tokio::test]
async fn live_poll_with_the_point_on_takes_outcome_and_quality_from_jev() -> anyhow::Result<()> {
    let Some((decided, judged)) = apply(Some((200, answered()))).await? else {
        return Ok(());
    };
    assert!(decided);
    assert_eq!(judged.verdict.outcome, "success");
    assert!((judged.verdict.quality_score - 1.0).abs() < 1e-9);
    assert_eq!(judged.verdict.overview, "overview text");
    Ok(())
}

#[tokio::test]
async fn live_poll_with_jev_failing_keeps_the_models_outcome() -> anyhow::Result<()> {
    let Some((decided, judged)) = apply(Some((500, json!({"error": "down"})))).await? else {
        return Ok(());
    };
    assert!(!decided);
    assert_eq!(judged.verdict.outcome, "partial");
    assert!((judged.verdict.quality_score - 0.4).abs() < 1e-9);
    Ok(())
}
