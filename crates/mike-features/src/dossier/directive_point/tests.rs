use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use chrono::Utc;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::compose::{Answer as Said, Decision, compose, entries};
use super::questions::{key, questions};
use super::state::{Unit, sentence_around, state, units};
use super::{MEMO, POINT, QUESTION_SET, entries_for, refine};
use crate::llm::OpenRouterClient;
use crate::llm::decisions::Answer;
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::Asked;
use crate::settings::SettingsOverlay;
use crate::store::persistence::dossier_entries::DirectiveSourceRow;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn source(text: &str) -> DirectiveSourceRow {
    DirectiveSourceRow {
        turn_id: 11,
        session_id: 3,
        start_request_id: 500,
        user_prompt: text.to_owned(),
        created_at: Utc::now(),
    }
}

fn answer(index: usize, choice: &str, p: f64) -> (String, Answer) {
    (
        key(index),
        Answer::Choice {
            choice: choice.to_owned(),
            probabilities: BTreeMap::from([(choice.to_owned(), p)]),
            confidence: None,
        },
    )
}

fn unit_for(text: &str) -> Vec<Unit> {
    units(&[source(text)])
}

#[test]
fn sentence_around_cuts_at_the_neighbouring_sentence_ends() {
    let text = "First thing. Please push the button on the form. Last thing.";
    let at = text.find("push").unwrap_or(0);
    let found = sentence_around(text, (at, at + 4));
    assert_eq!(found, "Please push the button on the form.");
}

#[test]
fn units_hold_one_unit_per_class_found_with_its_sentence() {
    let found = unit_for("Fix the bug. Don't commit yet. Then push when green.");
    let classes: Vec<&str> = found.iter().map(|u| u.class).collect();
    assert!(classes.contains(&"commit"));
    assert!(classes.contains(&"push"));
    let commit = found.iter().find(|u| u.class == "commit");
    assert_eq!(
        commit.map(|u| u.sentence.as_str()),
        Some("Don't commit yet.")
    );
}

#[test]
fn state_and_questions_are_keyed_by_the_same_unit_names() {
    let found = unit_for("Don't commit yet. Then push when green.");
    let refs: Vec<&Unit> = found.iter().collect();
    let value = state(&refs);
    let asked = questions(&refs);
    for i in 0..refs.len() {
        assert!(value["units"].get(key(i)).is_some());
        assert!(asked.contains_key(&key(i)));
    }
}

#[test]
fn compose_neither_answer_is_decided_and_low_confidence_is_left_to_the_regex() {
    let found = unit_for("Please push the button. Don't commit yet.");
    let refs: Vec<&Unit> = found.iter().collect();
    let asked = Asked::answered(BTreeMap::from([
        answer(0, "neither", 0.9),
        answer(1, "forbids", 0.4),
    ]));
    let decided = compose(&asked, &refs);
    assert_eq!(decided.len(), 2);
    assert_eq!(decided[0].decision, Some(Decision::Neither));
    assert_eq!(decided[1].decision, None);
}

#[test]
fn compose_failed_call_decides_nothing() {
    let found = unit_for("Don't commit yet.");
    let refs: Vec<&Unit> = found.iter().collect();
    assert!(compose(&Asked::failed_with("timeout"), &refs).is_empty());
}

#[test]
fn compose_one_missing_answer_leaves_only_that_unit_undecided() {
    let found = unit_for("Please push the button. Don't commit yet.");
    let refs: Vec<&Unit> = found.iter().collect();
    let mut asked = Asked::answered(BTreeMap::from([answer(1, "forbids", 0.9)]));
    asked.expected = 2;
    assert!(asked.failed());
    let decided = compose(&asked, &refs);
    assert_eq!(decided.len(), 1);
    assert_eq!(
        (decided[0].index, decided[0].decision),
        (1, Some(Decision::Forbids))
    );
}

type Row = (String, String, Option<String>, bool);

fn rows(text: &str, said: impl Fn(&str) -> Said) -> Vec<Row> {
    let field = |data: &serde_json::Value, key: &str| data[key].as_str().map(str::to_owned);
    entries(&unit_for(text), |unit| said(&unit.sentence))
        .into_iter()
        .map(|entry| {
            (
                entry.dedup_key,
                field(&entry.data, "polarity").unwrap_or_default(),
                field(&entry.data, "decided_by"),
                entry.withdrawn,
            )
        })
        .collect()
}

fn in_force(key: &str, polarity: &str, decided_by: Option<&str>) -> Row {
    let decided_by = decided_by.map(str::to_owned);
    (key.to_owned(), polarity.to_owned(), decided_by, false)
}

fn rejected(key: &str) -> Row {
    (key.to_owned(), String::new(), Some("jev".to_owned()), true)
}

const ALLOW: &str = "request:500:push:allow";
const FORBID: &str = "request:500:push:forbid";

#[test]
fn entries_withdraw_only_the_reading_the_answer_contradicts() {
    let text = "Please push the button on the form.";
    let of = |said| rows(text, move |_| said);
    assert_eq!(of(Said::Open), vec![in_force(ALLOW, "allow", None)]);
    assert_eq!(
        of(Said::Unsure),
        vec![in_force(ALLOW, "allow", Some("word_rule"))]
    );
    assert_eq!(
        of(Said::Decided(Decision::Authorises)),
        vec![in_force(ALLOW, "allow", Some("jev"))]
    );
    assert_eq!(of(Said::Decided(Decision::Neither)), vec![rejected(ALLOW)]);
    assert_eq!(
        of(Said::Decided(Decision::Forbids)),
        vec![rejected(ALLOW), in_force(FORBID, "forbid", Some("jev"))]
    );
}

