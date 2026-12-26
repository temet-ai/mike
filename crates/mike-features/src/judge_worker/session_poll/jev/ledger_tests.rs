use serde_json::json;

use super::compose::{SessionDecision, held_to_the_ledger};
use super::ledger::{Ledger, LeftOpen};

fn ended(on: &str) -> Ledger {
    Ledger {
        ended_on: Some(on.to_owned()),
        ..Ledger::default()
    }
}

fn decided(outcome: &'static str) -> SessionDecision {
    SessionDecision {
        outcome,
        confidence: 0.9,
        quality: Some(1.0),
        held_back: None,
    }
}

#[test]
fn left_open_names_what_contradicts_a_finished_session() {
    let failing = Ledger {
        last_checks: 3,
        last_checks_failed: 1,
        ..ended("report")
    };
    assert_eq!(failing.left_open(), vec![LeftOpen::ChecksFail]);
    assert_eq!(
        ended("question").left_open(),
        vec![LeftOpen::AsksTheOperator]
    );
    let running = Ledger {
        wait_backing: Some("work_item".to_owned()),
        open_promises: 1,
        ..ended("promise_or_wait")
    };
    assert_eq!(running.left_open(), vec![LeftOpen::WorkStillRuns]);
    assert!(ended("report").left_open().is_empty());
}

#[test]
fn held_to_the_ledger_takes_success_from_an_ending_that_contradicts_it() {
    let asking = held_to_the_ledger(decided("success"), &ended("question"));
    assert_eq!((asking.outcome, asking.quality), ("unknown", None));
    assert!(!super::live::keeps_model(&asking));
    let reported = held_to_the_ledger(decided("success"), &ended("report"));
    assert_eq!(reported, decided("success"));
    let failing = Ledger {
        last_checks_failed: 1,
        ..ended("report")
    };
    let held = held_to_the_ledger(decided("success"), &failing);
    assert_eq!(held.outcome, "partial");
    assert_eq!(held.held_back, Some("the last checks failed"));
}

#[test]
fn held_to_the_ledger_never_raises_an_outcome() {
    for outcome in ["partial", "failure", "unknown"] {
        let kept = held_to_the_ledger(decided(outcome), &ended("question"));
        assert_eq!(kept, decided(outcome));
    }
}

#[test]
fn facts_and_numbers_come_from_the_same_ledger() {
    let ledger = Ledger {
        commits: 2,
        ..ended("handback")
    };
    assert_eq!(ledger.facts()["commits"], json!(2));
    assert_eq!(
        ledger.facts()["left_open"],
        json!(["it ends on a question to the operator"])
    );
    assert_eq!(ledger.numbers()["asks"], json!(1.0));
}
