use serde_json::json;

use super::{Captured, continues, prior_with, signals_with};

const PROMPT: &str = "check the nightly run";

fn continuation() -> Vec<u8> {
    json!({
        "thread": {"type": "continue", "previous_message_id": "msg_8001"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": PROMPT}]}]
    })
    .to_string()
    .into_bytes()
}

#[test]
fn text_origin_captured_continuation_takes_prompts_reply_and_schedulers_from_the_capture() {
    let body = continuation();
    let captured = Captured {
        prompts: vec![PROMPT.to_owned(), "schedule a check".to_owned()],
        reply: "Scheduled; I will look again at six.".to_owned(),
        scheduled: vec![("ScheduleWakeup".to_owned(), PROMPT.to_owned())],
    };

    let prior = prior_with(&body, &captured);
    let signals = signals_with(&body, PROMPT, &captured);

    assert!(continues(&body));
    assert_eq!(prior.user_message, PROMPT);
    assert_eq!(
        prior.assistant_reply,
        "Scheduled; I will look again at six."
    );
    assert_eq!(signals.sent_before, 1);
    assert_eq!(signals.scheduled_by.as_deref(), Some("ScheduleWakeup"));
}

#[test]
fn text_origin_captured_full_body_is_left_to_the_body() {
    let body = json!({"messages": [{"role": "user", "content": PROMPT}]}).to_string();

    assert!(!continues(body.as_bytes()));
}
