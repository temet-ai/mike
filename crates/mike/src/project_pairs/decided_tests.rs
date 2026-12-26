use super::*;

fn decided(decision: &str, mikes_answer: &str) -> Decided {
    Decided {
        id: 4,
        source: Uuid::from_u128(2),
        target: Uuid::from_u128(1),
        decision: decision.to_owned(),
        mikes_answer: mikes_answer.to_owned(),
        came_through: Some(WEB_APP.to_owned()),
        facts: Some(json!({
            "state": {"project_a": {"path": "/src/app-old"}, "project_b": {"path": "/src/app"}},
            "numbers": {"same_name": 1.0},
            "family": "repository:app",
        })),
        decided_at: DateTime::UNIX_EPOCH,
    }
}

#[test]
fn a_decision_is_unasked_only_where_it_is_known_that_no_answer_was_shown() {
    let source = |answer: &str| example(&decided(DIFFERENT, answer)).map(|one| one.source);
    assert_eq!(source(NOT_SHOWN).as_deref(), Some(UNASKED));
    for seen_or_maybe_seen in ["shown", UNKNOWN] {
        assert_eq!(source(seen_or_maybe_seen).as_deref(), Some(ON_SUGGESTION));
    }
}

#[test]
fn a_decision_that_did_not_come_from_the_page_teaches_nothing() {
    for came_through in [Some(API.to_owned()), None] {
        let sent = Decided {
            came_through,
            ..decided(DIFFERENT, NOT_SHOWN)
        };
        assert_eq!(example(&sent), None);
    }
}

#[test]
fn a_decision_becomes_an_example_with_the_facts_of_its_moment() {
    let Some(found) = example(&decided(SAME_REPOSITORY, NOT_SHOWN)) else {
        panic!("no example");
    };
    assert_eq!(found.target, "true");
    assert_eq!(found.group_key, "repository:app");
    assert_eq!(found.features["same_name"], 1.0);
    let swapped = rules::pair_key(Uuid::from_u128(1), Uuid::from_u128(2));
    assert_eq!(found.item_key, swapped);
    let unknown = Decided {
        facts: None,
        ..decided(DIFFERENT, NOT_SHOWN)
    };
    assert_eq!(example(&unknown), None);
}
