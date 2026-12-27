use std::collections::BTreeSet;

use serde_json::json;

use super::case::{Cases, cases_of};
use super::compare::{ClassFigures, Comparison, chance_of_at_least};
use super::in_use::harm;
use super::made_up_cases::{day, evidence};
use super::policy::Policy;
use super::run_store::Applied;

fn twenty_cases(target: &str) -> Cases {
    let rows: Vec<_> = (0..20)
        .map(|id| evidence(id, day(1), json!({"n": 1}), target))
        .collect();
    cases_of(&rows, &BTreeSet::new())
}

fn applied(wrong: usize, right: &str, other: &str) -> Vec<Applied> {
    (0..20)
        .map(|id| Applied {
            item_key: format!("case:{id}"),
            answer: if id < wrong { other } else { right }.to_owned(),
            acted_on: None,
        })
        .collect()
}

fn before(right: usize) -> Comparison {
    let figures = ClassFigures {
        cases: 100,
        before_right: right,
        after_right: right,
    };
    Comparison {
        pairs: 100,
        before_cost: (100 - right) as f64 / 100.0,
        by_answer: [("false".to_owned(), figures)].into(),
        ..Comparison::default()
    }
}

fn protecting(protected: &[&str], critical: &[&str]) -> Policy {
    let owned = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
    Policy {
        protected: Some(owned(protected)),
        critical: owned(critical),
        ..Policy::default()
    }
}

#[test]
fn harm_one_mistake_on_a_critical_answer_is_enough() {
    let cases = twenty_cases("false");
    let policy = protecting(&[], &["false"]);
    assert!(harm(&applied(1, "false", "true"), &cases, None, &policy).is_some());
    assert_eq!(
        harm(&applied(0, "false", "true"), &cases, None, &policy),
        None
    );
}

#[test]
fn harm_an_answer_that_may_never_be_wrong_is_judged_by_what_was_given() {
    let cases = twenty_cases("neither");
    let policy = Policy {
        never_wrongly: vec!["authorises_now".to_owned()],
        ..Policy::default()
    };
    let given = |answer| harm(&applied(1, "neither", answer), &cases, None, &policy);
    assert!(given("authorises_now").is_some_and(|why| why.contains("may never be wrong")));
    assert_eq!(given("forbids"), None);
}

#[test]
fn harm_on_a_protected_answer_is_measured_against_what_was_replaced() {
    let cases = twenty_cases("false");
    let policy = protecting(&["false"], &[]);
    let with = |wrong, usually_right| {
        harm(
            &applied(wrong, "false", "true"),
            &cases,
            Some(&before(usually_right)),
            &policy,
        )
    };
    assert!(with(1, 100).is_some_and(|why| why.contains("1 of 20 groups")));
    assert_eq!(with(2, 85), None);
    assert!(with(8, 85).is_some());
}

#[test]
fn harm_counts_only_applied_answers_that_something_proved() {
    let cases = twenty_cases("false");
    let policy = Policy::default();
    let mut elsewhere = applied(20, "false", "true");
    for one in &mut elsewhere {
        one.item_key = format!("unproven:{}", one.item_key);
    }
    assert_eq!(harm(&elsewhere, &cases, Some(&before(90)), &policy), None);
    assert_eq!(harm(&[], &cases, Some(&before(90)), &policy), None);
    let costly = harm(
        &applied(12, "false", "true"),
        &cases,
        Some(&before(90)),
        &policy,
    );
    assert!(costly.is_some_and(|why| why.contains("its mistakes cost")));
}

#[test]
fn chance_of_at_least_handles_never_and_always() {
    assert!(chance_of_at_least(0, 10, 0.0) >= 1.0);
    assert!(chance_of_at_least(1, 10, 0.0) <= 0.0);
    assert!(chance_of_at_least(3, 10, 1.0) >= 1.0);
    assert!((chance_of_at_least(1, 2, 0.1) - 0.19).abs() < 1e-9);
}

#[test]
fn a_session_observation_cannot_trigger_rollback() {
    let mut cases = twenty_cases("false");
    let policy = protecting(&[], &["false"]);
    cases.usable[0].source = super::observations::SOURCE.to_owned();
    assert_eq!(
        harm(&applied(1, "false", "true"), &cases, None, &policy),
        None
    );
    assert!(harm(&applied(2, "false", "true"), &cases, None, &policy).is_some());
}
