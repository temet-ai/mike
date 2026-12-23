use super::RequestStore;
use super::models::{InterceptedRequest, RequestId};
use crate::types::ToolCall;

const MAIN_LANE_ORIGINS: [&str; 2] = ["primary", "primary_first"];

fn main_lane(req: &InterceptedRequest) -> bool {
    MAIN_LANE_ORIGINS.contains(&req.turn_origin.as_str()) && req.claude_code_agent_id.is_none()
}

fn continues_from(req: &InterceptedRequest) -> Option<&str> {
    req.thread.as_ref()?.previous_message_id.as_deref()
}

impl RequestStore {
    fn main_lane_before(
        &self,
        session_id: &str,
        before: RequestId,
    ) -> impl Iterator<Item = &InterceptedRequest> {
        self.requests_by_session_id(session_id)
            .into_iter()
            .rev()
            .filter(move |id| id.as_u64() < before.as_u64())
            .filter_map(|id| self.entries.get(&id))
            .filter(|req| main_lane(req))
    }

    pub fn main_lane_prompts(
        &self,
        session_id: &str,
        before: RequestId,
        limit: usize,
    ) -> Vec<String> {
        let mut prompts: Vec<String> = Vec::new();
        let mut last: Option<(&str, Option<&str>)> = None;
        for req in self.main_lane_before(session_id, before) {
            if prompts.len() >= limit {
                break;
            }
            let prompt = req.human_prompt.trim();
            let key = (prompt, continues_from(req));
            if req.is_tool_loop || prompt.is_empty() || last == Some(key) {
                continue;
            }
            last = Some(key);
            prompts.push(prompt.to_owned());
        }
        prompts
    }

    pub fn main_lane_turn_start(&self, session_id: &str, before: RequestId) -> Option<RequestId> {
        self.main_lane_before(session_id, before)
            .find(|req| !req.is_tool_loop)
            .map(|req| req.id)
    }

    pub fn main_lane_newest_tool_calls(
        &self,
        session_id: &str,
        before: RequestId,
    ) -> Vec<ToolCall> {
        self.main_lane_before(session_id, before)
            .find(|req| !req.tool_calls.is_empty())
            .map(|req| req.tool_calls.clone())
            .unwrap_or_default()
    }

    pub fn main_lane_tool_inputs(
        &self,
        session_id: &str,
        before: RequestId,
        tools: &[&str],
    ) -> Vec<(String, serde_json::Value)> {
        self.main_lane_before(session_id, before)
            .flat_map(|req| req.tool_calls.iter())
            .filter(|call| tools.contains(&call.name.as_str()))
            .filter_map(|call| {
                let input = serde_json::from_str(&call.input_json).ok()?;
                Some((call.name.clone(), input))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "session_prompts_tests.rs"]
mod tests;
