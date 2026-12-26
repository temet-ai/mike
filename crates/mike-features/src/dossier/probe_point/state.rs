use serde_json::{Value, json};

use super::questions::key;
use super::rules::ObservedWork;
use crate::llm::decisions::text::head_chars;

const PROMPT_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    RegexMatch,
    ShortSingleTurn,
}

impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Self::RegexMatch => "regex_match",
            Self::ShortSingleTurn => "short_single_turn",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub session_id: i64,
    pub first_prompt: String,
    pub project_path: Option<String>,
    pub folder: Option<String>,
    pub origin: &'static str,
    pub turn_count: usize,
    pub reason: Reason,
    pub work: ObservedWork,
}

pub fn item(candidate: &Candidate) -> Value {
    let work = &candidate.work;
    json!({
        "first_prompt": head_chars(&candidate.first_prompt, PROMPT_CHARS),
        "project": candidate.project_path,
        "folder": candidate.folder,
        "origin": candidate.origin,
        "launched_by": work.launcher,
        "declared_as": work.declared,
        "client": work.client,
        "continues_a_session": work.continued,
        "turn_count": candidate.turn_count,
        "operator_prompts": work.operator_prompts,
        "tool_calls": work.tool_calls,
        "files_edited": work.edits,
        "commits": work.commits,
        "probe_pattern_matched": candidate.reason == Reason::RegexMatch,
    })
}

pub fn state(group: &[&Candidate]) -> Value {
    let sessions: serde_json::Map<String, Value> = group
        .iter()
        .map(|candidate| (key(candidate.session_id), item(candidate)))
        .collect();
    json!({ "sessions": sessions })
}
