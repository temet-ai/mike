use super::RequestStore;
use super::models::{InterceptedRequest, RequestId};

const MAIN_LANE_ORIGINS: [&str; 2] = ["primary", "primary_first"];

fn main_lane(req: &InterceptedRequest) -> bool {
    MAIN_LANE_ORIGINS.contains(&req.turn_origin.as_str()) && req.claude_code_agent_id.is_none()
}

fn continues_from(req: &InterceptedRequest) -> Option<&str> {
    req.thread.as_ref()?.previous_message_id.as_deref()
}

fn newest_prompts<'a>(
    newest_first: impl Iterator<Item = &'a InterceptedRequest>,
    limit: usize,
) -> Vec<String> {
    let mut prompts: Vec<String> = Vec::new();
    let mut last: Option<(&str, Option<&str>)> = None;
    for req in newest_first {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Captured(RequestId),
    Arriving,
}

impl Reader {
    fn comes_after(self, other: RequestId) -> bool {
        match self {
            Self::Captured(id) => other.as_u64() < id.as_u64(),
            Self::Arriving => true,
        }
    }
}

impl RequestStore {
    fn main_lane_before(
        &self,
        session_id: &str,
        reader: Reader,
    ) -> impl Iterator<Item = &InterceptedRequest> {
        self.newest_first(session_id)
            .filter(move |req| reader.comes_after(req.id))
            .filter(|req| main_lane(req))
    }

    fn newest_first(&self, session_id: &str) -> impl Iterator<Item = &InterceptedRequest> {
        self.requests_by_session_id(session_id)
            .into_iter()
            .rev()
            .filter_map(|id| self.entries.get(&id))
    }

    pub fn main_lane_prompts(&self, session_id: &str, reader: Reader, limit: usize) -> Vec<String> {
        newest_prompts(self.main_lane_before(session_id, reader), limit)
    }

    pub fn continued_agent_prompts(
        &self,
        session_id: &str,
        body: &[u8],
        limit: usize,
    ) -> Vec<String> {
        let agent = self
            .link_body(session_id, body)
            .and_then(|link| self.entries.get(&link.predecessor?))
            .and_then(|req| req.claude_code_agent_id.as_deref());
        let Some(agent) = agent else {
            return Vec::new();
        };
        let own = self
            .newest_first(session_id)
            .filter(|req| req.claude_code_agent_id.as_deref() == Some(agent));
        newest_prompts(own, limit)
    }

    pub fn main_lane_tool_inputs(
        &self,
        session_id: &str,
        reader: Reader,
        tools: &[&str],
    ) -> Vec<(String, serde_json::Value)> {
        self.main_lane_before(session_id, reader)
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
