use uuid::Uuid;

use super::{CHARS_KEPT, PROMPTS_KEPT, newest_first, note};
use crate::store::models::{InterceptedRequest, ThreadLink};
use crate::store::tests::make_test_request;

fn request(session: &str, prompt: &str, previous: &str) -> InterceptedRequest {
    let mut req = make_test_request(None, session);
    req.turn_origin = "primary".to_owned();
    req.human_prompt = prompt.to_owned();
    req.thread = ThreadLink::from_body(
        serde_json::json!({"thread": {"type": "continue", "previous_message_id": previous}})
            .to_string()
            .as_bytes(),
    );
    req
}

#[test]
fn note_main_lane_prompts_are_kept_newest_first_and_a_retry_once() {
    let session = Uuid::new_v4().to_string();
    note(&request(&session, "first ask", "msg_1"));
    note(&request(&session, "yes", "msg_2"));
    note(&request(&session, "yes", "msg_2"));
    note(&request(&session, "yes", "msg_3"));

    assert_eq!(newest_first(&session, 10), ["yes", "yes", "first ask"]);
    assert_eq!(newest_first(&session, 1), ["yes"]);
}

#[test]
fn note_other_lanes_tool_steps_and_empty_prompts_are_left_out() {
    let session = Uuid::new_v4().to_string();
    let mut sidecar = request(&session, "title please", "msg_1");
    sidecar.turn_origin = "title_sidecar".to_owned();
    let mut agent = request(&session, "review the parser", "msg_1");
    agent.claude_code_agent_id = Some("agent-1".to_owned());
    let mut tool_step = request(&session, "output of a tool", "msg_1");
    tool_step.is_tool_loop = true;
    for left_out in [sidecar, agent, tool_step, request(&session, "  ", "msg_1")] {
        note(&left_out);
    }

    assert!(newest_first(&session, 10).is_empty());
}

#[test]
fn note_long_session_keeps_the_last_prompts_and_the_end_of_a_long_one() {
    let session = Uuid::new_v4().to_string();
    for turn in 0..=PROMPTS_KEPT {
        note(&request(
            &session,
            &format!("ask {turn}"),
            &format!("msg_{turn}"),
        ));
    }
    let long = format!("{}the end", "\u{e9}".repeat(CHARS_KEPT));
    note(&request(&session, &long, "msg_long"));

    let kept = newest_first(&session, 100);

    assert_eq!(kept.len(), PROMPTS_KEPT);
    assert_eq!(kept[0].chars().count(), CHARS_KEPT);
    assert!(kept[0].ends_with("the end"));
    assert_eq!(kept[1], format!("ask {PROMPTS_KEPT}"));
}
