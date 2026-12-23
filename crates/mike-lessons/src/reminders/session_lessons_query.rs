use serde::Deserialize;

use super::tool_step::{ToolStep, newest_steps};
use crate::memory_keeper::resolve_text::typed_words;
use crate::pipeline::StageContext;
use crate::store::models::RequestId;
use crate::types::ToolCall;
use serde_json::value::RawValue;

#[derive(Deserialize)]
pub struct Conversation<'a> {
    #[serde(borrow)]
    pub messages: Vec<Message<'a>>,
}

#[derive(Deserialize)]
pub struct Message<'a> {
    pub role: &'a str,
    #[serde(borrow)]
    pub content: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

const QUERY_PROMPTS: usize = 3;

#[derive(Debug, Default)]
pub struct Captured {
    pub prompts: Vec<String>,
    pub calls: Vec<ToolCall>,
    pub turn: Option<RequestId>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ConversationAsk {
    pub query: String,
    pub newest_prompt: String,
    pub step: String,
    pub turn: Option<RequestId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Steps {
    Newest,
    WholeTurn,
}

pub fn conversation_ask(body: &[u8], captured: &Captured, steps: Steps) -> ConversationAsk {
    let Some(conversation) = parsed(body) else {
        return ConversationAsk::default();
    };
    let prompts = prompts_in(&conversation, &captured.prompts, QUERY_PROMPTS);
    ConversationAsk {
        newest_prompt: prompts.first().map(|p| typed_words(p)).unwrap_or_default(),
        query: oldest_first(prompts),
        step: steps_text(&conversation, &captured.calls, steps),
        turn: captured.turn,
    }
}

pub fn conversation_query(body: &[u8], captured: &[String]) -> (String, usize) {
    let (prompts, count) = recent_user_prompts(body, captured, QUERY_PROMPTS);
    (oldest_first(prompts), count)
}

fn steps_text(conversation: &Conversation<'_>, captured: &[ToolCall], steps: Steps) -> String {
    let (limit, text): (usize, fn(&ToolStep) -> String) = match steps {
        Steps::Newest => (1, ToolStep::text),
        Steps::WholeTurn => (usize::MAX, ToolStep::full_text),
    };
    newest_steps(conversation, captured, limit)
        .iter()
        .map(text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn oldest_first(mut prompts: Vec<String>) -> String {
    prompts.reverse();
    prompts.join("\n")
}

fn parsed(body: &[u8]) -> Option<Conversation<'_>> {
    serde_json::from_slice(body).ok()
}

pub fn recent_user_prompts(body: &[u8], captured: &[String], limit: usize) -> (Vec<String>, usize) {
    let Some(conversation) = parsed(body) else {
        return (Vec::new(), 0);
    };
    (
        prompts_in(&conversation, captured, limit),
        conversation.messages.len(),
    )
}

fn prompts_in(conversation: &Conversation<'_>, captured: &[String], limit: usize) -> Vec<String> {
    let mut prompts: Vec<String> = conversation
        .messages
        .iter()
        .rev()
        .filter(|message| message.role == "user")
        .filter_map(|message| user_text(message.content))
        .take(limit)
        .collect();
    for prompt in captured {
        if prompts.len() >= limit {
            break;
        }
        if !prompts.iter().any(|p| p.trim() == prompt.trim()) {
            prompts.push(prompt.clone());
        }
    }
    prompts
}

pub async fn captured(ctx: &StageContext<'_>) -> Captured {
    let store = ctx.state.store.read().await;
    let prompts = store.main_lane_prompts(ctx.session_id, ctx.request_id, QUERY_PROMPTS);
    if !ctx.is_tool_loop {
        return Captured {
            prompts,
            calls: Vec::new(),
            turn: Some(ctx.request_id),
        };
    }
    Captured {
        prompts,
        calls: store.main_lane_newest_tool_calls(ctx.session_id, ctx.request_id),
        turn: store.main_lane_turn_start(ctx.session_id, ctx.request_id),
    }
}

pub async fn captured_prompts(ctx: &StageContext<'_>, limit: usize) -> Vec<String> {
    ctx.state
        .store
        .read()
        .await
        .main_lane_prompts(ctx.session_id, ctx.request_id, limit)
}

fn user_text(content: &RawValue) -> Option<String> {
    let content = serde_json::from_str::<Content>(content.get()).ok()?;
    let text = match content {
        Content::Text(text) => text,
        Content::Blocks(blocks) => blocks
            .into_iter()
            .filter(|block| block.kind == "text")
            .filter_map(|block| block.text)
            .collect::<Vec<_>>()
            .join("\n"),
    };
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
#[path = "session_lessons_query_tests.rs"]
mod tests;
