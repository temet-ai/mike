use std::sync::Arc;

use serde_json::json;

use super::HeldReplies;

fn reply(text: &str) -> super::Message {
    let raw = serde_json::value::to_raw_value(&json!({"role": "assistant", "content": text}));
    Arc::from(raw.unwrap_or_else(|_| serde_json::value::RawValue::NULL.to_owned()))
}

#[test]
fn put_same_message_twice_keeps_one_entry_with_the_newer_reply() {
    let mut held = HeldReplies::default();
    held.put("msg_1".to_owned(), reply("first"));
    held.put("msg_1".to_owned(), reply("second"));
    assert_eq!(held.len(), 1);
    assert!(
        held.get("msg_1")
            .is_some_and(|r| r.get().contains("second"))
    );
}

#[test]
fn put_past_the_count_cap_drops_the_oldest_reply() {
    let mut held = HeldReplies::default();
    for n in 0..=super::MAX_REPLIES {
        held.put(format!("msg_{n}"), reply("r"));
    }
    assert_eq!(held.len(), super::MAX_REPLIES);
    assert!(held.get("msg_0").is_none());
    assert!(held.get(&format!("msg_{}", super::MAX_REPLIES)).is_some());
}

#[test]
fn remember_reply_without_a_message_id_is_not_held() {
    let mut store = crate::store::RequestStore::new(crate::store::tests::small_policy(4));
    store.remember_reply(&json!({"role": "assistant", "content": "no id"}));
    store.remember_reply(&json!({"id": "msg_2", "role": "assistant", "content": "with id"}));
    assert_eq!(store.held_replies.len(), 1);
}
