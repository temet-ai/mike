use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::assessment::{Assessment, Decision, FileRef, Key};
use super::carries::{self, Carried, Section};
use super::evidence::{Batch, InstructionFile, Material, files_section};
use super::questions::{self, OpenQuestion, Picked};
use super::text::{chars, shortened};

pub const MAX_CHARS: usize = 24_000;
pub const FIXED_CHARS: usize = 4_200;
pub const SYSTEM: &str = include_str!("system.md");

const LAST: &str = "\n## Your last assessment\n";
const MERGED: &str = "\n## Findings of merged projects\n";
const QUESTIONS: &str = "\n## Open questions\n";
const FILES: &str = "\n## Instruction files and check commands\n";
const VERDICTS: &str = "\n## New verdicts\n";
const NONE: &str = "none\n";
const COUNTS_ROOM: usize = 300;
const PROJECT_CHARS: usize = 100;
const MERGED_CHARS: usize = 30;

#[derive(Debug, Clone, Default)]
pub struct Input {
    pub project: String,
    pub last: Assessment,
    pub material: Material,
    pub questions: Vec<OpenQuestion>,
    pub carried: Vec<Carried>,
    pub files: Vec<InstructionFile>,
    pub max_chars: usize,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub user: String,
    pub batch: Batch,
    pub merged: Section,
    pub questions: Picked,
    pub files: Vec<FileRef>,
    pub through: Option<Key>,
}

#[derive(Debug, Clone)]
pub enum Review {
    Ask(Box<Request>),
    NothingToAsk { batch: Batch, through: Option<Key> },
}

fn shown_or_none(text: &str) -> &str {
    if text.is_empty() { NONE } else { text }
}

fn questions_left(picked: &Picked) -> String {
    let mut left = format!("{} open in all.", picked.open);
    for (project, count) in picked.left_of_merges.iter().take(4) {
        let name = shortened(project, MERGED_CHARS);
        let _ = write!(left, " {count} more from {name} come first next time.");
    }
    left.push('\n');
    left
}

impl Input {
    pub fn review(&self) -> Review {
        let merged = carries::section(&self.carried);
        let (files_text, files) = files_section(&self.files, &self.last.files);
        let last = self.last.render();
        let title = format!(
            "# Project {}, review {}. A reworded lesson has at most {} characters.\n",
            shortened(&self.project, PROJECT_CHARS),
            self.last.version + 1,
            self.max_chars
        );
        let fixed = chars(SYSTEM)
            + chars(&title)
            + [LAST, MERGED, QUESTIONS, FILES, VERDICTS]
                .map(chars)
                .iter()
                .sum::<usize>()
            + 4 * chars(NONE)
            + COUNTS_ROOM;
        let others = fixed
            + chars(&last)
            + chars(&merged.text)
            + questions::room_needed(&self.questions)
            + chars(&files_text);
        let batch = self.material.batch(MAX_CHARS.saturating_sub(others));
        let through = self.material.key_after(&batch);
        if !self.has_something_to_ask(&batch) {
            return Review::NothingToAsk { batch, through };
        }
        let picked = questions::pick(&self.questions, &batch.given);
        let user = format!(
            "{title}{LAST}{}{MERGED}{}{QUESTIONS}{}{}{FILES}{}{VERDICTS}{}",
            shown_or_none(&last),
            shown_or_none(&merged.text),
            picked.render(),
            questions_left(&picked),
            shown_or_none(&files_text),
            batch.text
        );
        Review::Ask(Box::new(Request {
            user,
            batch,
            merged,
            questions: picked,
            files,
            through,
        }))
    }

    fn has_something_to_ask(&self, batch: &Batch) -> bool {
        !batch.open.is_empty()
            || !self.carried.is_empty()
            || self.questions.iter().any(|question| {
                batch.given.contains(&question.lesson_id)
                    || (question.source_project.is_some() && question.last_shown_by.is_none())
            })
    }
}

impl Request {
    pub fn sha(&self) -> String {
        fingerprint(&self.user)
    }

    pub fn chars(&self) -> usize {
        chars(SYSTEM) + chars(&self.user)
    }
}

pub fn fingerprint(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub lessons: Vec<LessonAnswer>,
    pub answered: Vec<QuestionAnswer>,
    pub standing: Vec<String>,
    pub findings: Vec<FindingAnswer>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LessonAnswer {
    pub lesson: i64,
    pub decision: Decision,
    #[serde(default)]
    pub evidence: Vec<i64>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub with: i64,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub waits_for: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct QuestionAnswer {
    pub question: i64,
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub evidence: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FindingAnswer {
    pub point: String,
    #[serde(default)]
    pub detail: String,
}

fn object(properties: Value) -> Value {
    let required: Vec<String> = properties
        .as_object()
        .map(|fields| fields.keys().cloned().collect())
        .unwrap_or_default();
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
        "required": required,
    })
}

fn list(items: Value) -> Value {
    json!({"type": "array", "items": items})
}

pub fn schema() -> Value {
    let text = json!({"type": "string"});
    let number = json!({"type": "integer"});
    object(json!({
        "lessons": list(object(json!({
            "lesson": number,
            "decision": {"type": "string", "enum": ["keep", "watch", "reword", "withdraw", "join"]},
            "evidence": list(number.clone()),
            "reason": text,
            "text": text,
            "with": number,
            "question": text,
            "waits_for": text,
        }))),
        "answered": list(object(json!({
            "question": number,
            "answer": text,
            "evidence": list(number.clone()),
        }))),
        "standing": list(text.clone()),
        "findings": list(object(json!({"point": text, "detail": text}))),
    }))
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;
