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

#[test]
fn harm_a_few_mistakes_do_not_take_a_model_out_whatever_the_answer() {
    let cases = twenty_cases("false");
    let policy = Policy {
        critical: vec!["false".to_owned()],
        never_wrongly: vec!["true".to_owned()],
        ..Policy::default()
    };
    let found = harm(
        &applied(2, "false", "true"),
        &cases,
        Some(&before(90)),
        &policy,
    );
    assert_eq!(found, None);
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
    let wrong = applied(20, "false", "true");
    let policy = Policy::default();
    assert!(harm(&wrong, &cases, Some(&before(90)), &policy).is_some());
    for case in &mut cases.usable {
        case.source = super::observations::SOURCE.to_owned();
    }
    assert_eq!(harm(&wrong, &cases, Some(&before(90)), &policy), None);
}

#[test]
fn harm_without_a_comparison_is_being_wrong_more_than_half_the_time() {
    let cases = twenty_cases("false");
    let policy = Policy::default();
    let after = |wrong| harm(&applied(wrong, "false", "true"), &cases, None, &policy);
    assert_eq!(after(8), None);
    assert!(after(18).is_some_and(|why| why.contains("it may cost 0.50")));
}
