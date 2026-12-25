use serde::Deserialize;

use crate::memory_keeper::resolve_text::typed_words;
use crate::pipeline::StageContext;
use crate::store::RequestStore;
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

const QUERY_PROMPTS: usize = 3;

pub struct ConversationAsk {
    pub query: String,
    pub newest_prompt: String,
    pub asked: String,
}

pub fn conversation_ask(body: &[u8], captured: &[String]) -> ConversationAsk {
    let (prompts, _) = recent_user_prompts(body, captured, QUERY_PROMPTS);
    ConversationAsk {
        asked: asked_in_turn(body, captured),
        newest_prompt: prompts.first().map(|p| typed_words(p)).unwrap_or_default(),
        query: oldest_first(prompts),
    }
}

fn asked_in_turn(body: &[u8], captured: &[String]) -> String {
    let Ok(conversation) = serde_json::from_slice::<Conversation<'_>>(body) else {
        return String::new();
    };
    let mut prompts: Vec<String> = conversation
        .messages
        .iter()
        .rev()
        .filter(|message| message.role == "user")
        .filter_map(|message| words_or_brief(&user_message(message.content)?))
        .take(QUERY_PROMPTS)
        .collect();
    for prompt in captured {
        let earlier = words_or_brief(&UserMessage {
            text: prompt.clone(),
            has_tool_result: false,
        });
        prompts.extend(earlier.filter(|prompt| !prompts.contains(prompt)));
    }
    prompts.truncate(QUERY_PROMPTS);
    oldest_first(prompts)
}

fn words_or_brief(message: &UserMessage) -> Option<String> {
    let words = typed_words(&message.text);
    if !words.is_empty() {
        return Some(words);
    }
    let brief = message.text.trim();
    (!message.has_tool_result && !brief.is_empty()).then(|| brief.to_owned())
}

pub fn conversation_query(body: &[u8], captured: &[String]) -> (String, usize) {
    let (prompts, count) = recent_user_prompts(body, captured, QUERY_PROMPTS);
    (oldest_first(prompts), count)
}

fn oldest_first(mut prompts: Vec<String>) -> String {
    prompts.reverse();
    prompts.join("\n")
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
    RequestStore::earlier_prompts(&ctx.state.store, ctx.session_id, limit).await
}

struct UserMessage {
    text: String,
    has_tool_result: bool,
}

fn user_message(content: &RawValue) -> Option<UserMessage> {
    let content = serde_json::from_str::<Content>(content.get()).ok()?;
    Some(match content {
        Content::Text(text) => UserMessage {
            text,
            has_tool_result: false,
        },
        Content::Blocks(blocks) => UserMessage {
            has_tool_result: blocks.iter().any(|block| block.kind == "tool_result"),
            text: blocks
                .into_iter()
                .filter(|block| block.kind == "text")
                .filter_map(|block| block.text)
                .collect::<Vec<_>>()
                .join("\n"),
        },
    })
}

fn user_text(content: &RawValue) -> Option<String> {
    let text = user_message(content)?.text;
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
#[path = "session_lessons_query_tests.rs"]
mod tests;
