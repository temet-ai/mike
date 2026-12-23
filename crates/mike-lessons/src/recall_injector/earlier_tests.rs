use serde_json::json;

use super::*;

#[test]
fn collect_assistant_text_continue_body_reads_tags_in_the_continued_reply() {
    let reply =
        ContinuedReply::from_value(&json!({"id": "msg_1", "role": "assistant", "content": [
            {"type": "text", "text": "world <mem:recall topic=\"x\"/>"},
            {"type": "tool_use", "id": "t1", "name": "Bash", "input": {}}
        ]}));
    let continue_body = json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": "done"}
        ]}]
    });

    let text = collect_assistant_text(&continue_body, &reply);

    assert!(text.contains("<mem:recall topic=\"x\"/>"));
    assert_eq!(
        collect_assistant_text(&continue_body, &crate::conversation::NO_REPLY),
        ""
    );
}

#[test]
fn collect_assistant_text_tag_in_an_older_reply_is_not_found_again() {
    let body = json!({"messages": [
        {"role": "user", "content": "q1"},
        {"role": "assistant", "content": "earlier <mem:recall topic=\"old\"/>"},
        {"role": "user", "content": "q2"},
        {"role": "assistant", "content": "latest reply, no tag"},
        {"role": "user", "content": "q3"}
    ]});
    assert_eq!(
        collect_assistant_text(&body, &crate::conversation::NO_REPLY),
        "latest reply, no tag"
    );
}
