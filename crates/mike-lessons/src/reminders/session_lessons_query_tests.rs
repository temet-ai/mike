use super::*;

#[test]
fn conversation_query_tool_results_do_not_change_the_query() {
    let body = br#"{"messages":[{"role":"user","content":"cargo checks"},{"role":"assistant","content":[{"type":"tool_use","input":{"large":"irrelevant"}}]},{"role":"user","content":[{"type":"tool_result","content":"not a human prompt"}]}]}"#;
    assert_eq!(conversation_query(body, &[]), ("cargo checks".into(), 3));
}

#[test]
fn conversation_query_continue_body_takes_the_captured_prompts() {
    let continue_body = br#"{"thread":{"type":"continue","previous_message_id":"msg_1"},"messages":[{"role":"user","content":[{"type":"tool_result","content":"not a human prompt"}]}]}"#;
    let captured = vec!["cargo checks".to_owned(), "build the proxy".to_owned()];
    assert_eq!(
        conversation_query(continue_body, &captured),
        ("build the proxy\ncargo checks".into(), 1)
    );
    assert_eq!(conversation_query(continue_body, &[]), (String::new(), 1));
}

#[test]
fn recent_user_prompts_body_prompt_first_and_captured_copy_not_repeated() {
    let body = br#"{"thread":{"type":"continue","previous_message_id":"msg_1"},"messages":[{"role":"user","content":"deploy it"}]}"#;
    let captured = vec!["deploy it".to_owned(), "fix the test".to_owned()];
    let (prompts, _) = recent_user_prompts(body, &captured, 4);
    assert_eq!(prompts, vec!["deploy it", "fix the test"]);
}

#[test]
fn conversation_query_malformed_body_has_no_query() {
    assert_eq!(conversation_query(b"invalid", &[]), (String::new(), 0));
}
