use serde_json::json;

use super::*;
use crate::llm::decisions::learning::example::checked;
use crate::llm::decisions::learning::origin_read;

fn given() -> GivenAtStep {
    GivenAtStep {
        session_id: 4,
        family: "session:4".to_owned(),
        item_key: "step:0b6f/lesson:7".to_owned(),
        question_key: "step_7".to_owned(),
        asked_at: DateTime::UNIX_EPOCH,
        available_at: DateTime::UNIX_EPOCH + Duration::hours(1),
        applied: false,
        acted: Some("true".to_owned()),
        numbers: Some(json!({ "did_commit": 1, "step_match": 0.5 })),
        source_key: "turn:12".to_owned(),
        lesson: origin_read("lesson", 7, "Before pushing, ask."),
        turn_id: Some(12),
        state: json!({ "task": "ship it", "lessons": { "7": { "text": "Before pushing, ask." } } }),
        questions: json!({ "step_7": { "type": "noul" } }),
    }
}

#[test]
fn a_lesson_that_never_came_up_shows_that_sending_it_was_wrong() {
    let row = example(&given());
    let said = row
        .as_ref()
        .map(|row| (row.target.as_str(), row.incumbent.as_deref()));
    assert_eq!(said, Some(("false", Some("true"))));
    assert!(row.is_some_and(|row| checked(&[row]).is_ok()));
}

#[test]
fn the_example_is_filed_under_the_live_decision_it_came_from() {
    let row = example(&given());
    let filed = row.as_ref().map(|row| {
        (
            row.point.as_str(),
            row.variant.as_str(),
            row.axis.as_str(),
            row.item_key.as_str(),
        )
    });
    assert_eq!(
        filed,
        Some((
            "lesson_supply",
            "lesson_step_v1",
            "step_*",
            "step:0b6f/lesson:7"
        ))
    );
}

#[test]
fn a_decision_without_its_inputs_teaches_nothing() {
    let without = |numbers| GivenAtStep { numbers, ..given() };
    assert_eq!(example(&without(None)), None);
    assert_eq!(example(&without(Some(json!({})))), None);
}

#[test]
fn an_effect_in_other_words_is_not_taken_for_an_answer() {
    let other = GivenAtStep {
        acted: Some("0.7".to_owned()),
        ..given()
    };
    assert_eq!(example(&other).map(|row| row.incumbent), Some(None));
}

#[test]
fn an_example_names_the_lesson_and_the_turn_and_holds_none_of_their_text() {
    let ask = example(&given())
        .and_then(|row| row.ask)
        .unwrap_or_default();
    assert_eq!(
        ask["origins"],
        json!([
            origin_read("lesson", 7, "Before pushing, ask."),
            origin_there("turn", 12)
        ])
    );
    assert_eq!(ask["digest"].as_str().map(str::len), Some(64));
    let kept: Vec<&String> = ask
        .as_object()
        .into_iter()
        .flat_map(|ask| ask.keys())
        .collect();
    assert_eq!(kept, ["digest", "origins"]);
}
