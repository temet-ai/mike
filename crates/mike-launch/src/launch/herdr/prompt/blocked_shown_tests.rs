use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::launch::herdr::prompt::blocked_jev::{POINT, WHICH, dialog_via};
use crate::launch::herdr::prompt::blocked_remote::{ROUTE, SHOWN_ROUTE};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const NOT_KNOWN: &str = "Allow this command?\n1. Yes\n2. No";
const TRUST: &str = "Do you trust the files in this folder?\n1. Yes, proceed\n2. No, exit\n";
const STATUS: &str = "still blocked by a tool permission prompt";

async fn answering(at: &str, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn picks(key: &str) -> Value {
    json!({
        "model": "small-1",
        "answers": {WHICH: {"type": "choice", "choice": key, "probabilities": {key: 0.9}}},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.0}
    })
}

type Effect = (String, String, Option<String>);

async fn effects(persist: &PersistHandle) -> anyhow::Result<Vec<Effect>> {
    trace::settled(persist).await;
    Ok(sqlx::query_as(
        "SELECT action, status, receipt FROM decisions.effects
          WHERE consumer = $1 ORDER BY id",
    )
    .bind(CONSUMER)
    .fetch_all(persist.pool())
    .await?)
}

fn effect(action: &str, status: &str, receipt: Option<String>) -> Effect {
    (action.to_owned(), status.to_owned(), receipt)
}

#[tokio::test]
async fn was_shown_in_confirms_the_answer_it_named_and_no_other() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = answering(typed_stub::PATH, picks("permission_prompt")).await;
    let overlay = typed_stub::overlay(&server.uri());
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let ask = async |screen: &str| {
        dialog_via(Some(&decider), None, screen)
            .await
            .ok_or_else(|| anyhow::anyhow!("no dialog"))
    };
    let shown = ask(NOT_KNOWN).await?;
    ask(NOT_KNOWN).await?;
    let by_its_words = ask(TRUST).await?;
    let waiting = || effect("name", "intended", None);
    assert_eq!(effects(&persist).await?, [waiting(), waiting(), waiting()]);

    shown.was_shown_in(STATUS).await;
    by_its_words.was_shown_in(STATUS).await;
    let digest = Shown::of(Uuid::nil(), STATUS).status_digest;
    let arrived = || effect("name", "delivered", Some(format!("{CONSUMER}:{digest}")));
    assert_eq!(effects(&persist).await?, [arrived(), waiting(), arrived()]);
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn was_shown_in_an_unknown_dialog_has_nothing_to_confirm() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = answering(typed_stub::PATH, picks("unknown")).await;
    let overlay = typed_stub::overlay(&server.uri());
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let found = dialog_via(Some(&decider), None, NOT_KNOWN).await;
    let found = found.ok_or_else(|| anyhow::anyhow!("no dialog"))?;
    assert_eq!(found.name(), "a dialog reading \"Allow this command?\"");
    found.was_shown_in(STATUS).await;
    assert_eq!(
        effects(&persist).await?,
        [effect("none", "no_action", None)]
    );
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn was_shown_in_an_answer_of_serve_is_reported_to_serve() -> anyhow::Result<()> {
    let attempt = Uuid::new_v4();
    let named = json!({"dialog": "login", "layer": "on", "attempt_id": attempt});
    let serve = answering(ROUTE, named).await;
    Mock::given(method("POST"))
        .and(path(SHOWN_ROUTE))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"confirmed": 1})))
        .mount(&serve)
        .await;
    let found = dialog_via(None, Some(&serve.uri()), NOT_KNOWN).await;
    let found = found.ok_or_else(|| anyhow::anyhow!("no dialog"))?;
    found.was_shown_in(STATUS).await;
    let sent = serve.received_requests().await.unwrap_or_default();
    let reported: Vec<Shown> = sent
        .iter()
        .filter(|request| request.url.path() == SHOWN_ROUTE)
        .map(wiremock::Request::body_json)
        .collect::<Result<_, _>>()?;
    assert_eq!(reported, [Shown::of(attempt, STATUS)]);
    Ok(())
}
