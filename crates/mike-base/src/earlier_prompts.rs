use chrono::{TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::state_store::{MemoKind, MemoView, Read};
use crate::store::models::InterceptedRequest;

const MAIN_LANE_ORIGINS: [&str; 2] = ["primary", "primary_first"];
const PROMPTS_KEPT: usize = 4;
const CHARS_KEPT: usize = 8_192;
const KEPT_FOR: TimeDelta = TimeDelta::days(7);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct EarlierPrompt {
    text: String,
    continues: Option<String>,
}

static EARLIER: MemoView<Vec<EarlierPrompt>> = MemoView::new(MemoKind::EarlierPrompts);

pub fn note(req: &InterceptedRequest) {
    let text = req.human_prompt.trim();
    if text.is_empty() || req.is_tool_loop || !main_lane(req) {
        return;
    }
    let prompt = EarlierPrompt {
        text: last_chars(text).to_owned(),
        continues: req
            .thread
            .as_ref()
            .and_then(|link| link.previous_message_id.clone()),
    };
    let mut kept = kept(&req.session_id);
    if kept.first() == Some(&prompt) {
        return;
    }
    kept.insert(0, prompt);
    kept.truncate(PROMPTS_KEPT);
    EARLIER.put(&req.session_id, "", kept, Some(Utc::now() + KEPT_FOR));
}

pub fn newest_first(session: &str, limit: usize) -> Vec<String> {
    kept(session)
        .into_iter()
        .take(limit)
        .map(|prompt| prompt.text)
        .collect()
}

fn kept(session: &str) -> Vec<EarlierPrompt> {
    match EARLIER.get(session, "") {
        Read::Known(Some(prompts)) => prompts.as_ref().clone(),
        Read::Known(None) | Read::Unknown => Vec::new(),
    }
}

fn main_lane(req: &InterceptedRequest) -> bool {
    MAIN_LANE_ORIGINS.contains(&req.turn_origin.as_str()) && req.claude_code_agent_id.is_none()
}

fn last_chars(text: &str) -> &str {
    text.char_indices()
        .rev()
        .nth(CHARS_KEPT - 1)
        .map_or(text, |(start, _)| &text[start..])
}

#[cfg(test)]
#[path = "earlier_prompts_tests.rs"]
mod tests;
