use serde_json::{Value, json};

use super::{by_question, of};

fn state(calls: Value) -> Value {
    json!({
        "memory": {"text": "Before deploying, run `scripts/check` on the branch."},
        "operator_prompt": "Look at the branch",
        "supplied_turn_tool_calls": calls,
        "files_touched": [],
        "final_reply": "",
        "machine_turns_after": {"turns": [{"tool_calls": ["Bash ls"], "final_reply": "done"}]},
    })
}

#[test]
fn numbers_say_how_much_of_the_memory_the_calls_name() {
    let near = of(&state(json!([
        "Bash scripts/check --all",
        "Bash deploying now"
    ])));
    let far = of(&state(json!(["Bash cargo test"])));
    assert_eq!(near["programs_in_calls"], 1.0);
    assert_eq!(far["programs_in_calls"], 0.0);
    assert!(near["memory_in_calls"].as_f64() > far["memory_in_calls"].as_f64());
    assert_eq!(near["memory_in_prompt"], far["memory_in_prompt"]);
}

#[test]
fn numbers_are_the_same_whether_or_not_they_are_already_in_the_facts() {
    let bare = state(json!(["Bash ls"]));
    let mut carried = bare.clone();
    carried["_learning"] = by_question(&bare);
    carried["turn_reaction_recorded_by_the_turn_judge"] = json!("corrected");
    assert_eq!(by_question(&carried), by_question(&bare));
}

#[test]
fn numbers_of_an_empty_state_are_all_finite() {
    let numbers = of(&json!({}));
    let all = numbers.as_object().into_iter().flatten();
    assert!(all.clone().count() > 10);
    assert!(
        all.into_iter()
            .all(|(_, value)| value.as_f64().is_some_and(f64::is_finite))
    );
}

#[test]
fn numbers_about_the_next_message_belong_to_the_question_that_reads_it() {
    let mut facts = state(json!(["Bash ls"]));
    facts["operator_next_message"] = json!("You are deploying before the branch was checked");
    let numbers = by_question(&facts);
    let corrects = &numbers["next_message_corrects_memory"];
    assert_eq!(corrects["next_message"], 1.0);
    assert!(corrects["memory_in_next"].as_f64() > Some(0.0));
    assert!(numbers["situation_met"].get("memory_in_next").is_none());

    facts["operator_next_message"] = Value::Null;
    let none = by_question(&facts);
    assert_eq!(none["next_message_corrects_memory"]["next_message"], 0.0);
}
