use serde_json::{Value, json};

use super::{earlier_messages, new_messages};
use crate::lesson_delivery::origin::{TETHER_LESSON_PREFIX, tether_line_ids};

fn line(lesson: i64) -> Value {
    let text = format!("{TETHER_LESSON_PREFIX}[lesson:{lesson}] [correction]: a \"rule\"");
    json!({"role": "system", "content": [{"type": "text", "text": text}]})
}

fn ids(body: &Value) -> Vec<i64> {
    tether_line_ids(&new_messages(body.to_string().as_bytes()))
}

#[test]
fn new_messages_of_a_whole_body_are_those_after_the_last_answer() {
    let answer = json!({"role": "assistant", "content": "done"});
    let body = json!({"messages": [line(1), answer, line(2), answer, line(3), line(4)]});
    assert_eq!(ids(&body), [3, 4]);
    let answered_last = json!({"messages": [line(1), answer]});
    assert_eq!(ids(&answered_last), [0_i64; 0]);
}

#[test]
fn new_messages_of_a_body_without_an_answer_are_all_of_them() {
    assert_eq!(ids(&json!({"messages": [line(1), line(2)]})), [1, 2]);
}

#[test]
fn new_messages_of_a_continued_thread_are_all_of_them() {
    let body = json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [line(1), {"role": "assistant", "content": "kept"}, line(2)]
    });
    assert_eq!(ids(&body), [1, 2]);
}

#[test]
fn new_messages_of_a_body_that_does_not_read_are_the_body() {
    let broken = format!("{{\"messages\": \"{TETHER_LESSON_PREFIX}");
    assert_eq!(&*new_messages(broken.as_bytes()), broken.as_bytes());
}

#[test]
fn earlier_messages_are_those_before_the_last_answer() {
    let answer = json!({"role": "assistant", "content": "done"});
    let earlier = |body: Value| {
        earlier_messages(body.to_string().as_bytes()).map(|body| tether_line_ids(&body))
    };
    let whole = json!({"messages": [line(1), answer, line(2), answer, line(3)]});
    assert_eq!(earlier(whole), Some(vec![1, 2]));
    assert_eq!(earlier(json!({"messages": [line(1), line(2)]})), None);
    let continued = json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [line(1), answer, line(2)]
    });
    assert_eq!(earlier(continued), None);
}
