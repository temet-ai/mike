use serde_json::{Value, json};

use super::*;
use crate::store::models::RequestId;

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

fn begin(registry: &InjectedBlockRegistry) {
    send_bare(registry, &whole(&[user("start")]));
}

fn send_bare(registry: &InjectedBlockRegistry, body: &[u8]) {
    assert!(
        registry
            .replay(LANE, body)
            .is_none_or(|(_, report)| report.replayed_indices.is_empty())
    );
}

fn send(registry: &InjectedBlockRegistry, body: &[u8], block: &str, reply: &ContinuedReply) {
    let request = send_refused(registry, body, block, reply);
    registry.answered(request);
}

fn send_refused(
    registry: &InjectedBlockRegistry,
    body: &[u8],
    block: &str,
    reply: &ContinuedReply,
) -> RequestId {
    send_bare(registry, body);
    let sent = append_block_to_last_user_message(body, block).unwrap_or_default();
    assert!(!registry.capture(LANE, body, &sent, reply).is_empty());
    let request = RequestId::next();
    registry.sent_by(LANE, request);
    request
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
    begin(&registry);
    send_refused(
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
    begin(&registry);
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );
    send_bare(&registry, &continuing("msg_2", "continue"));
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
    begin(&registry);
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
fn replay_prompt_typed_again_after_compaction_stays_bare_in_later_requests_too() {
    let registry = InjectedBlockRegistry::default();
    begin(&registry);
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );
    let mut messages = vec![user("summary"), assistant("noted"), user("continue")];
    send_bare(&registry, &whole(&messages));

    messages.extend([assistant("two"), user("next")]);

    send_bare(&registry, &whole(&messages));
}

#[test]
fn replay_whole_conversation_with_the_same_words_after_the_same_reply_keeps_one_block() {
    let registry = InjectedBlockRegistry::default();
    let mut messages = vec![user("start"), assistant("No change."), user("check")];
    send(&registry, &whole(&messages), STEER, &NO_REPLY);

    for _ in 0..2 {
        messages.extend([assistant("No change."), user("check")]);

        let (_, report) = replayed(&registry, LANE, &whole(&messages));

        assert_eq!(report.replayed_indices, vec![2]);
    }
}

#[test]
fn replay_full_resend_of_equal_prompts_after_equal_replies_keeps_one_block_in_one_place() {
    let registry = InjectedBlockRegistry::default();
    begin(&registry);
    send_bare(&registry, &continuing("msg_1", "check"));
    let steered = continuing("msg_2", "check");
    send(&registry, &steered, STEER, &answered("No change."));
    send_bare(&registry, &continuing("msg_3", "check"));

    let mut messages = vec![user("start")];
    for _ in 0..4 {
        messages.extend([assistant("No change."), user("check")]);
    }
    let (_, first) = replayed(&registry, LANE, &whole(&messages));
    messages.extend([assistant("No change."), user("check")]);
    let (_, second) = replayed(&registry, LANE, &whole(&messages));

    assert_eq!(first.replayed_indices, vec![6]);
    assert_eq!(second.replayed_indices, vec![6]);
}

#[test]
fn replay_two_equal_prompts_after_one_reply_carry_one_block() {
    let registry = InjectedBlockRegistry::default();
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );
    let body = json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [user("continue"), {"role": "system", "content": "note"}, user("continue")]
    });

    let (_, report) = replayed(&registry, LANE, body.to_string().as_bytes());

    assert_eq!(report.replayed_indices, vec![2]);
}

#[test]
fn replay_same_whole_body_sent_twice_gives_the_same_bytes() {
    let registry = InjectedBlockRegistry::default();
    begin(&registry);
    send(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );
    let body = whole(&[
        user("start"),
        assistant("shortened by the client"),
        user("continue"),
        assistant("two"),
        user("continue"),
    ]);

    let (first, report) = replayed(&registry, LANE, &body);
    let (second, _) = replayed(&registry, LANE, &body);

    assert_eq!(report.replayed_indices, vec![2]);
    assert_eq!(first, second);
}

#[test]
fn replay_steered_message_kept_by_compaction_keeps_its_block_after_a_repeat() {
    let registry = InjectedBlockRegistry::default();
    let before = [
        user("start"),
        assistant("zero"),
        user("look"),
        assistant("one"),
        user("continue"),
    ];
    send(&registry, &whole(&before), STEER, &NO_REPLY);
    let mut messages = vec![
        user("summary"),
        assistant("one"),
        user("continue"),
        assistant("two"),
        user("continue"),
    ];
    let (_, first) = replayed(&registry, LANE, &whole(&messages));
    messages.extend([assistant("three"), user("next")]);

    let (_, second) = replayed(&registry, LANE, &whole(&messages));

    assert_eq!(first.replayed_indices, vec![2]);
    assert_eq!(second.replayed_indices, vec![2]);
}

