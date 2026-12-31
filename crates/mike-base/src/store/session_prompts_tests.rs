use super::{CHARS_HELD, Exchange, PROMPTS_HELD, REPLY_CHARS_HELD};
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

fn talk(turns: &[(&str, &[&str])]) -> RequestStore {
    let mut store = RequestStore::new(small_policy(20));
    for (prompt, replies) in turns {
        let mut req = typed(prompt);
        for reply in *replies {
            store.hold_prompt(&req);
            let id = store.insert(req);
            store.hold_reply(&id, reply);
            req = typed("output of a tool");
            req.is_tool_loop = true;
        }
    }
    store
}

fn exchange(prompt: &str, reply: &str) -> Exchange {
    Exchange {
        prompt: prompt.to_owned(),
        reply: reply.to_owned(),
    }
}

#[test]
fn last_exchanges_hold_what_the_session_said_in_every_step_of_a_turn() {
    let store = talk(&[
        ("fix the test", &["Looking.", "  ", "Fixed."]),
        ("yes", &["Pushed."]),
    ]);

    assert_eq!(
        store.last_exchanges(SESSION),
        [
            exchange("yes", "Pushed."),
            exchange("fix the test", "Looking.\nFixed.")
        ]
    );
    assert_eq!(
        store.last_exchanges("another"),
        [Exchange::default(), Exchange::default()]
    );
}

#[test]
fn last_exchanges_keep_the_earlier_yes_and_count_a_prompt_sent_again_once() {
    let mut store = talk(&[("yes", &["First done."])]);
    store.hold_prompt(&typed("yes"));
    store.hold_prompt(&typed("yes"));

    assert_eq!(
        store.last_exchanges(SESSION),
        [exchange("yes", ""), exchange("yes", "First done.")]
    );
}

#[test]
fn hold_reply_leaves_agents_out_and_keeps_the_end_of_a_long_reply() {
    let mut store = talk(&[("write it down", &["Started."])]);
    let mut agent = typed("review the parser");
    agent.claude_code_agent_id = Some("agent-1".to_owned());
    let agent = store.insert(agent);
    store.hold_reply(&agent, "The parser is fine.");
    let more = store.insert(typed("write it down"));
    store.hold_reply(
        &more,
        &format!("{}the end", "\u{e9}".repeat(REPLY_CHARS_HELD)),
    );

    let [newest, _] = store.last_exchanges(SESSION);
    assert_eq!(newest.reply.chars().count(), REPLY_CHARS_HELD);
    assert!(newest.reply.ends_with("the end") && !newest.reply.contains("parser"));
}
