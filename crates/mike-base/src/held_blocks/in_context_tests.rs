use super::{InContext, in_context};

const SOURCE: &str = "proxy-in-context-test";
const MARKER: &str = "[in-context-marker]";

fn continuation(text: &str) -> Vec<u8> {
    serde_json::json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [{"role": "user", "content": text}]
    })
    .to_string()
    .into_bytes()
}

#[test]
fn in_context_unknown_session_on_a_continuation_is_unknown() {
    let session = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        in_context(&session, SOURCE, &continuation("next"), MARKER),
        InContext::Unknown
    );
}

#[test]
fn in_context_unknown_session_with_the_marker_in_the_body_is_held() {
    let session = uuid::Uuid::new_v4().to_string();
    let body = continuation(&format!("hello {MARKER}"));
    assert_eq!(in_context(&session, SOURCE, &body, MARKER), InContext::Held);
}

#[test]
fn in_context_unknown_session_on_a_whole_body_is_not_held() {
    let session = uuid::Uuid::new_v4().to_string();
    let body = br#"{"messages":[{"role":"user","content":"hi"}]}"#;
    assert_eq!(
        in_context(&session, SOURCE, body, MARKER),
        InContext::NotHeld
    );
}

#[test]
fn in_context_session_the_record_knows_follows_the_record() {
    let session = uuid::Uuid::new_v4().to_string();
    let create = br#"{"thread":{"type":"create"},"messages":[{"role":"user","content":"hi"}]}"#;
    super::super::begin(&session, 1, create);
    assert_eq!(
        in_context(&session, SOURCE, &continuation("next"), MARKER),
        InContext::NotHeld
    );
}
