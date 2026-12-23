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

fn steps(body: &[u8], calls: &[ToolCall], steps: Steps) -> String {
    let captured = Captured {
        prompts: Vec::new(),
        calls: calls.to_vec(),
        turn: None,
    };
    conversation_ask(body, &captured, steps).step
}

fn call(tool_id: &str, name: &str, input_json: &str) -> ToolCall {
    ToolCall {
        tool_id: tool_id.to_owned(),
        name: name.to_owned(),
        input_json: input_json.to_owned(),
        complete: true,
    }
}

#[test]
fn conversation_ask_full_body_takes_the_newest_calls_and_only_a_failed_result() {
    let body = br#"{"messages":[
        {"role":"user","content":"tidy the notes"},
        {"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"notes.md"}}]},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"first note"}]},
        {"role":"assistant","content":[
            {"type":"text","text":"now stop it"},
            {"type":"tool_use","id":"t2","name":"Bash","input":{"command":"pkill  -f app","description":"Stop it"}},
            {"type":"tool_use","id":"t3","name":"Grep","input":{"pattern":"app","path":"src"}}]},
        {"role":"user","content":[
            {"type":"tool_result","tool_use_id":"t2","is_error":true,"content":"Exit code 1\n\nno such process\nmore"},
            {"type":"tool_result","tool_use_id":"t3","content":[{"type":"text","text":"src/app.rs"}]}]}
    ]}"#;
    assert_eq!(
        steps(body, &[], Steps::Newest),
        "Bash pkill -f app\nGrep src app\nno such process"
    );
    assert_eq!(
        steps(body, &[], Steps::WholeTurn),
        "Read notes.md\nfirst note\nBash pkill -f app\nGrep src app\nno such process\nsrc/app.rs"
    );
    let ask = conversation_ask(body, &Captured::default(), Steps::Newest);
    assert_eq!(ask.query, "tidy the notes");
}

#[test]
fn conversation_ask_continue_body_takes_the_captured_calls_it_answers() {
    let body = br#"{"thread":{"type":"continue"},"messages":[{"role":"user","content":[
        {"type":"tool_result","tool_use_id":"t2","is_error":true,"content":"<tool_use_error>File has not been read yet</tool_use_error>"}]}]}"#;
    let captured = [
        call("t2", "Edit", r#"{"file_path":"src/app.rs"}"#),
        call("other", "Bash", r#"{"command":"ls"}"#),
    ];
    assert_eq!(
        steps(body, &captured, Steps::Newest),
        "Edit src/app.rs\nFile has not been read yet"
    );
    assert_eq!(
        steps(body, &[], Steps::Newest),
        "File has not been read yet"
    );
}

#[test]
fn conversation_ask_new_prompt_after_the_tools_has_no_step() {
    let body = br#"{"messages":[
        {"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"a"}]},
        {"role":"assistant","content":"done"},
        {"role":"user","content":"now deploy"}
    ]}"#;
    assert_eq!(steps(body, &[], Steps::Newest), "");
    assert_eq!(steps(body, &[], Steps::WholeTurn), "");
    assert_eq!(steps(b"invalid", &[], Steps::Newest), "");
}
