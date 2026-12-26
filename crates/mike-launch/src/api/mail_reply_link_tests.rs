use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn candidates() -> Vec<Candidate> {
    vec![
        Candidate {
            id: Uuid::from_u128(1),
            queued_at: "2026-11-14T10:00:00+00:00".to_owned(),
            body: "Can you check the parser?".to_owned(),
        },
        Candidate {
            id: Uuid::from_u128(2),
            queued_at: "2026-11-14T10:05:00+00:00".to_owned(),
            body: "Also, is the gate green?".to_owned(),
        },
    ]
}

fn picked(key: &str, p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        WHICH.to_owned(),
        Answer::Choice {
            choice: key.to_owned(),
            probabilities: BTreeMap::from([(key.to_owned(), p)]),
            confidence: None,
        },
    )]))
}

fn reply_body(key: &str) -> serde_json::Value {
    json!({
        "model": "small-1",
        "answers": {WHICH: {"type": "choice", "choice": key, "probabilities": {key: 0.9}}},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

async fn stub(status: u16, body: serde_json::Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn decider(server: &MockServer, persist: &PersistHandle) -> Decider {
    Decider::with_mode(
        persist,
        &typed_stub::overlay(&server.uri()),
        POINT,
        DecisionMode::On,
    )
}

fn shares(shares: &[(&str, f64)]) -> Asked {
    Asked::answered(BTreeMap::from([(
        WHICH.to_owned(),
        Answer::Choice {
            choice: String::new(),
            probabilities: shares.iter().map(|(k, p)| ((*k).to_owned(), *p)).collect(),
            confidence: None,
        },
    )]))
}

fn linked(asked: &Asked) -> Option<Uuid> {
    match compose(asked, &candidates()) {
        Linked::Message { id, .. } => Some(id),
        _ => None,
    }
}

#[test]
fn compose_links_the_newest_message_unless_an_older_one_fits_far_better() {
    let (older, newest) = (Some(Uuid::from_u128(1)), Some(Uuid::from_u128(2)));
    assert_eq!(
        linked(&shares(&[("m1", 0.7), ("m2", 0.2), ("none", 0.1)])),
        newest
    );
    assert_eq!(
        linked(&shares(&[("m1", 0.93), ("m2", 0.05), ("none", 0.02)])),
        older
    );
    let weighed = compose(
        &shares(&[("m1", 0.8), ("m2", 0.15), ("none", 0.05)]),
        &candidates(),
    );
    assert!(
        matches!(weighed, Linked::Message { probability, .. } if (probability - 1.2 / 2.05).abs() < 1e-9),
        "{weighed:?}"
    );
}

#[test]
fn compose_links_nothing_only_when_none_has_half_of_the_shares() {
    assert_eq!(linked(&shares(&[("m2", 0.5), ("none", 0.5)])), None);
    assert!(linked(&shares(&[("m2", 0.51), ("none", 0.49)])).is_some());
}

#[test]
fn compose_none_links_nothing() {
    assert_eq!(
        compose(&picked("none", 0.8), &candidates()),
        Linked::Nothing { probability: 0.8 }
    );
}

#[test]
fn compose_a_failed_call_or_a_stray_key_is_unanswered() {
    assert_eq!(
        compose(&Asked::failed_with("timeout"), &candidates()),
        Linked::Unanswered
    );
    assert_eq!(
        compose(&picked("m9", 0.9), &candidates()),
        Linked::Unanswered
    );
}

#[test]
fn state_lists_the_messages_oldest_first_with_the_reply_tail() {
    let state = state("Yes, the parser is fine.", &candidates());
    assert_eq!(state["reply"], "Yes, the parser is fine.");
    assert_eq!(
        state["messages_from_the_colleague_oldest_first"][0]["id"],
        "m1"
    );
    assert_eq!(
        state["messages_from_the_colleague_oldest_first"][1]["body"],
        "Also, is the gate green?"
    );
}

#[test]
fn answer_of_an_inactive_decision_tells_the_mod_to_use_its_own_rule() {
    let linked = Linked::Message {
        id: Uuid::from_u128(1),
        probability: 0.9,
    };
    assert_eq!(answer_of(&linked, false).decided_by, "off");
    assert_eq!(answer_of(&Linked::Unanswered, false).decided_by, "off");
    assert_eq!(
        answer_of(&linked, true).in_reply_to,
        Some(Uuid::from_u128(1))
    );
}

#[test]
fn answer_of_an_active_decision_without_an_answer_names_no_message_and_is_not_off() {
    let answer = answer_of(&Linked::Unanswered, true);
    assert_eq!(answer.decided_by, "unanswered");
    assert_eq!(answer.in_reply_to, None);
}

#[test]
fn verdict_of_a_linked_message_carries_the_message_uuid() {
    let linked = Linked::Message {
        id: Uuid::from_u128(1),
        probability: 0.9,
    };
    assert_eq!(
        verdict_of(&linked, 0.9),
        json!({"score": 0.9, "linked_message": Uuid::from_u128(1)})
    );
    assert_eq!(
        verdict_of(&Linked::Nothing { probability: 0.7 }, 0.7),
        json!({"score": 0.7})
    );
}

#[tokio::test]
async fn link_on_an_answered_choice_names_the_message() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply_body("m1")).await;
    let decider = decider(&server, &persist);
    let linked = link(&decider, "Yes, the parser is fine.", &candidates()).await;
    assert_eq!(
        linked,
        Linked::Message {
            id: Uuid::from_u128(1),
            probability: 1.0
        }
    );
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn link_with_a_failing_client_is_unanswered() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(500, json!({})).await;
    let decider = decider(&server, &persist);
    let linked = link(&decider, "Yes.", &candidates()).await;
    assert_eq!(linked, Linked::Unanswered);
    persist.pool().close().await;
    db.cleanup().await
}
