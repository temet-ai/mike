use std::sync::Arc;

use tokio::sync::RwLock;

use super::super::*;
use super::support::{
    EligibleFleet, evaluate_turn_outcome, make_verifier_steerer, mock_openrouter_returning,
};
use crate::actor_test_support::{remember_view, view};
use crate::session_state::SessionKind;
use crate::session_state::actors::{Skip, calls};
use crate::store::RequestStore;
use crate::store::retention::RetentionPolicy;

const QUIET: &str =
    r#"{"fires":false,"confidence":0.9,"reason":"work remains","nudge":"","checklist":[]}"#;

fn inputs() -> EvalInputs {
    EvalInputs {
        eval_text: "The task is done.".to_owned(),
        operator_ask: "finish the work".to_owned(),
        last_user_message: "finish the work".to_owned(),
        trigger_point: "response",
        ..Default::default()
    }
}

async fn fixture() -> anyhow::Result<(wiremock::MockServer, EligibleFleet)> {
    let (server, llm) = mock_openrouter_returning(QUIET).await?;
    let store = Arc::new(RwLock::new(RequestStore::new(RetentionPolicy::default())));
    Ok((server, EligibleFleet::new(store, llm).await?))
}

#[tokio::test]
async fn main_steerer_cold_eligible_session_reaches_provider() -> anyhow::Result<()> {
    let (server, fixture) = fixture().await?;
    assert!(calls::cached(fixture.session_db_id).is_none());
    let outcome = evaluate_turn_outcome(
        &fixture.ctx,
        &make_verifier_steerer(),
        fixture.session_uuid.to_string(),
        None,
        inputs(),
    )
    .await;
    assert_eq!(outcome.abstention, Some(Abstention::VerdictDeclined));
    assert!(outcome.last_verdict.is_some());
    assert_eq!(
        server.received_requests().await.unwrap_or_default().len(),
        1
    );
    fixture.cleanup().await
}

#[tokio::test]
async fn main_steerer_force_fire_respects_current_print_and_ended_policy() -> anyhow::Result<()> {
    for (kind, ended, expected) in [
        ("print", false, Skip::Kind),
        ("interactive", true, Skip::Ended),
    ] {
        let (server, mut fixture) = fixture().await?;
        sqlx::query(
            "UPDATE sessions.sessions SET kind = $2,
                    ended_at = CASE WHEN $3 THEN now() END,
                    ended_reason = CASE WHEN $3 THEN 'released' END WHERE id = $1",
        )
        .bind(fixture.session_db_id)
        .bind(kind)
        .bind(ended)
        .execute(fixture.persist.pool())
        .await?;
        remember_view(view(fixture.session_db_id, SessionKind::Interactive));
        fixture.ctx.config.force_fire = true;
        let outcome = evaluate_turn_outcome(
            &fixture.ctx,
            &make_verifier_steerer(),
            fixture.session_uuid.to_string(),
            None,
            inputs(),
        )
        .await;
        assert_eq!(
            outcome.abstention,
            Some(Abstention::SessionPolicy(expected))
        );
        assert!(outcome.last_verdict.is_none());
        assert!(
            server
                .received_requests()
                .await
                .unwrap_or_default()
                .is_empty()
        );
        fixture.cleanup().await?;
    }
    Ok(())
}
