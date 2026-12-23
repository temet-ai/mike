use serde_json::{Value, json};

use super::*;

const STEER: &str = "<system-reminder source=\"proxy-steerer\">\nlook again\n</system-reminder>";

fn user(text: &str) -> Value {
    json!({"role": "user", "content": [{"type": "text", "text": text}]})
}

fn assistant(text: &str) -> Value {
    json!({"role": "assistant", "content": [{"type": "text", "text": text}]})
}

fn continuing(previous: &str, text: &str) -> Vec<u8> {
    json!({
        "thread": {"type": "continue", "previous_message_id": previous},
        "messages": [user(text)]
    })
    .to_string()
    .into_bytes()
}

fn whole(messages: &[Value]) -> Vec<u8> {
    json!({"thread": {"type": "create"}, "messages": messages})
        .to_string()
        .into_bytes()
}

fn answered(text: &str) -> ContinuedReply {
    ContinuedReply::from_value(&assistant(text))
}

fn send(registry: &InjectedBlockRegistry, body: &[u8], block: &str, reply: &ContinuedReply) {
    let sent = append_block_to_last_user_message(body, block).unwrap_or_default();
    assert!(!registry.capture(LANE, body, &sent, reply).is_empty());
}

fn blocks_in(body: &[u8]) -> Vec<Vec<String>> {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|message| {
            message["content"]
                .as_array()
                .into_iter()
                .flatten()
                .skip(1)
                .filter_map(|block| block["text"].as_str().map(str::to_owned))
                .collect()
        })
        .collect()
}

#[test]
fn replay_same_prompt_in_a_later_continuation_leaves_the_old_block_out() {
    let registry = InjectedBlockRegistry::default();
    let sent = continuing("msg_1", "continue");
    send(&registry, &sent, STEER, &answered("Done."));
    let later = continuing("msg_7", "continue");
    send(&registry, &later, LESSON, &answered("Done."));
    let last = continuing("msg_9", "continue");

    let (out, report) = replayed(&registry, LANE, &last);

    assert!(report.replayed_indices.is_empty());
    assert_eq!(out, last);
}

#[test]
fn replay_same_continuation_sent_again_carries_its_block() {
    for reply in [NO_REPLY.clone(), answered("one")] {
        let registry = InjectedBlockRegistry::default();
        let body = continuing("msg_1", "continue");
        send(&registry, &body, STEER, &reply);
        send(&registry, &continuing("msg_7", "continue"), LESSON, &reply);

        let (out, _) = replayed(&registry, LANE, &body);

        assert_eq!(blocks_in(&out), vec![vec![STEER.to_owned()]]);
    }
}

#[test]
fn replay_full_resend_of_the_message_that_was_refused_carries_its_block() {
    let registry = InjectedBlockRegistry::default();
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );

    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[user("start"), assistant("one"), user("continue")]),
    );

    assert_eq!(report.replayed_indices, vec![2]);
}

#[test]
fn replay_newest_tool_result_is_matched_by_its_content_alone() {
    let result = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}
    ]});
    let registry = InjectedBlockRegistry::default();
    let continued = json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [result]
    });
    send(
        &registry,
        continued.to_string().as_bytes(),
        STEER,
        &NO_REPLY,
    );

    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[user("start"), assistant("one"), result.clone()]),
    );

    assert_eq!(report.replayed_indices, vec![2]);
}

#[test]
fn replay_full_resend_with_a_new_repeat_of_the_prompt_keeps_the_block_where_it_was_sent() {
    let registry = InjectedBlockRegistry::default();
    let first = whole(&[user("continue")]);
    send(&registry, &first, STEER, &NO_REPLY);

    let (out, report) = replayed(
        &registry,
        LANE,
        &whole(&[user("continue"), assistant("one"), user("continue")]),
    );

    assert_eq!(report.replayed_indices, vec![0]);
    assert_eq!(blocks_in(&out)[2], Vec::<String>::new());
}

#[test]
fn replay_full_resend_after_continuations_restores_each_repeat_with_its_own_block() {
    let registry = InjectedBlockRegistry::default();
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );
    send(
        &registry,
        &continuing("msg_3", "continue"),
        LESSON,
        &answered("three"),
    );

    let (out, report) = replayed(
        &registry,
        LANE,
        &whole(&[
            user("start"),
            assistant("one"),
            user("continue"),
            assistant("two"),
            user("continue"),
            assistant("three\n"),
            user("continue"),
            assistant("four"),
            user("continue"),
        ]),
    );

    assert_eq!(report.replayed_indices, vec![2, 6]);
    let blocks = blocks_in(&out);
    assert_eq!(blocks[2], vec![STEER.to_owned()]);
    assert_eq!(blocks[6], vec![LESSON.to_owned()]);
}

#[test]
fn replay_full_resend_whose_replies_read_differently_still_restores_the_history() {
    let registry = InjectedBlockRegistry::default();
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );

    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[
            user("start"),
            assistant("shortened by the client"),
            user("continue"),
            assistant("two"),
            user("continue"),
        ]),
    );

    assert_eq!(report.replayed_indices, vec![2]);
}

#[test]
fn replay_prompt_typed_again_after_compaction_leaves_the_old_block_out() {
    let registry = InjectedBlockRegistry::default();
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );

    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[user("summary"), assistant("noted"), user("continue")]),
    );

    assert!(report.replayed_indices.is_empty());
}
