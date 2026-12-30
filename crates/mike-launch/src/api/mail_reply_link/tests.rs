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
            queued_at: chrono::DateTime::UNIX_EPOCH,
            body: "Can you check the parser?".to_owned(),
            came_after_last_sent: false,
        },
        Candidate {
            id: Uuid::from_u128(2),
            queued_at: chrono::DateTime::UNIX_EPOCH + chrono::Duration::minutes(5),
            body: "Also, is the gate green?".to_owned(),
            came_after_last_sent: false,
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

fn reply(body: &str) -> Reply<'_> {
    Reply {
        id: Some(Uuid::from_u128(9)),
        body,
        written_at: chrono::DateTime::UNIX_EPOCH + chrono::Duration::minutes(6),
    }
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
fn compose_the_model_says_whether_and_the_newest_message_says_which() {
    let newest = Some(Uuid::from_u128(2));
    let sure_of_the_older = shares(&[("m1", 0.93), ("m2", 0.05), ("none", 0.02)]);
    assert_eq!(linked(&sure_of_the_older), newest);
    let found = compose(&sure_of_the_older, &candidates());
    assert!(
        matches!(found, Linked::Message { probability, .. } if (probability - 0.98).abs() < 1e-9),
        "{found:?}"
    );
}

#[test]
fn compose_a_fitted_answer_may_name_an_older_message_or_none() {
    let fitted = |choice: &str| {
        Asked::answered(BTreeMap::from([(
            WHICH.to_owned(),
            Answer::Choice {
                choice: choice.to_owned(),
                probabilities: BTreeMap::from([(choice.to_owned(), 0.9)]),
                confidence: Some(0.9),
            },
        )]))
    };
    assert_eq!(linked(&fitted("m1")), Some(Uuid::from_u128(1)));
    let none = compose(&fitted("none"), &candidates());
    assert_eq!(none, Linked::Nothing { probability: 0.9 });
    assert_eq!(compose(&fitted("m9"), &candidates()), Linked::Unanswered);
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
fn state_shows_the_two_newest_messages_long_and_the_older_ones_short() {
    let mut candidates = candidates();
    candidates.push(candidates[1].clone());
    for candidate in &mut candidates {
        candidate.body = "x".repeat(2 * BODY_CHARS);
    }
    let shown = state("Yes.", &candidates);
    let lengths: Vec<usize> = (0..3)
        .filter_map(|at| shown[MESSAGES][at]["body"].as_str().map(str::len))
        .collect();
    assert_eq!(lengths, [OLDER_BODY_CHARS, BODY_CHARS, BODY_CHARS]);
    assert_eq!(shown[MESSAGES][1]["queued_at"], "00:05");
    assert_eq!(
        shortened("Yes.", &candidates)[..2],
        [
            "message m1 after 150 characters",
            "message m2 after 600 characters"
        ]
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
    let linked = link(&decider, &reply("Yes, the parser is fine."), &candidates()).await;
    assert_eq!(
        linked,
        Linked::Message {
            id: Uuid::from_u128(2),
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
    let linked = link(&decider, &reply("Yes."), &candidates()).await;
    assert_eq!(linked, Linked::Unanswered);
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn a_message_that_arrived_since_the_last_answer_is_linked_without_a_model()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = stub(200, reply_body("m1")).await;
    let decider = decider(&server, &persist);
    let mut offered = candidates();
    offered[1].came_after_last_sent = true;
    let linked = link(&decider, &reply("Yes."), &offered).await;
    let newest = Uuid::from_u128(2);
    assert_eq!(linked, Linked::Newest { id: newest });
    assert_eq!(answer_of(&linked, true).decided_by, "rule");
    assert_eq!(answer_of(&linked, true).in_reply_to, Some(newest));
    let asked = server.received_requests().await.map(|all| all.len());
    assert_eq!(asked, Some(0));
    persist.pool().close().await;
    db.cleanup().await
}

#[test]
fn effective_is_what_would_have_been_applied_and_not_the_raw_choice() {
    let ask = asked_again("Yes.", &candidates());
    let said = |given: &[(&str, f64)]| effective(&shares(given).answers, &ask);
    let raw_older = said(&[("m1", 0.7), ("m2", 0.2), ("none", 0.1)]);
    assert_eq!(raw_older.as_deref(), Some("m2"));
    let nothing = said(&[("m2", 0.4), ("none", 0.6)]);
    assert_eq!(nothing.as_deref(), Some("none"));
    assert_eq!(effective(&BTreeMap::new(), &ask), None);
}

#[test]
fn shortened_names_each_text_the_model_does_not_see_whole() {
    let mut candidates = candidates();
    candidates[0].body = "x".repeat(BODY_CHARS);
    candidates[1].body = "x".repeat(BODY_CHARS + 1);
    assert_eq!(
        shortened(&"x".repeat(REPLY_CHARS + 1), &candidates),
        [
            "message m2 after 600 characters",
            "the reply before its last 1200 characters"
        ]
    );
    assert_eq!(shortened("short", &candidates[..1]), Vec::<String>::new());
}
