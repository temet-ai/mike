use serde::Deserialize;
use serde_json::{Value, json};

use super::span_text::{
    MAX_MACHINE_TURNS, Shown, TURN_TOOL_BYTES, machine_turn_name, next_message_name, prompt_name,
    shown_turns, tool_lines,
};
use super::topic_use;
use crate::store::persistence::supplied_items::{PendingVerdict, SpanTurn};

const PROMPT_CHARS: usize = 4000;
const REPLY_CHARS: usize = 6000;
const NEXT_CHARS: usize = 2000;
const OPENING_CHARS: usize = 300;
const SPAN_REPLY_CHARS: usize = 1500;
const LAST_SPAN_REPLY_CHARS: usize = 3000;
const MAX_FILES: usize = 30;

pub const VERDICTS: [&str; 5] = [
    "used",
    "came_back",
    "corrected_anyway",
    "ignored",
    "not_applicable",
];

pub use crate::lessons_settings::meta_memory_loop::SUPPLY_VERDICT_PROMPT as SYSTEM;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Answer {
    pub verdict: String,
    pub rationale: String,
    pub evidence: String,
}

pub fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["verdict", "rationale", "evidence"],
        "properties": {
            "verdict": {"type": "string", "enum": VERDICTS},
            "rationale": {"type": "string"},
            "evidence": {"type": "string"}
        }
    })
}

pub fn user_message(item: &PendingVerdict) -> String {
    let mut out = String::new();
    block(
        &mut out,
        &format!("memory ({}, {})", item.item_kind, item.route),
        &item.item_text,
    );
    if let Some(facts) = topic_use::facts_text(item) {
        block(&mut out, "memory topic: was its text fetched", &facts);
    }
    block(
        &mut out,
        prompt_name(item.asker),
        &head(item.user_prompt.as_deref().unwrap_or(""), PROMPT_CHARS),
    );
    let calls = if item.supplied_tool_calls.is_empty() {
        item.tools_used.join(", ")
    } else {
        tool_lines(&item.supplied_tool_calls, TURN_TOOL_BYTES).join("\n")
    };
    block(&mut out, "supplied turn: tool calls", &calls);
    block(
        &mut out,
        "supplied turn: files touched",
        &item.files_touched.join("\n"),
    );
    block(
        &mut out,
        "supplied turn: final reply",
        &tail(item.final_reply.as_deref().unwrap_or(""), REPLY_CHARS),
    );
    machine_turns(&mut out, &item.span);
    block(
        &mut out,
        "turn reaction recorded by the turn judge",
        item.reaction.as_deref().unwrap_or("none"),
    );
    block(
        &mut out,
        &next_message_name(item.asker, &item.span),
        &head(item.next_message.as_deref().unwrap_or("(none)"), NEXT_CHARS),
    );
    out
}

fn machine_turns(out: &mut String, span: &[SpanTurn]) {
    let total = span.len();
    let (shown, left_out) = shown_turns(span, MAX_MACHINE_TURNS);
    for Shown { number, turn } in shown {
        if left_out > 0 && number == total {
            out.push_str(&format!(
                "[machine turns {} to {} of {total} are left out]\n\n",
                MAX_MACHINE_TURNS,
                total - 1
            ));
        }
        let name = machine_turn_name(number, total);
        let opened_by = turn.opened_by.as_deref().unwrap_or("operator");
        block(
            out,
            &format!("{name}: opening (opened by {opened_by})"),
            &head(&turn.opening, OPENING_CHARS),
        );
        if !turn.tool_calls.is_empty() {
            block(
                out,
                &format!("{name}: tool calls"),
                &tool_lines(&turn.tool_calls, TURN_TOOL_BYTES).join("\n"),
            );
        }
        if !turn.files.is_empty() {
            let files: Vec<&str> = turn
                .files
                .iter()
                .take(MAX_FILES)
                .map(String::as_str)
                .collect();
            block(out, &format!("{name}: files touched"), &files.join("\n"));
        }
        let reply_chars = if number == total {
            LAST_SPAN_REPLY_CHARS
        } else {
            SPAN_REPLY_CHARS
        };
        block(
            out,
            &format!("{name}: final reply"),
            &tail(&turn.final_reply, reply_chars),
        );
    }
}

fn block(out: &mut String, name: &str, text: &str) {
    out.push_str(&format!("<<<{name}>>>\n{text}\n<<<end {name}>>>\n\n"));
}

fn head(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}\n[the last {} characters are left out]", total - max)
}

fn tail(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().skip(total - max).collect();
    format!(
        "[the first {} characters are left out]\n{kept}",
        total - max
    )
}

pub fn valid(answer: &Answer) -> bool {
    VERDICTS.contains(&answer.verdict.as_str())
}
