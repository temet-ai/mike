use super::{CHARS_HELD, PROMPTS_HELD};
use crate::store::RequestStore;
use crate::store::models::InterceptedRequest;
use crate::store::tests::{make_test_request, small_policy};

const SESSION: &str = "sess-prompts";

fn typed(prompt: &str) -> InterceptedRequest {
    let mut req = make_test_request(None, SESSION);
    req.turn_origin = "primary".to_owned();
    req.human_prompt = prompt.to_owned();
    req
}

fn holding(requests: impl IntoIterator<Item = InterceptedRequest>) -> RequestStore {
    let mut store = RequestStore::new(small_policy(20));
    for req in requests {
        store.hold_prompt(&req);
    }
    store
}

fn held(store: &RequestStore) -> Vec<String> {
    store.session_prompts.of(SESSION).newest(100)
}

fn saved(prompts: &[&str]) -> Vec<String> {
    prompts.iter().map(|&prompt| prompt.to_owned()).collect()
}

#[test]
fn hold_prompt_main_lane_is_kept_newest_first_and_a_repeated_text_once() {
    let store = holding(["first ask", "yes", "yes", "and the tests", "yes"].map(typed));

    assert_eq!(held(&store), ["yes", "and the tests", "first ask"]);
    assert_eq!(store.session_prompts.of(SESSION).newest(1), ["yes"]);
}

#[test]
fn hold_prompt_other_lanes_tool_steps_and_empty_prompts_are_left_out() {
    let mut sidecar = typed("title please");
    sidecar.turn_origin = "title_sidecar".to_owned();
    let mut agent = typed("review the parser");
    agent.claude_code_agent_id = Some("agent-1".to_owned());
    let mut tool_step = typed("output of a tool");
    tool_step.is_tool_loop = true;

    let store = holding([sidecar, agent, tool_step, typed("  ")]);

    assert!(held(&store).is_empty());
}

#[test]
fn add_saved_prompts_held_since_the_restart_stay_newest_and_the_saved_ones_follow() {
    let mut store = holding([typed("yes, please do")]);
    assert!(!store.session_prompts.of(SESSION).with_saved);

    let database = saved(&["yes, please do", "third ask", "second ask", "first ask"]);
    store.session_prompts.add_saved(SESSION, &database);

    assert!(store.session_prompts.of(SESSION).with_saved);
    assert_eq!(held(&store), database);
}

#[test]
fn hold_prompt_long_session_keeps_the_last_prompts_and_the_end_of_a_long_one() {
    let asks = (0..=PROMPTS_HELD).map(|turn| typed(&format!("ask {turn}")));
    let long = typed(&format!("{}the end", "\u{e9}".repeat(CHARS_HELD)));

    let held = held(&holding(asks.chain([long])));

    assert_eq!(held.len(), PROMPTS_HELD);
    assert_eq!(held[0].chars().count(), CHARS_HELD);
    assert!(held[0].ends_with("the end"));
    assert_eq!(held[1], format!("ask {PROMPTS_HELD}"));
}
