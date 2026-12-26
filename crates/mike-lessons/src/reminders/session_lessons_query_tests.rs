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

#[test]
fn conversation_ask_asked_text_stays_the_same_through_a_tool_loop() {
    let prompt = br#"{"messages":[{"role":"user","content":"cargo checks"}]}"#;
    let step = br#"{"messages":[{"role":"user","content":"cargo checks"},{"role":"user","content":[{"type":"tool_result","content":"ok"},{"type":"text","text":"<system-reminder>notes</system-reminder>"}]}]}"#;
    let continued = br#"{"thread":{"type":"continue"},"messages":[{"role":"user","content":[{"type":"tool_result","content":"ok"},{"type":"text","text":"<system-reminder>notes</system-reminder>"}]}]}"#;
    let captured = ["cargo checks".to_owned()];
    assert_eq!(conversation_ask(prompt, &[]).asked, "cargo checks");
    assert_eq!(conversation_ask(step, &[]).asked, "cargo checks");
    assert_eq!(conversation_ask(continued, &captured).asked, "cargo checks");
}

#[test]
fn conversation_ask_machine_brief_keeps_its_text_and_typed_words_change_what_is_asked() {
    let brief =
        br#"{"messages":[{"role":"user","content":"Mail from session 3f2a: check the build"}]}"#;
    let interrupted = br#"{"messages":[{"role":"user","content":"cargo checks"},{"role":"user","content":[{"type":"tool_result","content":"ok"},{"type":"text","text":"stop, deploy first"}]}]}"#;
    assert_eq!(
        conversation_ask(brief, &[]).asked,
        "Mail from session 3f2a: check the build"
    );
    assert_eq!(
        conversation_ask(interrupted, &[]).asked,
        "cargo checks\nstop, deploy first"
    );
}

#[test]
fn conversation_ask_reads_the_reply_before_the_prompt_and_what_was_done_since() {
    let body = serde_json::json!({"messages": [
        {"role": "user", "content": "build it"},
        {"role": "assistant", "content": [{"type": "text", "text": "The build stalls."}]},
        {"role": "user", "content": "go on"},
        {"role": "assistant", "content": [
            {"type": "text", "text": "Looking."},
            {"type": "tool_use", "name": "Bash", "input": {"command": "fuser build.lock"}},
        ]},
        {"role": "user", "content": [{"type": "tool_result", "content": "4711"}]},
    ]});
    let ask = conversation_ask(body.to_string().as_bytes(), &[]);
    let now = ask.now();
    assert_eq!((now.prompt, now.last_reply), ("go on", "The build stalls."));
    assert_eq!(now.earlier, "build it\ngo on");
    for step in ["The build stalls.", "Looking.", "fuser build.lock"] {
        assert!(now.done.contains(step), "{step}: {}", now.done);
    }
    assert!(!now.done.contains("4711"));
}

#[test]
fn conversation_ask_malformed_body_is_empty() {
    let ask = conversation_ask(b"invalid", &["cargo checks".to_owned()]);
    assert_eq!((ask.asked.as_str(), ask.done.as_str()), ("", ""));
}
