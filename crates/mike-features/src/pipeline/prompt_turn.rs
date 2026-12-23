use serde::Deserialize;
use serde_json::value::RawValue;

use super::{StageContext, is_session_own_lane};
use crate::extract::headers::prompt_id;
use crate::wire::manifest::sha256_hex;
use mike_base::lesson_cache::supply_hold;

#[cfg(test)]
#[path = "prompt_turn_tests.rs"]
mod prompt_turn_tests;

#[derive(Deserialize)]
struct Conversation<'a> {
    #[serde(borrow, default)]
    thread: Option<Thread<'a>>,
    #[serde(borrow, default)]
    messages: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
struct Thread<'a> {
    #[serde(borrow, default)]
    previous_message_id: Option<&'a RawValue>,
}

pub fn count(ctx: &StageContext<'_>, body: &[u8], prompt: &str, headers: &[(String, String)]) {
    if ctx.is_tool_loop || prompt.trim().is_empty() || !is_session_own_lane(ctx) {
        return;
    }
    let key = prompt_id(headers)
        .map(str::to_owned)
        .or_else(|| place(body, prompt));
    if let Some(key) = key {
        supply_hold::sent(ctx.session_id, &key, prompt);
    }
}

fn place(body: &[u8], prompt: &str) -> Option<String> {
    let conversation = serde_json::from_slice::<Conversation<'_>>(body).ok()?;
    let previous = conversation
        .thread
        .and_then(|thread| thread.previous_message_id)
        .map_or("", RawValue::get);
    let place = format!("{previous}:{}:{prompt}", conversation.messages.len());
    Some(sha256_hex(place.as_bytes()))
}
