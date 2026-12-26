use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::test_support::acquire_ephemeral_db;

async fn stub(status: u16, body: serde_json::Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn decider_for(server: &MockServer, persist: &PersistHandle) -> Decider {
    Decider::with_mode(
        persist,
        &typed_stub::overlay(&server.uri()),
        POINT,
        DecisionMode::On,
    )
}

fn reply(first: i64, second: i64) -> serde_json::Value {
    json!({
        "model": "small-1",
        "answers": {
            format!("proposal_{first}"): {
                "type": "choice", "choice": "accept",
                "probabilities": {"accept": 0.9, "reject": 0.07, "duplicate": 0.03}
            },
            format!("proposal_{second}"): {
                "type": "choice", "choice": "reject",
                "probabilities": {"accept": 0.1, "reject": 0.85, "duplicate": 0.05}
            }
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

fn arrival_order(ids: &[i64], suggested: &BTreeMap<i64, f64>) -> Vec<i64> {
    let mut rows = ids.to_vec();
    arrange(&mut rows, suggested, chrono::Utc::now(), |id| Place {
        decided: false,
        id: *id,
        since: None,
    });
    rows
}

fn pair(outcome: &str, applied: &str) -> (String, String) {
    (outcome.to_owned(), applied.to_owned())
}

async fn recorded(persist: &PersistHandle) -> anyhow::Result<Vec<(String, String)>> {
    Ok(
        sqlx::query_as("SELECT outcome, applied FROM decisions.records WHERE point = $1")
            .bind(POINT)
            .fetch_all(persist.pool())
            .await?,
    )
}

#[tokio::test]
async fn fill_on_stores_the_accept_chances_and_orders_the_likely_accept_first() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let (rejected, accepted) = (900_021, 900_022);
    let server = stub(200, reply(accepted, rejected)).await;
    let decider = decider_for(&server, &persist);
    let items = [
        candidate(rejected, "proposal"),
        candidate(accepted, "proposal"),
    ];
    fill(&decider, &items).await;
    let stored = in_force(&decider, &items);
    let chances: BTreeMap<i64, f64> = BTreeMap::from([(accepted, 0.9), (rejected, 0.1)]);
    assert_eq!(stored.accept, chances);
    assert_eq!(stored.attempts.len(), 2);
    assert_eq!(
        arrival_order(&[rejected, accepted], &chances),
        vec![accepted, rejected]
    );
    assert_eq!(recorded(&persist).await?, [pair("ok", "ordered")]);
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn fill_failing_call_stores_no_guess_keeps_the_order_and_records_the_failure()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let (first, second) = (900_023, 900_024);
    let server = stub(500, json!({"error": {"code": 500}})).await;
    let decider = decider_for(&server, &persist);
    let items = [candidate(first, "proposal"), candidate(second, "proposal")];
    fill(&decider, &items).await;
    let stored = in_force(&decider, &items);
    assert_eq!(stored, Suggested::default());
    assert_eq!(
        arrival_order(&[first, second], &stored.accept),
        vec![first, second]
    );
    assert_eq!(recorded(&persist).await?, [pair("http_error", "none")]);
    persist.pool().close().await;
    db.cleanup().await
}

fn candidate(id: i64, label: &'static str) -> Candidate {
    Candidate {
        key: format!("test_queue:{id}"),
        question_key: format!("proposal_{id}"),
        label,
        item: json!({ "id": id, "text": format!("item {id}") }),
    }
}

fn pick(key: &str, probabilities: &[(&str, f64)]) -> Answer {
    Answer::Choice {
        choice: key.to_owned(),
        probabilities: probabilities
            .iter()
            .map(|(k, p)| ((*k).to_owned(), *p))
            .collect(),
        confidence: None,
    }
}

#[test]
fn compose_reads_the_accept_probability_and_the_top_choice() {
    let items = [candidate(1, "proposal"), candidate(2, "proposal")];
    let group: Vec<&Candidate> = items.iter().collect();
    let asked = Asked::answered(BTreeMap::from([
        (
            "proposal_1".to_owned(),
            pick("accept", &[("accept", 0.8), ("reject", 0.2)]),
        ),
        (
            "proposal_2".to_owned(),
            pick("duplicate", &[("accept", 0.1), ("duplicate", 0.7)]),
        ),
    ]));
    assert_eq!(
        compose(&asked, &group),
        vec![
            ("test_queue:1".to_owned(), 0.8, "accept".to_owned()),
            ("test_queue:2".to_owned(), 0.1, "duplicate".to_owned())
        ]
    );
}

#[test]
fn compose_failed_answer_gives_no_guesses() {
    let items = [candidate(1, "proposal")];
    let group: Vec<&Candidate> = items.iter().collect();
    assert!(compose(&Asked::failed_with("timeout"), &group).is_empty());
}

#[test]
fn questions_name_the_kind_of_item_being_asked_about() {
    let items = [candidate(7, "skill draft")];
    let group: Vec<&Candidate> = items.iter().collect();
    let asked = questions(&group);
    let Some(Question::Choice { instructions, .. }) = asked.get("proposal_7") else {
        panic!("expected a choice question for item 7");
    };
    assert!(instructions.contains("skill draft 7"));
    assert_eq!(state(&group)["proposals"][0]["id"], 7);
}

#[test]
fn label_for_compares_the_top_choice_with_the_operator_decision() {
    assert_eq!(label_for("accept", true), "right");
    assert_eq!(label_for("accept", false), "wrong");
    assert_eq!(label_for("duplicate", false), "right");
    assert_eq!(label_for("reject", true), "wrong");
}

#[test]
fn spawn_fill_without_a_decision_env_leaves_no_guess() {
    spawn_fill(None, vec![candidate(900_010, "proposal")]);
    assert!(!GUESSES.contains_key("test_queue:900010"));
    assert!(!FILLING.contains("test_queue:900010"));
}

#[test]
fn features_are_numbers_and_short_categories_never_the_id_or_the_topic() {
    let mut built = candidate(7, "proposal");
    built.item = json!({
        "id": 7, "proposed_home": "rule", "topic": "deploys", "evidence_count": 4,
        "live": true, "trigger_score": null, "lesson_text": "Deploy with the script.",
    });
    let found = features(&built);
    assert_eq!(found["proposed_home=rule"], json!(1.0));
    assert_eq!(found["evidence_count"], json!(4.0));
    assert_eq!(found["live"], json!(1.0));
    assert_eq!(found["trigger_score_given"], json!(0.0));
    assert_eq!(found["lesson_text_chars"], json!(23.0));
    assert!(found.values().all(Value::is_number));
    assert!(!found.contains_key("id"));
    assert!(!found.keys().any(|name| name.contains("deploys")));
}

#[tokio::test]
async fn a_guess_of_another_mode_model_or_revision_orders_nothing() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let (first, second) = (900_031, 900_032);
    let server = stub(200, reply(first, second)).await;
    let items = [candidate(first, "proposal"), candidate(second, "proposal")];
    let overlay = typed_stub::overlay(&server.uri());
    let shadow = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::Shadow);
    fill(&shadow, &items).await;
    assert_eq!(in_force(&shadow, &items), Suggested::default());

    let decider = decider_for(&server, &persist);
    fill(&decider, &items).await;
    assert_eq!(in_force(&decider, &items).accept.len(), 2);
    let mut reworded = items.clone();
    reworded[0].item["text"] = json!("another text");
    assert_eq!(in_force(&decider, &reworded).accept.len(), 1);
    persist.pool().close().await;
    db.cleanup().await
}

#[test]
fn effects_store_the_answer_the_ranking_stands_for_and_not_its_chance() {
    let likely = candidate(1, "proposal");
    let guesses = [(likely.key.clone(), 0.4, "reject".to_owned())];
    let found = effects(&[&likely], &guesses);
    assert_eq!(found[0].action, RANKED);
    assert_eq!(found[0].effective, Some(json!("reject")));
}
