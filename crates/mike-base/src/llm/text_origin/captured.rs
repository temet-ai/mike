use super::prior::{Prior, prior_context, text_of};
use super::signals::{SCHEDULERS, Signals, same_prompt, signals};
use crate::store::RequestStore;
use crate::store::models::{RequestId, ThreadLink};
use crate::store::session_prompts::Reader;

const PROMPT_LIMIT: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Captured {
    pub prompts: Vec<String>,
    pub reply: String,
    pub scheduled: Vec<(String, String)>,
}

impl Captured {
    pub fn scheduled_from(inputs: Vec<(String, serde_json::Value)>) -> Vec<(String, String)> {
        inputs
            .into_iter()
            .filter_map(|(tool, input)| Some((tool, input.get("prompt")?.as_str()?.to_owned())))
            .collect()
    }
}

pub fn reply_text(reply: &serde_json::Value) -> String {
    text_of(reply)
}

pub fn continues(body: &[u8]) -> bool {
    ThreadLink::from_body(body).is_some_and(|link| link.continues())
}

pub fn prior_with(body: &[u8], captured: &Captured) -> Prior {
    let mut prior = prior_context(body);
    if prior.user_message.is_empty()
        && let Some(previous) = captured.prompts.first()
    {
        previous.clone_into(&mut prior.user_message);
    }
    if prior.assistant_reply.is_empty() {
        captured.reply.clone_into(&mut prior.assistant_reply);
    }
    prior
}

pub fn signals_with(body: &[u8], text: &str, captured: &Captured) -> Signals {
    let mut found = signals(body, text);
    found.sent_before += captured
        .prompts
        .iter()
        .filter(|prompt| same_prompt(prompt, text))
        .count();
    if found.scheduled_by.is_none() {
        found.scheduled_by = captured
            .scheduled
            .iter()
            .find(|(_, prompt)| same_prompt(prompt, text))
            .map(|(tool, _)| tool.clone());
    }
    found
}

impl RequestStore {
    pub fn text_origin_captured(
        &self,
        session_id: &str,
        request: RequestId,
        body: &[u8],
    ) -> Captured {
        if !continues(body) {
            return Captured::default();
        }
        let reader = Reader::Captured(request);
        Captured {
            prompts: self.main_lane_prompts(session_id, reader, PROMPT_LIMIT),
            reply: self
                .continued_reply(body)
                .value()
                .map(reply_text)
                .unwrap_or_default(),
            scheduled: Captured::scheduled_from(
                self.main_lane_tool_inputs(session_id, reader, SCHEDULERS),
            ),
        }
    }
}

#[cfg(test)]
#[path = "captured_tests.rs"]
mod tests;