#[test]
fn replay_refused_first_message_after_a_restart_leaves_the_earlier_repeat_alone() {
    let registry = InjectedBlockRegistry::default();
    send_bare(&registry, &continuing("msg_3", "continue"));
    send_refused(
        &registry,
        &continuing("msg_9", "continue"),
        STEER,
        &NO_REPLY,
    );

    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[
            user("start"),
            assistant("three"),
            user("continue"),
            assistant("nine"),
            user("continue"),
        ]),
    );

    assert_eq!(report.replayed_indices, vec![4]);
}

#[test]
fn replay_refused_repeat_after_an_equal_reply_leaves_the_earlier_one_alone() {
    let registry = InjectedBlockRegistry::default();
    send_bare(&registry, &continuing("msg_1", "check"));
    send_refused(
        &registry,
        &continuing("msg_2", "check"),
        STEER,
        &answered("No change."),
    );
    let messages = whole(&[
        user("start"),
        assistant("No change."),
        user("check"),
        assistant("No change."),
        user("check"),
    ]);

    let (_, refused_again) = replayed(&registry, LANE, &messages);
    let (_, report) = replayed(&registry, LANE, &messages);

    assert_eq!(refused_again.replayed_indices, vec![4]);
    assert_eq!(report.replayed_indices, vec![4]);
}

#[test]
fn replay_refused_prompt_withdrawn_and_typed_again_later_goes_out_bare() {
    let registry = InjectedBlockRegistry::default();
    send_refused(
        &registry,
        &continuing("msg_1", "continue"),
        STEER,
        &answered("one"),
    );
    let mut messages = vec![user("start"), assistant("one"), user("look")];
    send_bare(&registry, &whole(&messages));
    messages.extend([assistant("two"), user("continue")]);

    send_bare(&registry, &whole(&messages));
}

fn steered_check_then_compacted(registry: &InjectedBlockRegistry) -> Vec<Value> {
    let before = [
        user("start"),
        assistant("looking"),
        user("look"),
        assistant("No change."),
        user("check"),
    ];
    send(registry, &whole(&before), STEER, &NO_REPLY);
    vec![user("summary"), assistant("No change."), user("check")]
}

#[test]
fn replay_new_prompts_after_compaction_and_an_equal_reply_go_out_bare() {
    let registry = InjectedBlockRegistry::default();
    let mut messages = steered_check_then_compacted(&registry);

    send_bare(&registry, &whole(&messages));
    messages.extend([assistant("No change."), user("check")]);
    send_bare(&registry, &whole(&messages));
}

#[test]
fn replay_full_resend_after_a_side_call_finds_the_message_that_was_steered() {
    let registry = InjectedBlockRegistry::default();
    begin(&registry);
    for id in ["msg_1", "msg_2"] {
        send_bare(&registry, &continuing(id, "check"));
    }
    send_bare(&registry, &whole(&[user("name this session")]));
    send(
        &registry,
        &continuing("msg_3", "check"),
        STEER,
        &answered("No change."),
    );
    send_bare(&registry, &continuing("msg_4", "check"));
    let mut messages = vec![user("start")];
    for _ in 0..4 {
        messages.extend([assistant("No change."), user("check")]);
    }

    let (_, report) = replayed(&registry, LANE, &whole(&messages));

    assert_eq!(report.replayed_indices, vec![6]);
}

#[test]
fn replay_rewound_conversation_leaves_an_earlier_repeat_bare() {
    let registry = InjectedBlockRegistry::default();
    let mut messages = vec![user("start"), assistant("one"), user("continue")];
    send_bare(&registry, &whole(&messages));
    messages.extend([assistant("two"), user("continue")]);
    send(&registry, &whole(&messages), STEER, &NO_REPLY);

    messages.truncate(4);
    messages.push(user("look"));

    send_bare(&registry, &whole(&messages));
}

#[test]
fn replay_first_words_said_again_after_compaction_go_out_bare() {
    let registry = InjectedBlockRegistry::default();
    send(&registry, &whole(&[user("continue")]), STEER, &NO_REPLY);

    send_bare(&registry, &whole(&[user("summary"), user("continue")]));
}
