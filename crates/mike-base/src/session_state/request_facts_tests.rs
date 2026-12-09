use super::*;

#[test]
fn main_lane_is_primary_without_agent_id() {
    assert!(is_main_lane("primary", false));
    assert!(is_main_lane("primary_first", false));
    assert!(!is_main_lane("primary", true));
    assert!(!is_main_lane("subagent", false));
}
