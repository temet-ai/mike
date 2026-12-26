use std::collections::BTreeMap;

use chrono::Utc;
use serde_json::json;

use super::*;
use crate::change_record::ShellRun;
use crate::launch::fleet::decisions::test_support::{choice_body, jev_decider, stub_jev};
use crate::llm::decisions::Answer;
use crate::llm::decisions::record::DecisionMode;

#[path = "author_jev_facts_tests.rs"]
mod facts;
#[path = "author_jev_reuse_tests.rs"]
mod reuse;

fn edit(session: i64, text: &str) -> EditCall {
    EditCall {
        session_id: session,
        tool_use_id: session * 10,
        tool_name: "Write".to_owned(),
        at: Utc::now(),
        ran_from: Utc::now(),
        ran_to: None,
        failed: Some(false),
        input: Some(json!({"content": text})),
    }
}

fn run(session: i64) -> ShellRun {
    ShellRun {
        session_id: session,
        tool_use_id: session * 10,
        started: Utc::now(),
        finished: None,
        names_checkout: false,
        command: None,
        cwd: None,
    }
}

fn now_window() -> Window {
    Window {
        from: Utc::now(),
        to: Utc::now(),
    }
}

fn picked_with(key: &str, p: f64, writes: f64) -> Asked {
    Asked::answered(BTreeMap::from([
        (
            WHO.to_owned(),
            Answer::Choice {
                choice: key.to_owned(),
                probabilities: BTreeMap::from([(key.to_owned(), p)]),
                confidence: None,
            },
        ),
        (
            WRITES.to_owned(),
            Answer::Noul {
                noul: writes,
                confidence: None,
            },
        ),
    ]))
}

fn picked(key: &str, p: f64) -> Asked {
    picked_with(key, p, 0.9)
}

fn body(writes: f64) -> serde_json::Value {
    let mut value = choice_body(WHO, "s7", &["s3", "unknown"]);
    value["answers"][WRITES] = json!({"type": "noul", "noul": writes});
    value
}

fn named(session: i64, probability: f64) -> Verdict {
    Verdict::Named {
        session,
        probability,
    }
}

#[test]
fn compose_a_candidate_key_gives_that_session() {
    assert_eq!(compose(&picked("s7", 0.9), 0, &[3, 7]), named(7, 0.9));
}

#[test]
fn compose_unknown_is_an_answer_that_names_nobody() {
    assert_eq!(
        compose(&picked("unknown", 0.9), 0, &[3, 7]),
        Verdict::Nobody
    );
}

#[test]
fn compose_a_pick_below_the_floor_names_nobody() {
    assert_eq!(compose(&picked("s7", 0.59), 0, &[3, 7]), Verdict::Nobody);
    assert_eq!(compose(&picked("s7", 0.6), 0, &[3, 7]), named(7, 0.6));
}

#[test]
fn compose_without_a_writing_call_names_nobody() {
    let weak = picked_with("s7", 0.95, 0.69);
    assert_eq!(compose(&weak, 0, &[3, 7]), Verdict::Nobody);
    let sure = picked_with("s7", 0.95, 0.7);
    assert_eq!(compose(&sure, 0, &[3, 7]), named(7, 0.95));
}

#[test]
fn compose_a_key_that_was_never_offered_is_no_answer() {
    assert_eq!(
        compose(&picked("s99", 0.9), 0, &[3, 7]),
        Verdict::Unanswered
    );
}

#[test]
fn compose_one_refused_file_of_a_joined_call_leaves_the_others_answered() {
    let mut asked = picked("s7", 0.9);
    asked.expected = 4;
    asked.answers.insert("who_2".to_owned(), Answer::Refusal);
    asked.answers.insert(
        "writes_2".to_owned(),
        Answer::Noul {
            noul: 0.9,
            confidence: None,
        },
    );
    assert!(asked.failed());
    assert_eq!(compose(&asked, 0, &[3, 7]), named(7, 0.9));
    assert_eq!(compose(&asked, 1, &[3, 7]), Verdict::Unanswered);
}

