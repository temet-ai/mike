use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::SHARED;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::settings::SettingsOverlay;
use crate::steerer::prod_point::{self, POINT};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const NUDGE: &str = "please keep going with whatever you were doing before";
const REPLY: Option<&str> = Some("I have finished the first half.");

async fn stub(status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/alpha/decisions"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn decider(server: &MockServer, persist: &PersistHandle) -> anyhow::Result<Decider> {
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?;
    Decider::with_mode(
        &client,
        persist,
        &SettingsOverlay::default(),
        POINT,
        DecisionMode::On,
    )
    .ok_or_else(|| anyhow::anyhow!("no decider"))
}

async fn calls(server: &MockServer) -> usize {
    server.received_requests().await.map_or(0, |r| r.len())
}

#[tokio::test]
async fn prod_point_answer_read_back_after_reopen() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let answered = json!({
        "model": "typesafe/jev-1.14",
        "answers": {"only_nudge": {"type": "noul", "noul": 0.95}},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    });
    let first_model = stub(200, answered).await;
    let first = prod_point::detect_checked(
        Some(&decider(&first_model, &persist)?),
        NUDGE,
        REPLY,
        DecisionSubject::default(),
    )
    .await;
    assert_eq!(calls(&first_model).await, 1);
    assert!(first.is_prod && !first.failed);

    SHARED.answers.clear();
    let second_model = stub(500, json!({"error": "must not be asked"})).await;
    let second = prod_point::detect_checked(
        Some(&decider(&second_model, &persist)?),
        NUDGE,
        REPLY,
        DecisionSubject::default(),
    )
    .await;
    assert_eq!(calls(&second_model).await, 0);
    assert_eq!(second, first);
    persist.pool().close().await;
    db.cleanup().await
}
