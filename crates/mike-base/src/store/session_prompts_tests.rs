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

#[test]
fn main_lane_newest_tool_calls_side_lanes_and_plain_answers_skipped_returns_the_last_calls() {
    let mut store = RequestStore::new(small_policy(20));
    let called = |id: u64, agent: Option<&str>, tools: &[&str]| {
        let mut req = make_test_request(Some(RequestId::from_raw(id)), "sess-calls");
        req.turn_origin = "primary".to_owned();
        req.claude_code_agent_id = agent.map(str::to_owned);
        req.tool_calls = tools
            .iter()
            .map(|name| ToolCall {
                tool_id: format!("t{id}"),
                name: (*name).to_owned(),
                input_json: "{}".to_owned(),
                complete: true,
            })
            .collect();
        req
    };
    store.insert(called(9_201, None, &["Read"]));
    store.insert(called(9_202, None, &["Bash", "Grep"]));
    store.insert(called(9_203, None, &[]));
    store.insert(called(9_204, Some("agent-1"), &["Write"]));
    store.insert(called(9_205, None, &["Edit"]));

    let newest = |before| -> Vec<String> {
        store
            .main_lane_newest_tool_calls("sess-calls", RequestId::from_raw(before))
            .into_iter()
            .map(|call| call.name)
            .collect()
    };

    assert_eq!(newest(9_205), vec!["Bash", "Grep"]);
    assert_eq!(newest(9_202), vec!["Read"]);
    assert!(newest(9_201).is_empty());
}

#[test]
fn main_lane_turn_start_during_a_tool_loop_is_the_newest_request_with_a_prompt() {
    let mut store = RequestStore::new(small_policy(20));
    for (id, is_tool_loop, origin) in [
        (9_301, false, "primary_first"),
        (9_302, true, "primary"),
        (9_303, false, "primary"),
        (9_304, true, "primary"),
        (9_305, false, "title_sidecar"),
    ] {
        let mut req = make_test_request(Some(RequestId::from_raw(id)), "sess-turn");
        req.is_tool_loop = is_tool_loop;
        req.turn_origin = origin.to_owned();
        store.insert(req);
    }
    let start = |before| store.main_lane_turn_start("sess-turn", RequestId::from_raw(before));
    assert_eq!(start(9_306), Some(RequestId::from_raw(9_303)));
    assert_eq!(start(9_303), Some(RequestId::from_raw(9_301)));
    assert_eq!(start(9_301), None);
}
