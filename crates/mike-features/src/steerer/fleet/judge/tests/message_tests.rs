use super::super::*;

#[test]
fn build_judge_user_message_response_path() {
    let inputs = EvalInputs {
        eval_text: "I have finished the task.".to_string(),
        operator_ask: "Please finish the task.".to_string(),
        last_user_message: "Please finish the task.".to_string(),
        tool_calls_summary: String::new(),
        diagnostics: Vec::new(),
        anchor: None,
        trigger_point: "response",
        turn_origin: String::new(),
        subagent_persona: None,
        judged_turn_id: None,
        evaluation_turn_id: None,
    };
    let msg = build_judge_user_message(&inputs);
    assert!(msg.contains("User ask:"));
    assert!(msg.contains("Please finish the task."));
    assert!(msg.contains("Assistant response to evaluate:"));
    assert!(msg.contains("I have finished the task."));
}

#[test]
fn build_judge_user_message_tool_loop_uses_resolved_operator_ask() {
    let inputs = EvalInputs {
        eval_text: "Ran the tests, all green.".to_string(),
        operator_ask: "Refactor the auth module and add tests.".to_string(),
        last_user_message: String::new(),
        trigger_point: "response",
        ..Default::default()
    };
    let msg = build_judge_user_message(&inputs);
    assert!(msg.contains("User ask:\nRefactor the auth module and add tests."));
    assert!(!msg.contains("Latest message:"));
}

#[test]
fn build_judge_user_message_differing_last_message_shown_separately() {
    let inputs = EvalInputs {
        eval_text: "Done.".to_string(),
        operator_ask: "Refactor the auth module.".to_string(),
        last_user_message: "please also check the linter".to_string(),
        trigger_point: "response",
        ..Default::default()
    };
    let msg = build_judge_user_message(&inputs);
    assert!(msg.contains("User ask:\nRefactor the auth module."));
    assert!(msg.contains("Latest message:\nplease also check the linter"));
}

#[test]
fn build_judge_user_message_user_prompt_path() {
    let inputs = EvalInputs {
        eval_text: "How do I refactor this?".to_string(),
        operator_ask: "How do I refactor this?".to_string(),
        last_user_message: "How do I refactor this?".to_string(),
        tool_calls_summary: String::new(),
        diagnostics: Vec::new(),
        anchor: None,
        trigger_point: "user_prompt",
        turn_origin: String::new(),
        subagent_persona: None,
        judged_turn_id: None,
        evaluation_turn_id: None,
    };
    let msg = build_judge_user_message(&inputs);
    assert!(msg.contains("User prompt to evaluate:"));
    assert!(!msg.contains("Assistant response to evaluate:"));
}

#[test]
fn build_judge_user_message_primary_turn_names_main_orchestrator() {
    let inputs = EvalInputs {
        eval_text: "Edited handler.rs directly.".to_string(),
        operator_ask: "fix the bug".to_string(),
        last_user_message: "fix the bug".to_string(),
        tool_calls_summary: "1. Edit — crates/mike/src/api/handlers.rs\n".to_string(),
        diagnostics: Vec::new(),
        anchor: None,
        trigger_point: "response",
        turn_origin: "primary".to_string(),
        subagent_persona: None,
        judged_turn_id: None,
        evaluation_turn_id: None,
    };
    let msg = build_judge_user_message(&inputs);
    assert!(msg.contains("Acting agent: main orchestrator (not a specialist subagent)"));
    assert!(!msg.contains("subagent ·"));
}

#[test]
fn build_judge_user_message_subagent_turn_names_persona() {
    let inputs = EvalInputs {
        eval_text: "Edited handlers.rs on the specialist's behalf.".to_string(),
        operator_ask: "fix the bug".to_string(),
        last_user_message: "fix the bug".to_string(),
        tool_calls_summary: "1. Edit — crates/mike/src/api/handlers.rs\n".to_string(),
        diagnostics: Vec::new(),
        anchor: None,
        trigger_point: "response",
        turn_origin: "subagent".to_string(),
        subagent_persona: Some("rust-developer".to_string()),
        judged_turn_id: None,
        evaluation_turn_id: None,
    };
    let msg = build_judge_user_message(&inputs);
    assert!(msg.contains("Acting agent: subagent · rust-developer"));

    let inputs_no_persona = EvalInputs {
        subagent_persona: None,
        ..inputs
    };
    let msg_no_persona = build_judge_user_message(&inputs_no_persona);
    assert!(msg_no_persona.contains("Acting agent: subagent · unknown specialist"));
}
