use crate::extract::request::entrypoint::{client_facts, client_from_user_agent};
use crate::store::models::InterceptedRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestFacts {
    pub main_lane: bool,
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub model: Option<String>,
}

impl RequestFacts {
    pub fn of(req: &InterceptedRequest) -> Self {
        let main_lane = is_main_lane(&req.turn_origin, req.claude_code_agent_id.is_some());
        let user_agent = req
            .request_headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
            .map(|(_, value)| value.as_str());
        let (client, client_version) = match user_agent.and_then(client_from_user_agent) {
            Some((client, version)) => (Some(client), Some(version)),
            None if main_lane => {
                let facts = client_facts(None, req.request_body.as_deref());
                (facts.client, facts.client_version)
            }
            None => (None, None),
        };
        RequestFacts {
            main_lane,
            client,
            client_version,
            model: req.model.clone().filter(|m| !m.trim().is_empty()),
        }
    }
}

pub fn is_main_lane(turn_origin: &str, has_agent_id: bool) -> bool {
    !has_agent_id
        && (turn_origin.eq_ignore_ascii_case("primary")
            || turn_origin.eq_ignore_ascii_case("primary_first"))
}

#[cfg(test)]
#[path = "request_facts_tests.rs"]
mod tests;
