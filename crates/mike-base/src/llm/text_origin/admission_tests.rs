use std::sync::Arc;

use super::{Signals, Unmatched, classify};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::openrouter::test_support::client_for;
use crate::session_state::SessionKind;
use crate::session_state::actors::{SessionView, calls};
use crate::settings::SettingsOverlay;
use crate::store::persistence::project_state::fixture::Fixture;
use wiremock::MockServer;

fn input(session_db_id: i64) -> Unmatched {
    Unmatched {
        request_id: 0,
        session_db_id,
        text: "continue".to_owned(),
        last_user_message: String::new(),
        previous_user_message: String::new(),
        previous_assistant_reply: String::new(),
        author: "operator".to_owned(),
        has_agent_id: false,
        signals: Signals {
            kind: Some(SessionKind::Interactive),
            ..Signals::default()
        },
    }
}

#[tokio::test]
async fn classifier_rechecks_known_kind_before_any_model_call() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let server = MockServer::start().await;
    let env = DecisionEnv::new(
        client_for(&server)?,
        fx.handle.clone(),
        true,
        Arc::new(SettingsOverlay::default()),
    );
    for kind in ["print", "ask_kit"] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO sessions.sessions (session_uuid, project_id, kind, kind_rule, first_seen, last_seen)
             VALUES (gen_random_uuid(), $1, $2, 'entrypoint_cli', now(), now()) RETURNING id",
        ).bind(fx.sentinel).bind(kind).fetch_one(fx.handle.pool()).await?;
        calls::forget(id);
        assert!(classify(&env, &input(id)).await.is_none());
        calls::remember([SessionView {
            kind: Some(SessionKind::Interactive),
            ..SessionView::unknown(id)
        }]);
        assert!(classify(&env, &input(id)).await.is_none());
    }
    assert_eq!(
        server
            .received_requests()
            .await
            .map_or(0, |requests| requests.len()),
        0
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn classifier_waits_when_session_state_cannot_be_read() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let server = MockServer::start().await;
    let env = DecisionEnv::new(
        client_for(&server)?,
        fx.handle.clone(),
        true,
        Arc::new(SettingsOverlay::default()),
    );
    fx.handle.pool().close().await;
    assert!(classify(&env, &input(-773)).await.is_none());
    assert_eq!(
        server
            .received_requests()
            .await
            .map_or(0, |requests| requests.len()),
        0
    );
    fx.db.cleanup().await
}
