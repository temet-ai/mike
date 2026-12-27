use super::super::compare::{Pair, compare};
use super::super::policy::Policy;
use super::downside;

const KINDS: Option<&[&str]> = Some(&["true", "false"]);

fn win(group: usize, truth: bool) -> Pair {
    Pair {
        group,
        target: truth.to_string(),
        kind: truth.to_string(),
        before: Some((!truth).to_string()),
        after: Some(truth.to_string()),
    }
}

#[test]
fn downside_complete_outcomes_match_observed_comparison() {
    let mut pairs = [win(1, true), win(2, false), win(1, false)];
    pairs[2].after = pairs[2].before.clone();
    let policy = Policy::default();
    let observed = compare(&pairs, &policy.error_costs, 0.05, 4);
    let bound = downside(&pairs, &[], &policy, 0.05, 4, None);
    assert_eq!(bound.gain, observed.gain);
    assert_eq!(bound.gain_low, observed.gain_low);
    assert_eq!(bound.gain_high, observed.gain_high);
    assert_eq!(bound.chance_of_luck, observed.chance_of_luck);
    assert_eq!(bound.unknown, 0);
    assert_eq!(bound.veto, None);
}

#[test]
fn downside_missing_sides_and_unknown_outcomes_charge_their_families() {
    let mut policy = Policy::default();
    policy.error_costs.insert("rare".into(), 3.0);
    let mut pairs = [win(1, true), win(1, false), win(1, true), win(1, false)];
    pairs[2].before = None;
    pairs[3].after = None;
    let bound = downside(&pairs, &[1], &policy, 0.05, 4, KINDS);
    assert_eq!(bound.unknown, 3);
    assert_eq!(bound.gain, -7.0 / 5.0);
    assert_eq!(bound.gain_low, bound.gain);
    assert_eq!(bound.gain_high, bound.gain);
    assert_eq!(bound.chance_of_luck, 1.0);
    assert!(bound.veto.is_some());
}

#[test]
fn downside_missing_outcomes_spend_the_per_answer_margin() {
    let policy = Policy::default();
    let pairs = [win(1, true), win(2, false), win(3, false)];
    let bound = downside(&pairs, &[1], &policy, 0.05, 4, KINDS);
    assert_eq!(bound.unknown, 1);
    assert_eq!(bound.gain, 0.5);
    assert!((bound.chance_of_luck - 0.25).abs() < 1e-10);
    assert_eq!(bound.veto, None);
    assert!(
        downside(&pairs, &[1, 1], &policy, 0.05, 4, KINDS)
            .veto
            .is_some()
    );
    assert!(
        downside(&pairs, &[1], &policy, 0.05, 4, None)
            .veto
            .is_some()
    );
    assert!(
        downside(&pairs[1..], &[1], &policy, 0.05, 4, KINDS)
            .veto
            .is_some()
    );
}

#[test]
fn downside_unknown_outcomes_preserve_explicit_policy_guards() {
    let mut policy = Policy {
        protected: Some(vec!["true".into()]),
        ..Policy::default()
    };
    let pairs = [win(1, true), win(2, false)];
    let veto = |policy: &Policy| downside(&pairs, &[1], policy, 0.05, 4, None).veto;
    assert_eq!(veto(&policy), None);
    policy.protected = Some(vec!["unseen".into()]);
    assert!(veto(&policy).is_some());
    policy.protected = Some(Vec::new());
    policy.critical.push("true".into());
    assert!(veto(&policy).is_some());
    policy.critical.clear();
    policy.never_wrongly.push("false".into());
    assert!(veto(&policy).is_some());
}
