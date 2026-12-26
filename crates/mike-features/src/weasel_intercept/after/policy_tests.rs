use std::sync::Arc;

use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Cut, ask};
use crate::actor_test_support::{remember_view, view};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::typed_stub;
use crate::session_state::SessionKind;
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
    let env = DecisionEnv::new(
        persist.clone(),
        true,
        Arc::new(typed_stub::overlay(&server.uri())),
    );
    let cut = Cut {
        request_id: 1,
        session_id: Some(session),
        word: "robust".to_owned(),
        text: "it is robust".to_owned(),
        word_start: 6,
    };

    assert_eq!(ask(&env, &cut).await, None);
    assert_eq!(server.received_requests().await.map_or(0, |r| r.len()), 0);
    persist.pool().close().await;
    db.cleanup().await
}