#[test]
fn questions_ask_the_choice_and_the_presence_noul_in_one_request() {
    let asked = questions(&[3, 7], &["src/a.rs"]);
    assert_eq!(asked.len(), 2);
    let Some(Question::Choice { criteria, .. }) = asked.get(WHO) else {
        panic!("who is not a choice");
    };
    assert_eq!(
        criteria.get("s3").map(String::as_str),
        Some(
            "Session 3: a command or edit tool call that overlaps the change window writes `changed_file`."
        )
    );
    assert!(criteria.contains_key(UNKNOWN));
    let Some(Question::Noul { instructions, .. }) = asked.get(WRITES) else {
        panic!("writes is not a noul");
    };
    assert_eq!(
        instructions,
        "Does any candidate's command or edit that overlaps the change window write `changed_file`?"
    );
}

#[test]
fn questions_about_several_files_ask_the_same_two_of_each_file_by_its_path() {
    let asked = questions(&[3, 7], &["src/a.rs", "src/b.rs"]);
    let keys: Vec<&str> = asked.keys().map(String::as_str).collect();
    assert_eq!(keys, ["who", "who_2", "writes", "writes_2"]);
    for (question, path) in [("writes", "`src/a.rs`"), ("writes_2", "`src/b.rs`")] {
        let Some(Question::Noul { instructions, .. }) = asked.get(question) else {
            panic!("{question} is not a noul");
        };
        assert!(instructions.contains(path), "{instructions}");
    }
}

#[test]
fn compose_a_failed_call_is_no_answer() {
    assert_eq!(
        compose(&Asked::failed_with("timeout"), 0, &[3, 7]),
        Verdict::Unanswered
    );
}

#[test]
fn a_call_that_ran_out_of_time_or_was_rejected_says_nothing_about_the_model() {
    let failed = |error: LlmError| about_this_call_only(&Asked::failed_with(&error.to_string()));
    assert!(failed(LlmError::Timeout));
    assert!(failed(LlmError::Http { status: 413 }));
    assert!(!failed(LlmError::Http { status: 502 }));
    assert!(!failed(LlmError::Transport("refused".to_owned())));
    assert!(!failed(LlmError::RateLimited { limit: 120 }));
}

async fn asked_with(status: u16, body: serde_json::Value) -> anyhow::Result<Option<Answered>> {
    let Some(db) = crate::store::persistence::test_support::acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let persist = db.persist().await?;
    let server = stub_jev(status, body).await;
    let decider = jev_decider(&server, &persist, POINT, DecisionMode::On)?;
    let facts = Facts {
        path: "a.rs",
        calls: &[],
        runs: &[],
        after: None,
        changed: now_window(),
    };
    let answered = ask(&decider, &[3, 7], &[facts]).await;
    persist.pool().close().await;
    db.cleanup().await?;
    Ok(Some(answered))
}

#[tokio::test]
async fn ask_with_an_answered_choice_names_the_session() -> anyhow::Result<()> {
    let Some(answered) = asked_with(200, body(0.9)).await? else {
        return Ok(());
    };
    assert_eq!(answered.verdicts, [named(7, 0.8)]);
    assert!(!answered.stopped);
    Ok(())
}

#[tokio::test]
async fn ask_with_no_overlapping_call_that_writes_the_file_names_nobody() -> anyhow::Result<()> {
    let Some(answered) = asked_with(200, body(0.2)).await? else {
        return Ok(());
    };
    assert_eq!(answered.verdicts, [Verdict::Nobody]);
    Ok(())
}

#[tokio::test]
async fn ask_with_a_failing_client_is_unanswered_and_stops() -> anyhow::Result<()> {
    let Some(answered) = asked_with(500, json!({})).await? else {
        return Ok(());
    };
    assert_eq!(answered.verdicts, [Verdict::Unanswered]);
    assert!(answered.stopped);
    Ok(())
}
