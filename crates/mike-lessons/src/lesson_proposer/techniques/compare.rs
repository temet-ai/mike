use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{Value, json};

use super::private_text::{holds_a_private_key, scrub};
use super::refusal::Refusal;
use super::wording::fit_to_keep;
use crate::lesson_proposer::prompt::write_guidance;
use crate::llm::{CallUsage, LlmError, OpenRouterClient};
use crate::store::persistence::lessons::proposals::worked_examples::NearLesson;
use crate::store::persistence::project_knowledge::GuidanceRow;

const PROMPT: &str = include_str!("compare.md");

#[derive(Debug, Clone, Copy)]
pub struct Near<'a> {
    pub lessons: &'a [NearLesson],
    pub documents: &'a [GuidanceRow],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    New,
    SameMethod,
    AlreadyCovered,
    Contradicts,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Answer {
    pub relation: Relation,
    #[serde(default)]
    pub lesson: String,
    #[serde(default)]
    pub document: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Standing {
    New,
    Disagrees { lesson_id: i64, distance: f64 },
    Backs { lesson_id: i64 },
    TurnedDown(Refusal),
}

fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "relation": {"type": "string",
                         "enum": ["new", "same_method", "already_covered", "contradicts"]},
            "lesson": {"type": "string"},
            "document": {"type": "string"},
            "reason": {"type": "string"},
        },
        "required": ["relation", "lesson", "document", "reason"],
    })
}

impl Near<'_> {
    pub fn is_empty(&self) -> bool {
        self.lessons.is_empty() && self.documents.is_empty()
    }

    fn lesson(&self, mark: &str) -> Option<&NearLesson> {
        let mark = mark.trim();
        let number: usize = mark
            .strip_prefix(['L', 'l'])
            .and_then(|number| number.parse().ok())?;
        self.lessons.get(number.checked_sub(1)?)
    }

    fn document(&self, named: &str) -> Option<&GuidanceRow> {
        let named = named.trim();
        if named.is_empty() {
            return None;
        }
        self.documents.iter().find(|row| row.cited_by(named))
    }
}

pub(super) fn render(example: &str, near: Near<'_>) -> Option<String> {
    let mut out = format!("## THE NEW EXAMPLE\n{example}\n\n## LESSONS\n");
    if near.lessons.is_empty() {
        out.push_str("(none)\n");
    }
    for (index, lesson) in near.lessons.iter().enumerate() {
        let sort = if lesson.is_example {
            "worked example"
        } else {
            "lesson"
        };
        let _ = writeln!(out, "L{} ({sort})\n{}\n", index + 1, lesson.text);
    }
    if !near.documents.is_empty() {
        write_guidance(&mut out, near.documents);
    }
    (!holds_a_private_key(&out)).then(|| scrub(&out))
}

fn against_lesson(relation: Relation, lesson: &NearLesson) -> Standing {
    let lesson_id = lesson.lesson_id;
    match relation {
        Relation::New => Standing::New,
        Relation::Contradicts if lesson.withdrawn => Standing::New,
        Relation::Contradicts => Standing::Disagrees {
            lesson_id,
            distance: lesson.distance,
        },
        Relation::SameMethod | Relation::AlreadyCovered if lesson.withdrawn => {
            Standing::TurnedDown(Refusal::WithdrawnBefore(lesson_id))
        }
        Relation::SameMethod if lesson.is_example => Standing::Backs { lesson_id },
        Relation::SameMethod | Relation::AlreadyCovered => {
            Standing::TurnedDown(Refusal::CoveredByLesson(lesson_id))
        }
    }
}

pub fn settle(answer: &Answer, near: Near<'_>) -> Result<Standing, String> {
    if answer.relation == Relation::New {
        return Ok(Standing::New);
    }
    if let Some(lesson) = near.lesson(&answer.lesson) {
        return Ok(against_lesson(answer.relation, lesson));
    }
    let Some(document) = near.document(&answer.document) else {
        return Err(format!(
            "the answer {:?} names no lesson or file that was shown",
            answer.relation
        ));
    };
    let path = document.relative_path.clone();
    Ok(Standing::TurnedDown(match answer.relation {
        Relation::Contradicts => Refusal::DisagreesWithFile(path),
        _ => Refusal::CoveredByFile(path),
    }))
}

pub async fn call(llm: &OpenRouterClient, prompt: &str) -> Result<(Answer, CallUsage), LlmError> {
    let (answer, usage) = llm
        .verdict_with_usage::<Answer>(PROMPT, prompt, schema())
        .await?;
    let reason = fit_to_keep(&answer.reason);
    Ok((Answer { reason, ..answer }, usage))
}

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;
