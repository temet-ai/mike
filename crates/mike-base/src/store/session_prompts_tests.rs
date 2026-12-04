use crate::store::RequestStore;
use crate::store::models::RequestId;
use crate::store::tests::{make_test_request, small_policy};
use crate::types::ToolCall;

fn captured(store: &mut RequestStore, id: u64, prompt: &str, origin: &str) -> RequestId {
    let mut req = make_test_request(Some(RequestId::from_raw(id)), "sess-prompts");
    req.human_prompt = prompt.to_owned();
    req.turn_origin = origin.to_owned();
    store.insert(req)
}

#[test]
fn main_lane_prompts_session_requests_newest_first_without_side_lanes_or_repeats() {
    let mut store = RequestStore::new(small_policy(20));
    captured(&mut store, 9_001, "first ask", "primary_first");
    captured(&mut store, 9_002, "", "primary");
    captured(&mut store, 9_003, "second ask", "primary");
    captured(&mut store, 9_004, "second ask", "primary");
    captured(&mut store, 9_005, "title please", "title_sidecar");
    let mut agent = make_test_request(Some(RequestId::from_raw(9_006)), "sess-prompts");
    agent.human_prompt = "agent prompt".to_owned();
    agent.claude_code_agent_id = Some("agent-1".to_owned());
    store.insert(agent);
    captured(&mut store, 9_007, "the current ask", "primary");

    let prompts = store.main_lane_prompts("sess-prompts", RequestId::from_raw(9_007), 5);

    assert_eq!(prompts, vec!["second ask", "first ask"]);
    assert_eq!(
        store.main_lane_prompts("sess-prompts", RequestId::from_raw(9_007), 1),
        vec!["second ask"]
    );
}

#[test]
fn main_lane_tool_inputs_named_tools_only_with_parsed_input() {
    let mut store = RequestStore::new(small_policy(20));
    let mut req = make_test_request(Some(RequestId::from_raw(9_101)), "sess-tools");
    req.tool_calls = vec![
        ToolCall {
            tool_id: "t1".to_owned(),
            name: "ScheduleWakeup".to_owned(),
            input_json: r#"{"prompt":"check the build"}"#.to_owned(),
            complete: true,
        },
        ToolCall {
            tool_id: "t2".to_owned(),
            name: "Bash".to_owned(),
            input_json: r#"{"command":"ls"}"#.to_owned(),
            complete: true,
        },
    ];
    store.insert(req);

    let inputs = store.main_lane_tool_inputs(
        "sess-tools",
        RequestId::from_raw(9_102),
        &["ScheduleWakeup"],
    );

    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].0, "ScheduleWakeup");
    assert_eq!(inputs[0].1["prompt"], "check the build");
}
