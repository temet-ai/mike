use std::sync::Arc;

use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Cut, ask};
use crate::actor_test_support::{remember_view, view};
use crate::llm::OpenRouterClient;
use crate::llm::decisions::env::DecisionEnv;
use crate::session_state::SessionKind;
use crate::settings::SettingsOverlay;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn weasel_after_skips_print_session() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let session = 940_001;
    remember_view(view(session, SessionKind::Print));
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?;
    let env = DecisionEnv::new(
        client,
        persist.clone(),
        true,
        Arc::new(SettingsOverlay::default()),
    );
    let cut = Cut {
        request_id: 1,
        session_id: Some(session),
        word: "robust".to_owned(),
        text: "it is robust".to_owned(),
    };

    assert_eq!(ask(&env, &cut).await, None);
    assert_eq!(server.received_requests().await.map_or(0, |r| r.len()), 0);
    persist.pool().close().await;
    db.cleanup().await
}
