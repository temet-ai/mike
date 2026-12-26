use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::blind::{draw, open};
use super::blind_fixture::session;
use crate::analysis::exchange::{Closing, Exchange};
use crate::analysis::judge::evidence::TurnEvidence;
use crate::analysis::judge::jev::{self, Stop, TurnFacts, questions::Shape};
use crate::llm::decisions::learning::features::features_of;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::steerer::correction_classifier::{self, InterjectionContext, Message};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::wire::genuine::PromptAuthor;

const DECIDED_IN: i64 = 900_001;
const REQUEST: &str = "fix the parser and add a test for it, then tell me what you changed";
const WRONG: &str = "no, that is wrong";

fn said(question: &Value) -> Value {
    let first = question["criteria"]
        .as_object()
        .and_then(|options| options.keys().next());
    match first {
        Some(option) if question["type"] == "choice" => {
            json!({ "type": "choice", "choice": option, "probabilities": { option.as_str(): 0.6 } })
        }
        _ => json!({ "type": "noul", "noul": 0.6 }),
    }
}

async fn decider(persist: &PersistHandle, server: &MockServer, point: &'static str) -> Decider {
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(|request: &Request| {
            let body: Value = request.body_json().unwrap_or_default();
            let answers: Map<String, Value> = body["questions"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, question)| (key.clone(), said(question)))
                .collect();
            ResponseTemplate::new(200).set_body_json(json!({ "answers": answers }))
        })
        .mount(server)
        .await;
    let overlay = typed_stub::overlay(&server.uri());
    Decider::with_mode(persist, &overlay, point, DecisionMode::On)
}

fn exchange() -> Exchange {
    Exchange {
        turn_id: 7,
        request: REQUEST.to_owned(),
        answer: Some("Done.".to_owned()),
        ..Exchange::default()
    }
}

async fn classify(decider: &Decider, request_id: i64, stage: Option<&InterjectionContext>) {
    let exchange = exchange();
    let message = Message {
        session_db_id: DECIDED_IN,
        request_id,
        operator_text: WRONG,
        exchange: &exchange,
        interjection: stage,
    };
    correction_classifier::classify(decider, &message).await;
}

async fn drawn(persist: &PersistHandle, point: &str) -> anyhow::Result<Vec<String>> {
    let mut conn = persist.pool().acquire().await?;
    let (_, reviewer) = session(persist, &mut conn, Some("person")).await?;
    drop(conn);
    let mut checks = BTreeMap::new();
    while let Some(drawn) = draw(persist, point, reviewer).await? {
        let check = open(persist, drawn.key).await?;
        let check = check.ok_or_else(|| anyhow::anyhow!("check {} is gone", drawn.number))?;
        checks.insert(drawn.number, check);
    }
    let ids: Vec<i64> = checks.keys().copied().collect();
    let kept: Vec<(i64, Value)> = sqlx::query_as(
        "SELECT b.id, d.features -> d.question_key
           FROM decisions.blind_checks b
           JOIN decisions.decided_items d ON d.item_id = b.item_id
           JOIN decisions.snapshots s ON s.opportunity_id = d.opportunity_id
          WHERE b.id = ANY($1) AND s.feature_version = 'read_from_the_facts_1'",
    )
    .bind(&ids)
    .fetch_all(persist.pool())
    .await?;
    let mut read_from_the_facts = Vec::new();
    for (id, numbers) in kept {
        let check = &checks[&id];
        let read = features_of(&check.question_key, &check.facts).to_string();
        assert_eq!(numbers, serde_json::from_str::<Value>(&read)?);
        read_from_the_facts.push(check.question_key.clone());
    }
    read_from_the_facts.sort_unstable();
    Ok(read_from_the_facts)
}

#[tokio::test]
async fn every_message_about_one_turn_can_be_drawn_with_the_numbers_a_fit_reads()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = MockServer::start().await;
    let decider = decider(&persist, &server, correction_classifier::POINT).await;
    let stage = InterjectionContext {
        stage: "review".to_owned(),
    };
    classify(&decider, 11, None).await;
    classify(&decider, 12, None).await;
    classify(&decider, 12, Some(&stage)).await;
    trace::settled(&persist).await;

    let axes = drawn(&persist, correction_classifier::POINT).await?;
    let corrects = correction_classifier::questions::CORRECTS;
    let kind = correction_classifier::questions::KIND;
    assert_eq!(axes, [corrects, corrects, corrects, kind]);
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn a_judged_reply_can_be_drawn_and_reads_the_classifiers_own_decision() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = MockServer::start().await;
    let judge = decider(&persist, &server, jev::POINT).await;
    let evidence = TurnEvidence {
        exchange: Some(exchange()),
        ..TurnEvidence::default()
    };
    let facts = TurnFacts {
        turn_id: 7,
        session_id: Some(DECIDED_IN),
        asker: PromptAuthor::Person,
        request: REQUEST,
        closing: Closing::answered("Done."),
        tool_call_count: 2,
        tool_error_count: 0,
        next_message: Some(WRONG),
        stop: Stop::default(),
        evidence: &evidence,
    };
    let shape = Shape::TwoAxis { has_next: true };
    jev::decide(&judge, &facts, shape, 0.5).await;
    trace::settled(&persist).await;
    let axes: BTreeSet<String> = drawn(&persist, jev::POINT).await?.into_iter().collect();
    for axis in ["reaction", jev::questions::FINDS_FAULT] {
        assert!(axes.contains(axis), "{axis} is not among {axes:?}");
    }

    let overlay = typed_stub::overlay(&server.uri());
    let classifier = Decider::with_mode(
        &persist,
        &overlay,
        correction_classifier::POINT,
        DecisionMode::On,
    );
    classify(&classifier, 11, None).await;
    trace::settled(&persist).await;
    let verdict = jev::decide(&judge, &facts, shape, 0.5).await;
    let taken = verdict.map(|verdict| verdict.read_with.into_keys().collect::<Vec<_>>());
    assert_eq!(taken, Some(vec![jev::questions::FINDS_FAULT.to_owned()]));
    trace::settled(&persist).await;
    let read: Vec<(String, i64)> = sqlx::query_as(
        "SELECT o.subject_key, count(e.id)
           FROM decisions.opportunities o
           JOIN decisions.attempts t ON t.opportunity_id = o.id
           LEFT JOIN decisions.effects e ON e.attempt_id = t.id AND e.action = 'read'
          WHERE o.point = $1
          GROUP BY o.subject_key",
    )
    .bind(correction_classifier::POINT)
    .fetch_all(persist.pool())
    .await?;
    assert_eq!(read, [("request:11/turn:7".to_owned(), 1)]);
    persist.pool().close().await;
    db.cleanup().await
}
