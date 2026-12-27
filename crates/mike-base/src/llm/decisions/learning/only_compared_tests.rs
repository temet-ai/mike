use std::collections::BTreeSet;

use chrono::Duration;
use serde_json::json;

use super::super::case::cases_of;
use super::super::made_up_cases::{day, evidence};
use super::*;

fn asked(variant: &str) -> Asked {
    Asked {
        point: "lesson_supply".to_owned(),
        variant: variant.to_owned(),
        axis: "applicable".to_owned(),
        newest_example: 0,
    }
}

fn found() -> Cases {
    let mut rows: Vec<_> = (0..6)
        .map(|id| {
            let target = if id % 2 == 0 { "true" } else { "false" };
            evidence(id, day(id), json!({"n": id}), target)
        })
        .collect();
    let mut denied = evidence(6, day(0) + Duration::hours(1), json!({"n": 0}), "false");
    denied.item_key = "case:0".to_owned();
    rows.push(denied);
    rows[1].group_key = "session:2".to_owned();
    cases_of(&rows, &BTreeSet::new())
}

#[test]
fn only_listed_cases_without_a_reason_stay_and_the_others_are_counted_by_answer() {
    let because = |reason: &str| Some(reason.to_owned());
    let mut cases = found();
    let linked = cases.usable[0].group;
    assert_eq!(cases.usable[1].group, linked);
    let scope = scope_of(vec![
        (0, None),
        (1, None),
        (2, because("prompt_origin")),
        (3, because("prompt_origin")),
        (4, None),
        (4, because("lesson_retired")),
        (6, None),
    ]);

    keep_only(&mut cases, &scope);

    let left: Vec<(i64, usize)> = cases.usable.iter().map(|c| (c.id, c.group)).collect();
    assert_eq!(left, [(1, linked)], "its group is still the linked one");
    assert_eq!(cases.conflicting, 1, "a disputed item stays disputed");
    assert_eq!(
        json!(cases.ineligible),
        json!({
            "lesson_retired": {"true": 1},
            "not in the comparison scope": {"false": 1},
            "prompt_origin": {"false": 1, "true": 1},
        })
    );
}

#[test]
fn nothing_is_eligible_when_the_scope_lists_nothing() {
    let mut cases = found();
    keep_only(&mut cases, &Scope::new());
    assert!(cases.usable.is_empty());
}

#[test]
fn a_comparison_cannot_be_put_in_force_by_hand_and_can_be_taken_out() {
    let comparison = asked(TRAINS_SEPARATELY);
    assert!(may_be_put_in_force(&comparison, Some(1)).is_err());
    assert!(may_be_put_in_force(&comparison, None).is_ok());
    assert!(may_be_put_in_force(&asked("lesson_supply_v5"), Some(1)).is_ok());
}
