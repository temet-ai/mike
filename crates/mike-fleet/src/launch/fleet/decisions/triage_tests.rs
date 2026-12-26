use std::collections::BTreeMap;

use chrono::Utc;

use super::*;
use crate::llm::decisions::Answer;

fn row(exit: Option<i32>, output: &str) -> TreeCheckRow {
    TreeCheckRow {
        id: 1,
        run_id: "run".into(),
        state: "s".into(),
        state_after: Some("s".into()),
        command: "make check".into(),
        started_at: Utc::now(),
        finished_at: Some(Utc::now()),
        exit_code: exit,
        output: output.into(),
        askers: Vec::new(),
        told: Vec::new(),
    }
}

fn picked(key: &str, p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        NEXT_STEP.to_owned(),
        Answer::Choice {
            choice: key.to_owned(),
            probabilities: BTreeMap::from([(key.to_owned(), p)]),
            confidence: None,
        },
    )]))
}

#[test]
fn compose_maps_the_choice_to_an_action_with_the_probability() {
    let Some((found, p)) = compose(&picked("retry", 0.8), &History::default()) else {
        panic!("a choice is composed");
    };
    assert_eq!(found.action, Action::Retry);
    assert_eq!(found.by, "model");
    assert_eq!(p, 0.8);
}

#[test]
fn compose_a_failed_call_gives_no_triage() {
    assert_eq!(
        compose(&Asked::failed_with("timeout"), &History::default()),
        None
    );
}

#[test]
fn compose_never_sends_a_failure_that_repeated_on_the_same_files_back_for_a_retry() {
    let mut asked = picked("retry", 0.7);
    if let Some(Answer::Choice { probabilities, .. }) = asked.answers.get_mut(NEXT_STEP) {
        probabilities.insert("fix_env".to_owned(), 0.2);
        probabilities.insert("fix_code".to_owned(), 0.1);
    }
    let repeated = History {
        same_failure_on_these_files: 1,
        ..History::default()
    };
    let Some((found, p)) = compose(&asked, &repeated) else {
        panic!("the next likeliest step is taken");
    };
    assert_eq!((found.action, p), (Action::FixEnvironment, 0.2));
    assert!(found.reason.contains("another run of it will not help"));
}

#[test]
fn state_names_the_first_error_and_keeps_the_end_of_a_long_output() {
    let output = format!("error: the cause\n{}END", "x\n".repeat(OUTPUT_BYTES * 2));
    let value = state(&row(Some(1), &output), &History::default());
    assert_eq!(value["first_error"], "error: the cause");
    let shown = value["output"].as_str().unwrap_or_default();
    assert!(shown.contains("the cause") && shown.ends_with("END"));
    assert!(shown.len() < OUTPUT_BYTES + 20);
    assert_eq!(value["command"], "make check");
}

#[tokio::test]
async fn triage_a_passing_check_has_none() {
    assert_eq!(triage(None, Mode::On, &row(Some(0), "ok")).await, None);
}

#[tokio::test]
async fn triage_a_rule_decides_without_a_decider() {
    let found = triage(
        None,
        Mode::On,
        &row(Some(1), "ModuleNotFoundError: No module named 'x'"),
    )
    .await;
    assert_eq!(found.map(|t| t.by), Some("rules"));
}

#[tokio::test]
async fn triage_an_unmatched_failure_with_no_decider_has_no_line() {
    assert_eq!(
        triage(None, Mode::On, &row(Some(1), "assertion failed")).await,
        None
    );
}
