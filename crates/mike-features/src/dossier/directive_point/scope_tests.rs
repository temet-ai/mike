use serde_json::json;

use super::features;
use super::scope::{Lasts, Scope};
use crate::point_evidence::place::Place;

fn read(sentence: &str, matched: &str) -> Scope {
    Scope::read(sentence, matched, Place::default())
}

#[test]
fn scope_a_plain_grant_holds_by_itself() {
    for (sentence, matched) in [
        ("Please push it.", "Please push"),
        ("go ahead and merge once CI is green", "go ahead and merge"),
        ("just do it, don't ask", "don't ask"),
        ("please deploy what was left out", "please deploy"),
    ] {
        assert!(read(sentence, matched).grants_by_itself(), "{sentence}");
    }
}

#[test]
fn scope_a_negation_around_the_match_leaves_it_open() {
    assert!(!read("no, then push", "then push").grants_by_itself());
    assert!(read("no, then push", "then push").may_grant());
}

#[test]
fn scope_a_report_of_what_was_said_does_not_hold_by_itself() {
    assert!(!read("I was going to say then push", "then push").grants_by_itself());
}

#[test]
fn scope_quoted_words_never_grant() {
    let quoted = Place {
        quoted: true,
        ..Place::default()
    };
    let scope = Scope::read("he said \"you can push\"", "you can push", quoted);
    assert!(!scope.may_grant() && !scope.grants_by_itself());
}

#[test]
fn scope_says_how_long_it_lasts() {
    assert_eq!(read("always ask me first", "").lasts, Lasts::Standing);
    assert_eq!(read("push it this time", "").lasts, Lasts::ThisTime);
    assert_eq!(read("push it", "").lasts, Lasts::NotSaid);
}

#[test]
fn features_come_from_the_item_alone() {
    let numbers = features::of(&json!({
        "action_class": "push",
        "sentence": "Don't push yet.",
        "turn": "Don't push yet. Fix it.",
        "written_as": "own_words",
        "earlier_on_this_action": ["never push"],
    }));
    for (name, value) in [
        ("class_push", 1.0),
        ("class_merge", 0.0),
        ("negated", 1.0),
        ("opens_the_turn", 1.0),
        ("earlier_ban", 1.0),
        ("written_quoted", 0.0),
    ] {
        assert_eq!(numbers[name], json!(value), "{name}");
    }
}
