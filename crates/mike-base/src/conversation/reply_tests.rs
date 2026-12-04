use serde_json::json;

use super::ContinuedReply;
use crate::store::RequestStore;
use crate::store::models::RequestId;
use crate::store::tests::small_policy;

fn continue_body(previous: &str) -> Vec<u8> {
    json!({
        "thread": {"type": "continue", "previous_message_id": previous},
        "messages": [{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": "ok"}
        ]}]
    })
    .to_string()
    .into_bytes()
}

#[test]
fn continued_reply_previous_message_in_reply_map_is_found_without_its_request() -> anyhow::Result<()>
{
    let mut store = RequestStore::new(small_policy(10));
    let reply = json!({"id": "msg_7", "role": "assistant", "content": [
        {"type": "text", "text": "done <mem:recall topic=\"x\"/>"}
    ]});
    store.remember_reply(RequestId::from_raw(70), &reply);

    let found = store.continued_reply(&continue_body("msg_7"));

    let Some(value) = found.value() else {
        anyhow::bail!("the reply remembered under msg_7 must be found");
    };
    assert_eq!(value["content"][0]["text"], reply["content"][0]["text"]);
    assert!(!store.continued_reply(&continue_body("msg_8")).is_known());
    Ok(())
}

#[test]
fn continued_reply_body_without_continue_thread_is_none() {
    let mut store = RequestStore::new(small_policy(10));
    store.remember_reply(
        RequestId::from_raw(71),
        &json!({"id": "msg_9", "role": "assistant", "content": []}),
    );
    let create = json!({
        "thread": {"type": "create"},
        "messages": [{"role": "user", "content": "hi"}]
    })
    .to_string();
    assert!(!store.continued_reply(create.as_bytes()).is_known());
}

#[test]
fn has_thinking_reply_with_thinking_block_is_true() {
    let thinking = ContinuedReply::from_value(&json!({"role": "assistant", "content": [
        {"type": "thinking", "thinking": "hm", "signature": "s"},
        {"type": "text", "text": "a"}
    ]}));
    let plain = ContinuedReply::from_value(&json!({"role": "assistant", "content": [
        {"type": "text", "text": "thinking about it"}
    ]}));
    assert!(thinking.has_thinking());
    assert!(!plain.has_thinking());
}

#[test]
fn latest_assistant_body_with_assistant_prefers_body_over_reply() {
    let reply = ContinuedReply::from_value(&json!({"role": "assistant", "content": "reply"}));
    let with_assistant = [
        json!({"role": "assistant", "content": "in body"}),
        json!({"role": "user", "content": "next"}),
    ];
    let without = [json!({"role": "user", "content": "next"})];
    assert_eq!(
        reply
            .latest_assistant(&with_assistant)
            .map(|m| &m["content"]),
        Some(&json!("in body"))
    );
    assert_eq!(
        reply.latest_assistant(&without).map(|m| &m["content"]),
        Some(&json!("reply"))
    );
}
