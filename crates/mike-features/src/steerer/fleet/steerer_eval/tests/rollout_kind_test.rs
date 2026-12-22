use std::sync::Arc;

use tokio::sync::RwLock;

use super::super::*;
use super::support::{EligibleFleet, make_steerer, mock_openrouter_returning};
use crate::steerer::rollout_params::Rollout;
use crate::store::RequestStore;
use crate::store::retention::RetentionPolicy;

const FIRING: &str = r#"{"fires":true,"confidence":0.95,"reason":"claimed done without a test run","nudge":"run the tests","checklist":[]}"#;

fn steerer(id: i64, kind: &str, model: &str, rollout: Rollout) -> Steerer {
    let mut s = make_steerer();
    s.id = id;
    s.kind = kind.to_owned();
    s.model = model.to_owned();
    s.params.delivery.rollout = rollout;
    s
}

fn inputs() -> EvalInputs {
    EvalInputs {
        eval_text: "All done, shipped.".to_owned(),
        operator_ask: "finish the work".to_owned(),
        last_user_message: "finish the work".to_owned(),
        trigger_point: "response",
        ..Default::default()
    }
}

async fn run(
    ctx: &FleetCtx,
    session_uuid: uuid::Uuid,
    steerers: Vec<&Steerer>,
) -> (Option<(uuid::Uuid, SystemReminder)>, LlmCallOutcome) {
    let mut debounce = HashMap::new();
    let mut outcome = LlmCallOutcome::default();
    let target = EvalTarget {
        raw_id: 1,
        trigger_request_id: None,
        session_id: session_uuid.to_string(),
    };
    let selection = SteererSelection {
        steerers,
        enrolment_by_steerer_id: None,
    };
    let fired = run_steerer_loop(
        &target,
        &inputs(),
        &selection,
        ctx,
        &mut debounce,
        &mut outcome,
    )
    .await;
    (fired, outcome)
}

async fn models_called(server: &wiremock::MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(|r| serde_json::from_slice::<serde_json::Value>(&r.body).ok())
        .filter_map(|b| b["model"].as_str().map(str::to_owned))
        .collect()
}

async fn fleet(llm: OpenRouterClient) -> anyhow::Result<EligibleFleet> {
    let store = Arc::new(RwLock::new(RequestStore::new(RetentionPolicy::default())));
    EligibleFleet::new(store, llm.with_role(crate::llm::LlmRole::Steerer)).await
}

#[tokio::test]
async fn unknown_and_turn_notes_steerers_make_no_judge_call() -> anyhow::Result<()> {
    let (server, llm) = mock_openrouter_returning(FIRING).await?;
    let fixture = fleet(llm).await?;
    let unknown = steerer(1, "no_such_kind", "model-unknown", Rollout::Live);
    let notes = steerer(3, "turn_notes", "model-notes", Rollout::Live);
    let refocus = steerer(2, "refocus", "model-refocus", Rollout::Live);
    let steerers = vec![&unknown, &notes, &refocus];
    let (fired, _) = run(&fixture.ctx, fixture.session_uuid, steerers).await;
    let models = models_called(&server).await;
    assert!(!models.iter().any(|m| m == "model-unknown"), "{models:?}");
    assert!(!models.iter().any(|m| m == "model-notes"), "{models:?}");
    assert!(models.iter().any(|m| m == "model-refocus"), "{models:?}");
    assert!(fired.is_some(), "the next steerer is still evaluated");
    fixture.cleanup().await
}

#[tokio::test]
async fn existing_kinds_route_to_generic_path() -> anyhow::Result<()> {
    for kind in ["refocus", "memory_keeper"] {
        crate::llm::limiter::reset_global_for_tests();
        let (server, llm) = mock_openrouter_returning(FIRING).await?;
        let fixture = fleet(llm).await?;
        let s = steerer(1, kind, "model-generic", Rollout::Live);
        run(&fixture.ctx, fixture.session_uuid, vec![&s]).await;
        assert!(
            !models_called(&server).await.is_empty(),
            "{kind} made no call"
        );
        fixture.cleanup().await?;
    }
    Ok(())
}

#[tokio::test]
async fn shadow_would_fire_continues_to_next_steerer() -> anyhow::Result<()> {
    let (server, llm) = mock_openrouter_returning(FIRING).await?;
    let fixture = fleet(llm).await?;
    let a = steerer(1, "refocus", "model-a", Rollout::Shadow);
    let b = steerer(2, "refocus", "model-b", Rollout::Shadow);
    let (fired, _) = run(&fixture.ctx, fixture.session_uuid, vec![&a, &b]).await;
    assert!(fired.is_none(), "a shadow steerer never delivers");
    let models = models_called(&server).await;
    assert!(models.iter().any(|m| m == "model-a"));
    assert!(models.iter().any(|m| m == "model-b"));
    fixture.cleanup().await
}

#[tokio::test]
async fn shadow_would_fire_writes_no_reminder() -> anyhow::Result<()> {
    let (_server, llm) = mock_openrouter_returning(FIRING).await?;
    let fixture = fleet(llm).await?;
    let a = steerer(1, "refocus", "model-a", Rollout::Shadow);
    let (fired, outcome) = run(&fixture.ctx, fixture.session_uuid, vec![&a]).await;
    assert!(fired.is_none());
    assert!(outcome.last_verdict.is_some_and(|v| v.fires));
    fixture.cleanup().await
}

#[tokio::test]
async fn shadow_steerer_after_live_fire_is_not_evaluated() -> anyhow::Result<()> {
    let (server, llm) = mock_openrouter_returning(FIRING).await?;
    let fixture = fleet(llm).await?;
    let shadow = steerer(1, "refocus", "model-shadow", Rollout::Shadow);
    let live = steerer(2, "refocus", "model-live", Rollout::Live);
    let (fired, _) = run(&fixture.ctx, fixture.session_uuid, vec![&shadow, &live]).await;
    assert!(fired.is_some(), "the live steerer runs first and fires");
    let models = models_called(&server).await;
    assert!(!models.iter().any(|m| m == "model-shadow"), "{models:?}");
    fixture.cleanup().await
}

#[tokio::test]
async fn response_path_keeps_already_fired_gate_inert() -> anyhow::Result<()> {
    let (server, llm) = mock_openrouter_returning(FIRING).await?;
    let fixture = fleet(llm).await?;
    let live = steerer(2, "refocus", "model-live", Rollout::Live);
    let mut debounce = HashMap::new();
    let mut outcome = LlmCallOutcome::default();
    let target = EvalTarget {
        raw_id: 1,
        trigger_request_id: Some(1),
        session_id: fixture.session_uuid.to_string(),
    };
    let mut response = inputs();
    response.evaluation_turn_id = Some(77);
    let selection = SteererSelection {
        steerers: vec![&live],
        enrolment_by_steerer_id: None,
    };
    run_steerer_loop(
        &target,
        &response,
        &selection,
        &fixture.ctx,
        &mut debounce,
        &mut outcome,
    )
    .await;
    assert!(response.judged_turn_id.is_none());
    assert_ne!(outcome.abstention, Some(Abstention::AlreadyFiredForTurn));
    assert!(!models_called(&server).await.is_empty());
    fixture.cleanup().await
}
