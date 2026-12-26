use serde_json::{Value, json};

use super::super::render;

fn comparisons(differences: &Value) -> Value {
    let quiet = json!({
        "tasks": 3,
        "usage": null,
        "reaction": {"corrected": 1, "redirected": 0, "accepted": 1, "unknown": 1},
        "check_after_last_change": {"passed": 0, "failed": 0, "unknown": 3},
        "whole_turn_medians": {"output_tokens": 1200.0},
    });
    let supplied = json!({
        "tasks": 2,
        "usage": {
            "followed": 2, "followed_then_corrected": 1,
            "not_followed": 0, "not_followed_then_corrected": 0, "unknown": 0,
        },
        "reaction": {"corrected": 0, "redirected": 0, "accepted": 0, "unknown": 2},
        "check_after_last_change": {"passed": 1, "failed": 1, "unknown": 0},
        "whole_turn_medians": {"output_tokens": null},
    });
    json!({"comparisons": {
        "state": "read",
        "asked": {"lessons": 40, "situation_came_up": 9, "situation_absent": 20, "situation_not_recorded": 11},
        "tasks": {"tasks": 8, "compared": 5, "only_one_side": 3},
        "groups": [{
            "project": "/project", "model": "model-a", "lesson_id": 7, "revision": "0123456789abcdef",
            "supplied": supplied, "let_through": {"tasks": 0}, "quiet": quiet,
            "differences": differences,
        }],
        "limits": ["A limit."],
    }})
}

#[test]
fn render_without_comparisons_adds_nothing() {
    assert!(render(&Value::Null).is_empty());
    assert!(render(&json!({"lessons": []})).is_empty());
}

#[test]
fn render_unavailable_comparisons_says_why() {
    let text = render(&json!({"comparisons": {
        "state": "unavailable", "reason": "a table was locked",
    }}))
    .join("\n");
    assert!(
        text.contains("Not available: a table was locked."),
        "{text}"
    );
}

#[test]
fn render_shows_unknown_outcomes_as_unknown_and_not_as_zero() {
    let text = render(&comparisons(&json!([
        {"state": "too_few", "outcome": "corrected", "given": "supplied"},
    ])))
    .join("\n");
    let row = "| /project | model-a | 7 | 01234567 | 2 / - / 3 | 2 of 2 / - / - \
               | 1 of 2 / - / - | unknown / - / - | unknown / - / 1 of 2 \
               | 1 of 2 / - / unknown | unknown / - / 1200 |";
    assert!(text.contains(row), "{text}");
    assert!(
        text.contains("No group has enough tasks with a known outcome on both sides"),
        "{text}"
    );
    assert!(text.contains("- A limit."), "{text}");
}

#[test]
fn render_states_a_measured_difference_with_its_interval() {
    let text = render(&comparisons(&json!([{
        "state": "measured", "outcome": "corrected", "given": "supplied",
        "given_minus_quiet": -0.25, "low": -0.5, "high": 0.05,
    }])))
    .join("\n");
    assert!(
        text.contains(
            "given by the selector against held back, turns corrected: -25.0 points \
             (95% interval -50.0 to +5.0)."
        ),
        "{text}"
    );
}
