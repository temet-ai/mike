use serde_json::{Value, json};

use super::tests_support::ts;
use super::*;

const FILE: &str = "fn main() {}";

fn read_call(id: &str) -> Value {
    json!({"role": "assistant", "content": [
        {"type": "tool_use", "id": id, "name": "Read", "input": {"file_path": "/tmp/a.rs"}}
    ]})
}

fn result_of(id: &str, content: &str) -> Value {
    json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": id, "content": content}
    ]})
}

fn summary() -> Value {
    json!({"role": "user", "content": [
        {"type": "text", "text": "This session is being continued from a previous conversation"}
    ]})
}

fn whole(messages: &[Value]) -> Value {
    json!({"messages": messages})
}

#[derive(Default)]
struct Session {
    index: SessionDedupIndex,
    stats: SessionDedupStats,
}

impl Session {
    fn send(&mut self, body: &Value) -> Option<Value> {
        self.send_after(body, None)
    }

    fn send_after(&mut self, body: &Value, continued_reply: Option<&Value>) -> Option<Value> {
        let input = DedupInput {
            body,
            continued_reply,
        };
        rewrite(input, &mut self.index, &mut self.stats, ts()).1
    }

    fn continue_with_read(&mut self, id: &str) -> Option<Value> {
        let body = json!({
            "thread": {"type": "continue", "previous_message_id": "msg_1"},
            "messages": [result_of(id, FILE)]
        });
        self.send_after(&body, Some(&read_call(id)))
    }
}

fn last_result(body: &Value) -> Option<&str> {
    body["messages"].as_array()?.last()?["content"][0]["content"].as_str()
}

#[test]
fn rewrite_first_read_sent_again_keeps_the_content() {
    let mut session = Session::default();
    let body = whole(&[read_call("t1"), result_of("t1", FILE)]);
    session.send(&body);

    assert_eq!(session.send(&body), None);
    assert_eq!(session.stats.hit_count, 0);
}

#[test]
fn rewrite_duplicate_read_sent_again_names_the_same_earlier_read() {
    let mut session = Session::default();
    session.send(&whole(&[read_call("t1"), result_of("t1", FILE)]));
    let body = whole(&[
        read_call("t1"),
        result_of("t1", FILE),
        read_call("t2"),
        result_of("t2", FILE),
    ]);

    let first = session.send(&body);
    let again = session.send(&body);

    let stub = first.as_ref().and_then(last_result).unwrap_or_default();
    assert!(stub.contains("tool_use_id t1"), "{stub}");
    assert_eq!(first, again);
}

#[test]
fn rewrite_read_after_compaction_keeps_the_content() {
    let mut session = Session::default();
    session.send(&whole(&[read_call("t1"), result_of("t1", FILE)]));

    let body = whole(&[summary(), read_call("t9"), result_of("t9", FILE)]);

    assert_eq!(session.send(&body), None);
}

#[test]
fn rewrite_continued_read_after_compaction_keeps_the_content() {
    let mut session = Session::default();
    session.send(&whole(&[read_call("t1"), result_of("t1", FILE)]));
    session.send(&whole(&[summary()]));

    assert_eq!(session.continue_with_read("t9"), None);
}

#[test]
fn rewrite_earlier_result_cleared_by_the_client_keeps_the_content() {
    let mut session = Session::default();
    session.send(&whole(&[read_call("t1"), result_of("t1", FILE)]));

    let body = whole(&[
        read_call("t1"),
        result_of("t1", "[Old tool result content cleared]"),
        read_call("t2"),
        result_of("t2", FILE),
    ]);

    assert_eq!(session.send(&body), None);
}

#[test]
fn rewrite_third_read_in_a_continuation_names_the_read_that_holds_the_content() {
    let mut session = Session::default();
    session.send(&whole(&[read_call("t1"), result_of("t1", FILE)]));
    session.continue_with_read("t2");

    let third = session.continue_with_read("t3");

    let stub = third.as_ref().and_then(last_result).unwrap_or_default();
    assert!(stub.contains("tool_use_id t1"), "{stub}");
}

#[test]
fn rewrite_reads_around_a_command_sent_again_keeps_both() {
    let mut session = Session::default();
    let body = whole(&[
        json!({"role": "assistant", "content": [
            {"type": "tool_use", "id": "t1", "name": "Read", "input": {"file_path": "/tmp/a.rs"}},
            {"type": "tool_use", "id": "b1", "name": "Bash", "input": {"command": "wc -l /tmp/a.rs"}},
            {"type": "tool_use", "id": "t2", "name": "Read", "input": {"file_path": "/tmp/a.rs"}}
        ]}),
        json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": FILE},
            {"type": "tool_result", "tool_use_id": "b1", "content": "1 /tmp/a.rs"},
            {"type": "tool_result", "tool_use_id": "t2", "content": FILE}
        ]}),
    ]);

    assert_eq!(session.send(&body), None);
    assert_eq!(session.send(&body), None);
}

#[test]
fn rewrite_after_a_short_result_was_cleared_to_the_same_length_keeps_the_content() {
    let mut session = Session::default();
    let cleared = "[Old tool result content cleared]";
    let file = "x".repeat(cleared.len());
    session.send(&whole(&[read_call("t1"), result_of("t1", &file)]));

    let body = whole(&[
        read_call("t1"),
        result_of("t1", cleared),
        read_call("t2"),
        result_of("t2", &file),
    ]);
    assert_eq!(session.send(&body), None);
}
