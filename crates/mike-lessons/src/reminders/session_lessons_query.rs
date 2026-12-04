use serde::Deserialize;

use crate::pipeline::StageContext;
use serde_json::value::RawValue;

#[derive(Deserialize)]
struct Conversation<'a> {
    #[serde(borrow)]
    messages: Vec<Message<'a>>,
}

#[derive(Deserialize)]
struct Message<'a> {
    role: &'a str,
    #[serde(borrow)]
    content: &'a RawValue,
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

pub fn conversation_query(body: &[u8], captured: &[String]) -> (String, usize) {
    let (mut prompts, count) = recent_user_prompts(body, captured, 3);
    prompts.reverse();
    (prompts.join("\n"), count)
}

pub fn recent_user_prompts(body: &[u8], captured: &[String], limit: usize) -> (Vec<String>, usize) {
    let Ok(conversation) = serde_json::from_slice::<Conversation<'_>>(body) else {
        return (Vec::new(), 0);
    };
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
    (prompts, conversation.messages.len())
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
