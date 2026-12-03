use std::path::PathBuf;

use super::*;

const SUCCESS_EVENTS: &str = r#"{"event":"init","conversation_id":"f7346cd5-9b42-411a-b502-f551db853d19","init":{"permission_mode":"always-proceed"}}
{"event":"result","result":{"conversation_id":"f7346cd5-9b42-411a-b502-f551db853d19","status":"SUCCESS","response":"Positive\n","duration_seconds":4.26,"num_turns":2,"structured_output":{"confidence":1,"label":"Positive"},"usage":{"input_tokens":28402,"output_tokens":72,"thinking_tokens":49,"cache_read_tokens":24174,"total_tokens":28474}}}
"#;

const ERROR_EVENTS: &str = r#"{"event":"init","conversation_id":"c1","init":{}}
{"event":"result","result":{"conversation_id":"c1","status":"ERROR","response":"","error":"quota exhausted for Gemini models","num_turns":0,"usage":{"input_tokens":0,"output_tokens":0}}}
"#;

#[test]
fn exec_args_send_the_prompt_on_stdin_with_every_tool_denied() {
    let args = exec_args(
        "gemini-4-hydrogen-low",
        &PathBuf::from("/tmp/w"),
        DEFAULT_TIMEOUT,
    );
    let pair = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    assert_eq!(pair("--model").as_deref(), Some("gemini-4-hydrogen-low"));
    assert_eq!(pair("--input-format").as_deref(), Some("stream-json"));
    assert_eq!(pair("--output-format").as_deref(), Some("stream-json"));
    assert_eq!(pair("--json-schema").as_deref(), Some("/tmp/w/schema.json"));
    assert_eq!(pair("--print-timeout").as_deref(), Some("120s"));
    assert_eq!(args.last().map(String::as_str), Some("-p="));
    let settings: Value =
        serde_json::from_str(&pair("--settings").unwrap_or_default()).unwrap_or(Value::Null);
    let deny: Vec<&str> = settings
        .pointer("/permissions/deny")
        .and_then(Value::as_array)
        .map(|rules| rules.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for rule in [
        "command(*)",
        "read_file(*)",
        "write_file(*)",
        "mcp(*)",
        "read_url(*)",
    ] {
        assert!(deny.contains(&rule), "{rule} missing from {deny:?}");
    }
}

#[test]
fn stdin_message_is_one_user_event_line_holding_both_parts() {
    let bytes = stdin_message("label it", "the text");
    let line = String::from_utf8(bytes).unwrap_or_default();
    assert!(line.ends_with('\n'));
    let event: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
    assert_eq!(event["event"], "user");
    let content = event["message"]["content"].as_str().unwrap_or("");
    assert!(content.contains("<instructions>\nlabel it\n</instructions>"));
    assert!(content.ends_with("the text"));
}

#[test]
fn completion_payload_success_carries_structured_output_and_usage() {
    let result = result_of(SUCCESS_EVENTS).unwrap_or(Value::Null);
    let payload = completion_payload("gemini-4-hydrogen-low", &result);
    let payload = payload.unwrap_or(Value::Null);
    let content = payload["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("");
    let parsed: Value = serde_json::from_str(content).unwrap_or(Value::Null);
    assert_eq!(parsed["label"], "Positive");
    assert_eq!(payload["id"], "f7346cd5-9b42-411a-b502-f551db853d19");
    assert_eq!(payload["usage"]["prompt_tokens"], 28402);
    assert_eq!(payload["usage"]["completion_tokens"], 72);
    assert_eq!(
        payload["usage"]["prompt_tokens_details"]["cached_tokens"],
        24174
    );
}

#[test]
fn completion_payload_error_status_returns_the_error_text() {
    let result = result_of(ERROR_EVENTS).unwrap_or(Value::Null);
    let err = completion_payload("m", &result).err().unwrap_or_default();
    assert!(err.contains("ERROR"), "{err}");
    assert!(err.contains("quota exhausted"), "{err}");
}

#[test]
fn completion_payload_without_structured_output_is_an_error() {
    let result = json!({"status": "SUCCESS", "response": "plain text"});
    let err = completion_payload("m", &result).err().unwrap_or_default();
    assert!(err.contains("no structured output"), "{err}");
}

#[test]
fn failure_message_prefers_the_result_error_over_stderr() {
    assert_eq!(
        failure_message(ERROR_EVENTS, "ignored"),
        "quota exhausted for Gemini models"
    );
}

#[test]
fn failure_message_without_a_result_falls_back_to_stderr() {
    assert_eq!(failure_message("not json\n", "  boom \n"), "boom");
}

#[test]
fn conversation_id_is_read_from_the_first_event_that_names_one() {
    assert_eq!(
        conversation_id(SUCCESS_EVENTS).as_deref(),
        Some("f7346cd5-9b42-411a-b502-f551db853d19")
    );
    assert_eq!(
        conversation_id("{\"event\":\"init\",\"conversation_id\":\"\"}"),
        None
    );
}
