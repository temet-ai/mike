use serde_json::json;

use super::{Captured, prior_with, signals_with};
use crate::store::RequestStore;
use crate::store::models::RequestId;
use crate::store::tests::{make_test_request, small_policy};
use crate::types::ToolCall;

const SESSION: &str = "sess-text-origin";

fn store_with_history() -> RequestStore {
    let mut store = RequestStore::new(small_policy(20));
    let mut first = make_test_request(Some(RequestId::from_raw(8_001)), SESSION);
    first.human_prompt = "check the nightly run".to_owned();
    first.tool_calls = vec![ToolCall {
        tool_id: "t1".to_owned(),
        name: "ScheduleWakeup".to_owned(),
        input_json: r#"{"prompt":"check the nightly run"}"#.to_owned(),
        complete: true,
    }];
    store.insert(first);
    store.remember_reply(
        RequestId::from_raw(8_001),
        &json!({"id": "msg_8001", "role": "assistant", "content": [
            {"type": "text", "text": "Scheduled; I will look again at six."}
        ]}),
    );
    store
}

fn continuation(prompt: &str) -> Vec<u8> {
    json!({
        "thread": {"type": "continue", "previous_message_id": "msg_8001"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": prompt}]}]
    })
    .to_string()
    .into_bytes()
}

#[test]
fn text_origin_captured_continuation_without_rebuilt_turns_reads_prompts_reply_and_schedulers() {
    let store = store_with_history();
    let body = continuation("check the nightly run");

    let captured = store.text_origin_captured(SESSION, RequestId::from_raw(8_002), &body);
    let prior = prior_with(&body, &captured);
    let signals = signals_with(&body, "check the nightly run", &captured);

    assert_eq!(prior.user_message, "check the nightly run");
    assert_eq!(
        prior.assistant_reply,
        "Scheduled; I will look again at six."
    );
    assert_eq!(signals.sent_before, 1);
    assert_eq!(signals.scheduled_by.as_deref(), Some("ScheduleWakeup"));
}

#[test]
fn text_origin_captured_full_body_is_left_to_the_body() {
    let store = store_with_history();
    let body = json!({"messages": [
        {"role": "user", "content": "check the nightly run"}
    ]})
    .to_string();
    assert_eq!(
        store.text_origin_captured(SESSION, RequestId::from_raw(8_002), body.as_bytes()),
        Captured::default()
    );
}
