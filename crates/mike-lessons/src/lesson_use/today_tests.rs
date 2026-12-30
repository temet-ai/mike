use super::super::test_data::{at, evidence, receipt, supply};
use super::*;

const SITUATIONAL: &str = "Before you push, run `scripts/cx`";

fn questions_of(lesson: &str, verdict: &str, shown: Shown) -> Vec<(String, Option<Value>)> {
    let given = Supply {
        lesson: lesson.to_owned(),
        earlier_ask: Some("make the parser".to_owned()),
        earlier_answer: Some("It is made.".to_owned()),
        ..supply(1, 7, 1, 0)
    };
    let shown = HashMap::from([(1, shown)]);
    as_asked_today(
        &evidence(&[(given, receipt(1, verdict, 1))]),
        &shown,
        at(100),
    )
    .into_iter()
    .map(|row| {
        let question = row.ask.and_then(|ask| ask.get(THIS_QUESTION).cloned());
        (row.axis, question)
    })
    .collect()
}

fn asked_of(lesson: &str, verdict: &str, shown: Shown) -> Option<Value> {
    questions_of(lesson, verdict, shown).remove(0).1
}

const NOWHERE: Shown = Shown {
    item_id: 1,
    moment_came: Some(false),
    names_seen: Some(false),
    came_up_by_itself: false,
    worked: true,
};

#[test]
fn a_lesson_for_a_situation_answers_whether_the_work_comes_to_it() {
    let came = Shown {
        moment_came: Some(true),
        ..NOWHERE
    };
    let not_recorded = Shown {
        moment_came: None,
        ..NOWHERE
    };
    let situation = Some(json!("situation_7"));
    assert_eq!(asked_of(SITUATIONAL, "applied", came), situation);
    assert_eq!(asked_of(SITUATIONAL, "not_applicable", NOWHERE), situation);
    assert_eq!(
        asked_of(SITUATIONAL, "not_applicable", not_recorded),
        situation
    );
    assert_eq!(asked_of(SITUATIONAL, "applied", not_recorded), None);
}

#[test]
fn any_other_lesson_answers_whether_it_is_about_the_work() {
    let lesson = "Run `scripts/cx` for every build";
    let named = Shown {
        names_seen: Some(true),
        ..NOWHERE
    };
    let by_itself = Shown {
        came_up_by_itself: true,
        moment_came: None,
        ..named
    };
    let about = Some(json!("lesson_7"));
    assert_eq!(asked_of(lesson, "not_applicable", NOWHERE), about);
    assert_eq!(asked_of(lesson, "not_applicable", named), None);
    assert_eq!(asked_of(lesson, "applied", by_itself), about);
}

#[test]
fn being_used_after_it_was_told_answers_no_question() {
    let told = Shown {
        moment_came: None,
        ..NOWHERE
    };
    let of = questions_of("Run `scripts/cx` for every build", "used", told);
    let named = |axis: &str| (axis.to_owned(), None);
    assert_eq!(of, [named("applicable"), named("used")]);
}

#[test]
fn the_facts_are_the_request_the_turn_before_it_and_the_lesson() {
    let given = Supply {
        asked_request: Some("push it".to_owned()),
        earlier_ask: Some("make the parser".to_owned()),
        earlier_answer: Some("It is made.".to_owned()),
        ..supply(1, 7, 1, 0)
    };
    assert_eq!(
        asked(&given, false)["state"],
        json!({
            "task": "push it",
            "earlier_ask": "make the parser",
            "last_assistant_action": "It is made.",
            "lessons": { "7": { "kind": "correction", "text": "Run `scripts/cx` for every build" } },
        })
    );
}

#[test]
fn a_lesson_given_with_words_that_are_not_known_has_no_text() {
    let given = Supply {
        prompt: None,
        ..supply(1, 7, 1, 0)
    };
    assert_eq!(asked(&given, false), json!({}));
}