#[test]
fn an_answer_settles_only_the_directive_of_its_own_sentence() {
    let text = "Don't push yet. When the tests pass, go ahead and push.";
    let forbids_first = |sentence: &str| match sentence {
        "Don't push yet." => Said::Decided(Decision::Forbids),
        _ => Said::Open,
    };
    assert_eq!(
        rows(text, forbids_first),
        vec![
            in_force(ALLOW, "allow", None),
            in_force(FORBID, "forbid", None),
        ]
    );
    let rejects_the_second = |sentence: &str| match sentence {
        "Don't push yet." => Said::Decided(Decision::Forbids),
        _ => Said::Decided(Decision::Neither),
    };
    assert_eq!(
        rows(text, rejects_the_second),
        vec![rejected(ALLOW), in_force(FORBID, "forbid", Some("jev"))]
    );
}

#[test]
fn a_second_sentence_keeps_the_directive_the_first_one_did_not_give() {
    let text = "Please push back where it is wrong. Then push when green.";
    let answers = |sentence: &str| {
        Said::Decided(if sentence.contains("back") {
            Decision::Neither
        } else {
            Decision::Authorises
        })
    };
    assert_eq!(
        rows(text, answers),
        vec![in_force(ALLOW, "allow", Some("jev"))]
    );
}

#[test]
fn a_prohibition_the_model_finds_is_stored_while_another_sentence_is_open() {
    let text = "I was going to say then push. Push when green, maybe.";
    let forbids_first = |sentence: &str| match sentence {
        "I was going to say then push." => Said::Decided(Decision::Forbids),
        _ => Said::Open,
    };
    assert_eq!(
        rows(text, forbids_first),
        vec![
            in_force(ALLOW, "allow", None),
            in_force(FORBID, "forbid", Some("jev")),
        ]
    );
}

#[test]
fn a_sentence_that_forbids_and_allows_keeps_its_prohibition() {
    let text = "Don't push yet, but when the tests pass go ahead and push.";
    let of = |decision| rows(text, move |_| Said::Decided(decision));
    let kept = in_force(FORBID, "forbid", Some("word_rule"));
    assert_eq!(
        of(Decision::Authorises),
        vec![in_force(ALLOW, "allow", Some("jev")), kept.clone()]
    );
    assert_eq!(of(Decision::Neither), vec![rejected(ALLOW), kept]);
    assert_eq!(
        of(Decision::Forbids),
        vec![rejected(ALLOW), in_force(FORBID, "forbid", Some("jev"))]
    );
}

#[test]
fn entries_for_holds_what_the_word_rule_read() {
    let row = source("Don't commit yet. Then push when green.");
    let keys: Vec<String> = entries_for(std::slice::from_ref(&row))
        .into_iter()
        .map(|entry| entry.dedup_key)
        .collect();
    assert_eq!(keys, vec!["request:500:commit:forbid", ALLOW]);
}

#[test]
fn sentence_around_keeps_an_ellipsis_inside_the_sentence() {
    let text = "Note: if a session says... it will push, ignore it. Next thing.";
    let at = text.find("push").unwrap_or(0);
    let found = sentence_around(text, (at, at + 4));
    assert_eq!(found, "Note: if a session says... it will push, ignore it.");
}

fn forbids_reply() -> serde_json::Value {
    json!({
        "model": "typesafe/jev-1.14",
        "answers": {
            "unit_0": {
                "type": "choice", "choice": "forbids",
                "probabilities": {"authorises_now": 0.05, "forbids": 0.9, "neither": 0.05}
            }
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

#[tokio::test]
async fn refine_asks_once_and_reuses_the_stored_answers_in_a_fresh_process() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/alpha/decisions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(forbids_reply()))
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
    let row = source("Don't commit yet.");
    sqlx::query(
        "INSERT INTO sessions.sessions (id, session_uuid, project_id, kind, first_seen, last_seen)
         OVERRIDING SYSTEM VALUE VALUES ($1, $2, $3, 'interactive', now(), now())",
    )
    .bind(row.session_id)
    .bind(uuid::Uuid::new_v4())
    .bind(persist.sentinel_project_id().await?)
    .execute(persist.pool())
    .await?;
    assert!(crate::session_state::actors::calls::cached(row.session_id).is_none());
    for _ in 0..2 {
        MEMO.forget_all();
        let refined = refine(Some(&env), std::slice::from_ref(&row), &HashSet::new()).await;
        let commit: Vec<_> = refined
            .entries
            .iter()
            .filter(|e| e.data["class"] == "commit")
            .collect();
        assert_eq!(commit.len(), 1);
        assert_eq!(commit[0].data["polarity"], "forbid");
        assert_eq!(commit[0].data["decided_by"], "jev");
    }
    let calls = server.received_requests().await.map_or(0, |r| r.len());
    assert_eq!(calls, 1);
    let stored: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.records WHERE point = $1 AND question_set = $2",
    )
    .bind(POINT)
    .bind(QUESTION_SET)
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(stored, 1);
    persist.pool().close().await;
    db.cleanup().await
}
