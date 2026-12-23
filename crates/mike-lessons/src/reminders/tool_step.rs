use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use super::masked::masked;
use super::session_lessons_query::{Conversation, Message};
use crate::types::ToolCall;

const CALL_CHARS: usize = 400;
const RESULT_CHARS: usize = 200;
const EXIT_CODE: &str = "Exit code ";
const ERROR_TAGS: [&str; 2] = ["<tool_use_error>", "</tool_use_error>"];
const TELLING_FIELDS: [&str; 9] = [
    "command",
    "file_path",
    "notebook_path",
    "path",
    "pattern",
    "url",
    "query",
    "skill",
    "subagent_type",
];

#[derive(Deserialize)]
struct Block<'a> {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    name: String,
    input: Option<Value>,
    #[serde(default)]
    tool_use_id: String,
    is_error: Option<bool>,
    #[serde(borrow)]
    content: Option<&'a RawValue>,
}

#[derive(Debug, Default)]
struct ToolResult {
    call_id: String,
    line: String,
    failed: bool,
}

#[derive(Debug, Default)]
pub struct ToolStep {
    calls: Vec<String>,
    results: Vec<ToolResult>,
}

impl ToolStep {
    pub fn text(&self) -> String {
        self.lines(|result| result.failed)
    }

    pub fn full_text(&self) -> String {
        self.lines(|_| true)
    }

    fn lines(&self, tells: impl Fn(&ToolResult) -> bool) -> String {
        self.calls
            .iter()
            .map(String::as_str)
            .chain(
                self.results
                    .iter()
                    .filter(|result| tells(result))
                    .map(|result| result.line.as_str()),
            )
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn call_text(name: &str, input: &Value) -> String {
    let told = TELLING_FIELDS
        .iter()
        .filter_map(|field| input.get(field)?.as_str())
        .map(masked);
    let words: Vec<String> = std::iter::once(name.to_owned()).chain(told).collect();
    head(&words.join(" "), CALL_CHARS)
}

pub fn newest_steps(
    conversation: &Conversation<'_>,
    captured: &[ToolCall],
    limit: usize,
) -> Vec<ToolStep> {
    let mut steps = Vec::new();
    let mut results = Vec::new();
    for message in conversation.messages.iter().rev() {
        if steps.len() >= limit {
            break;
        }
        match message.role {
            "user" => {
                let answered = results_in(message);
                if answered.is_empty() {
                    break;
                }
                results.splice(0..0, answered);
            }
            "assistant" => {
                let calls = calls_in(message);
                if !calls.is_empty() {
                    steps.push(ToolStep {
                        calls,
                        results: std::mem::take(&mut results),
                    });
                }
            }
            _ => {}
        }
    }
    if !results.is_empty() && steps.len() < limit {
        steps.push(ToolStep {
            calls: captured_calls(captured, &results),
            results,
        });
    }
    steps.reverse();
    steps
}

fn blocks_of<'a>(message: &Message<'a>) -> Vec<Block<'a>> {
    serde_json::from_str(message.content.get()).unwrap_or_default()
}

fn calls_in(message: &Message<'_>) -> Vec<String> {
    blocks_of(message)
        .iter()
        .filter(|block| block.kind == "tool_use")
        .map(|block| call_text(&block.name, block.input.as_ref().unwrap_or(&Value::Null)))
        .collect()
}

fn results_in(message: &Message<'_>) -> Vec<ToolResult> {
    blocks_of(message)
        .into_iter()
        .filter(|block| block.kind == "tool_result")
        .map(|block| ToolResult {
            line: telling_line(&result_text(block.content)),
            call_id: block.tool_use_id,
            failed: block.is_error.unwrap_or_default(),
        })
        .collect()
}

fn captured_calls(captured: &[ToolCall], results: &[ToolResult]) -> Vec<String> {
    captured
        .iter()
        .filter(|call| results.iter().any(|result| result.call_id == call.tool_id))
        .map(|call| {
            let input = serde_json::from_str(&call.input_json).unwrap_or(Value::Null);
            call_text(&call.name, &input)
        })
        .collect()
}

fn result_text(content: Option<&RawValue>) -> String {
    let content = content.and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok());
    match content {
        Some(Value::String(text)) => text,
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| block.get("text")?.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn telling_line(text: &str) -> String {
    let [opened, closed] = ERROR_TAGS;
    let line = text
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches(opened)
                .trim_end_matches(closed)
                .trim()
        })
        .find(|line| !line.is_empty() && !is_exit_code(line))
        .unwrap_or_default();
    head(&masked(line), RESULT_CHARS)
}

fn is_exit_code(line: &str) -> bool {
    line.strip_prefix(EXIT_CODE)
        .is_some_and(|code| !code.is_empty() && code.bytes().all(|byte| byte.is_ascii_digit()))
}

fn head(text: &str, chars: usize) -> String {
    crate::llm::decisions::text::head_chars(text, chars).to_owned()
}
