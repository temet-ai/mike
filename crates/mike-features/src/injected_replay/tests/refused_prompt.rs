use serde_json::json;

use super::repeated_prompt::{
    STEER, answered, assistant, begin, continuing, send, send_bare, send_refused, user, whole,
};
use super::*;
use crate::injected_replay::attempts::AwaitedAnswer;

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

#[test]
fn replay_refused_continuation_tried_twice_is_still_known_in_a_full_resend() {
    let registry = InjectedBlockRegistry::default();
    let refused = continuing("msg_2", "check");
    send_bare(&registry, &continuing("msg_1", "check"));
    send_refused(&registry, &refused, STEER, &answered("No change."));

    let (_, second_try) = replayed(&registry, LANE, &refused);
    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[
            user("start"),
            assistant("No change."),
            user("check"),
            assistant("No change."),
            user("check"),
        ]),
    );

    assert_eq!(second_try.replayed_indices, vec![0]);
    assert_eq!(report.replayed_indices, vec![4]);
}

#[test]
fn replay_answered_continuation_leaves_the_next_equal_prompt_bare() {
    let registry = InjectedBlockRegistry::default();
    begin(&registry);
    send(
        &registry,
        &continuing("msg_1", "check"),
        STEER,
        &answered("No change."),
    );

    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[
            user("start"),
            assistant("No change."),
            user("check"),
            assistant("No change."),
            user("check"),
        ]),
    );

    assert_eq!(report.replayed_indices, vec![2]);
}

#[test]
fn replay_prompt_typed_again_after_an_interrupted_answer_goes_out_bare() {
    let registry = InjectedBlockRegistry::default();
    begin(&registry);
    send_refused(
        &registry,
        &continuing("msg_1", "check"),
        STEER,
        &answered("one"),
    );

    let (_, report) = replayed(
        &registry,
        LANE,
        &whole(&[
            user("start"),
            assistant("one"),
            user("check"),
            assistant("I will first"),
            user("check"),
        ]),
    );

    assert_eq!(report.replayed_indices, vec![2]);
}

#[test]
fn replay_refused_prompt_sent_whole_leaves_the_next_equal_prompt_bare() {
    let registry = InjectedBlockRegistry::default();
    send_bare(&registry, &continuing("msg_1", "check"));
    send_refused(
        &registry,
        &continuing("msg_2", "check"),
        STEER,
        &answered("No change."),
    );
    let mut messages = vec![user("start")];
    for _ in 0..2 {
        messages.extend([assistant("No change."), user("check")]);
    }

    let (_, resent) = replayed(&registry, LANE, &whole(&messages));
    messages.extend([assistant("No change."), user("check")]);
    let (_, next) = replayed(&registry, LANE, &whole(&messages));

    assert_eq!(resent.replayed_indices, vec![4]);
    assert_eq!(next.replayed_indices, vec![4]);
}

#[test]
fn awaited_answer_that_ends_in_a_new_try_stays_outstanding() {
    for reason in [json!(null), json!("refusal"), json!("max_tokens")] {
        let answer = AwaitedAnswer::default();
        answer.given_by(&json!({"stop_reason": reason}));
        assert!(answer.is_outstanding(), "{reason}");
    }
    let answer = AwaitedAnswer::default();
    answer.given_by(&json!({"stop_reason": "end_turn"}));
    assert!(!answer.is_outstanding());
}
