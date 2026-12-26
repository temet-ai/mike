use serde::Deserialize;

use crate::lesson_delivery::worked_example::Now;
use crate::llm::decisions::text::{head_chars, tail_chars};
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

#[derive(Deserialize)]
struct Steps(Vec<Step>);

#[derive(Deserialize)]
struct Step {
    text: Option<String>,
    input: Option<serde_json::Value>,
}

const QUERY_PROMPTS: usize = 3;
const RECENT_STEPS: usize = 12;
const STEP_CHARS: usize = 1_000;

#[derive(Debug, Default)]
pub struct ConversationAsk {
    pub query: String,
    pub newest_prompt: String,
    pub asked: String,
    pub newest_asked: String,
    pub last_reply: String,
    pub done: String,
}

impl ConversationAsk {
    pub fn now(&self) -> Now<'_> {
        Now {
            prompt: &self.newest_asked,
            earlier: &self.asked,
            last_reply: &self.last_reply,
            done: &self.done,
        }
    }
}

pub fn conversation_ask(body: &[u8], captured: &[String]) -> ConversationAsk {
    let Ok(Conversation { messages }) = serde_json::from_slice::<Conversation<'_>>(body) else {
        return ConversationAsk::default();
    };
    let prompts = prompts_in(&messages, captured, QUERY_PROMPTS);
    let asked = asked_in_turn(&messages, captured);
    ConversationAsk {
        newest_asked: asked.first().cloned().unwrap_or_default(),
        asked: oldest_first(asked),
        newest_prompt: prompts.first().map(|p| typed_words(p)).unwrap_or_default(),
        query: oldest_first(prompts),
        last_reply: reply_before_the_prompt(&messages),
        done: recent_steps(&messages),
    }
}

fn reply_before_the_prompt(messages: &[Message<'_>]) -> String {
    let asks = |message: &Message<'_>| {
        message.role == "user"
            && user_message(message.content).is_some_and(|said| words_or_brief(&said).is_some())
    };
    let Some(prompt) = messages.iter().rposition(asks) else {
        return String::new();
    };
    messages[..prompt]
        .iter()
        .rev()
        .filter(|message| message.role == "assistant")
        .filter_map(|message| user_text(message.content))
        .map(|text| tail_chars(&text, STEP_CHARS).to_owned())
        .next()
        .unwrap_or_default()
}

fn recent_steps(messages: &[Message<'_>]) -> String {
    messages
        .iter()
        .rev()
        .filter(|message| message.role == "assistant")
        .take(RECENT_STEPS)
        .filter_map(|message| serde_json::from_str::<Steps>(message.content.get()).ok())
        .flat_map(|steps| steps.0)
        .filter_map(|step| match step.input {
            Some(input) => Some(head_chars(&input.to_string(), STEP_CHARS).to_owned()),
            None => step
                .text
                .map(|text| tail_chars(&text, STEP_CHARS).to_owned()),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn asked_in_turn(messages: &[Message<'_>], captured: &[String]) -> Vec<String> {
    let mut prompts: Vec<String> = messages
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
    prompts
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
    let prompts = prompts_in(&conversation.messages, captured, limit);
    (prompts, conversation.messages.len())
}

fn prompts_in(messages: &[Message<'_>], captured: &[String], limit: usize) -> Vec<String> {
    let mut prompts: Vec<String> = messages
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
