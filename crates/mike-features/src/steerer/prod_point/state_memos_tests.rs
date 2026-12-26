use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::SHARED;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::settings::SettingsOverlay;
use crate::steerer::prod_point::{self, Nudge, POINT};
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
    decider_in(server, persist, DecisionMode::On)
}

fn decider_in(
    server: &MockServer,
    persist: &PersistHandle,
    mode: DecisionMode,
) -> anyhow::Result<Decider> {
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?;
    Decider::with_mode(&client, persist, &SettingsOverlay::default(), POINT, mode)
        .ok_or_else(|| anyhow::anyhow!("no decider"))
}

fn only_nudge(p: f64) -> Value {
    reply(json!({"type": "noul", "noul": p}))
}

fn refused() -> Value {
    reply(json!({"type": "refusal"}))
}

fn reply(answer: Value) -> Value {
    json!({
        "model": "typesafe/jev-1.14",
        "answers": {"only_nudge": answer},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

async fn calls(server: &MockServer) -> usize {
    server.received_requests().await.map_or(0, |r| r.len())
}

#[tokio::test]
async fn prod_point_answer_read_back_after_reopen() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = db.persist().await?;
    let first_model = stub(200, only_nudge(0.95)).await;
    let first = prod_point::detect(
        Some(&decider(&first_model, &persist)?),
        NUDGE,
        REPLY,
        DecisionSubject::default(),
    )
    .await;
    assert_eq!(calls(&first_model).await, 1);
    assert_eq!(first, Nudge::Decided(true));

    SHARED.answers.clear();
    let second_model = stub(500, json!({"error": "must not be asked"})).await;
    let second = prod_point::detect(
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

#[tokio::test]
async fn prod_point_without_an_answer_is_undecided_and_asked_again() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = db.persist().await?;
    let correction = "use uv, not pip";
    assert!(prod_point::is_prod(correction));
    let silent = stub(500, json!({})).await;
    let ask = async |decider: Option<&Decider>| {
        prod_point::detect(decider, correction, REPLY, DecisionSubject::default()).await
    };

    assert_eq!(
        ask(Some(&decider(&silent, &persist)?)).await,
        Nudge::NoAnswer
    );

    let refusing = stub(200, refused()).await;
    assert_eq!(
        ask(Some(&decider(&refusing, &persist)?)).await,
        Nudge::UnusableAnswer
    );

    let shadow = decider_in(&silent, &persist, DecisionMode::Shadow)?;
    assert_eq!(ask(Some(&shadow)).await, Nudge::Decided(true));
    assert_eq!(ask(None).await, Nudge::Decided(true));

    let answering = stub(200, only_nudge(0.05)).await;
    assert_eq!(
        ask(Some(&decider(&answering, &persist)?)).await,
        Nudge::Decided(false)
    );
    assert_eq!(calls(&answering).await, 1);
    persist.pool().close().await;
    db.cleanup().await
}
