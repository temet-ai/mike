use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::reach::Reach;
use crate::lesson_shape::assess;
use crate::llm::{LlmError, OpenRouterClient};

pub const PROMPT: &str = include_str!("compare.md");
pub const NEAREST: i64 = 5;
pub const MAX_DISTANCE: f32 = 0.6;
const NOT_ANSWERED: &str = "the model gave no answer for it";

#[derive(Debug, Clone, PartialEq)]
pub struct NearFind {
    pub find_id: i64,
    pub project_id: i64,
    pub rule: String,
    pub left_out: String,
    pub distance: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NearLesson {
    pub lesson_id: i64,
    pub text: String,
    pub project_id: i64,
    pub backed_by: Vec<i64>,
    pub shared: bool,
    pub by_mike: bool,
    pub distance: f32,
}

impl NearLesson {
    pub fn planned_id(group: usize) -> i64 {
        i64::try_from(group).map_or(i64::MIN, i64::wrapping_neg)
    }

    fn candidate(&self) -> Candidate {
        match usize::try_from(self.lesson_id.wrapping_neg()) {
            Ok(group) if group > 0 => Candidate::NewLessonOfGroup(group),
            _ => Candidate::Lesson(self.lesson_id),
        }
    }

    pub fn can_reach(&self, project_id: i64) -> bool {
        self.shared || self.by_mike || self.project_id == project_id
    }

    pub fn is_shared_with(&self, projects: &[i64], no_project: i64) -> bool {
        let mut all = vec![self.project_id];
        all.extend(&self.backed_by);
        all.extend(projects);
        self.shared || (self.by_mike && Reach::of(&all, no_project).shared)
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Near {
    pub finds: Vec<NearFind>,
    pub lessons: Vec<NearLesson>,
}

impl Near {
    pub fn is_empty(&self) -> bool {
        self.finds.is_empty() && self.lessons.is_empty()
    }

    pub fn projects_behind(&self, new_find: i64, find_ids: &[i64]) -> Vec<i64> {
        let mut projects = vec![new_find];
        projects.extend(
            self.finds
                .iter()
                .filter(|find| find_ids.contains(&find.find_id))
                .map(|find| find.project_id),
        );
        projects
    }

    pub fn lesson(&self, lesson_id: i64) -> Option<&NearLesson> {
        self.lessons
            .iter()
            .find(|lesson| lesson.lesson_id == lesson_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Candidate {
    Find(i64),
    Lesson(i64),
    NewLessonOfGroup(usize),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compared {
    pub candidate: Candidate,
    pub distance: f32,
    pub same: bool,
    pub reason: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Wait,
    Evidence { lesson_id: i64, finds: Vec<i64> },
    NewLesson { rule: String, finds: Vec<i64> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub decision: Decision,
    pub compared: Vec<Compared>,
    pub cost_usd: Option<f64>,
}

impl Comparison {
    pub fn alone() -> Self {
        Self {
            decision: Decision::Wait,
            compared: Vec::new(),
            cost_usd: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewFind<'a> {
    pub rule: &'a str,
    pub left_out: &'a str,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Answer {
    pub id: String,
    #[serde(default)]
    pub reason: String,
    pub same: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CompareAnswer {
    #[serde(default)]
    pub answers: Vec<Answer>,
    #[serde(default)]
    pub rule: String,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "answers": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "id": {"type": "string"},
                        "reason": {"type": "string"},
                        "same": {"type": "boolean"},
                    },
                    "required": ["id", "reason", "same"],
                },
            },
            "rule": {"type": "string"},
        },
        "required": ["answers", "rule"],
    })
}

fn write_find(out: &mut String, left_out: &str, rule: &str) {
    let _ = writeln!(out, "Left out: {left_out}\nRule: {rule}\n");
}

pub fn build_input(new: NewFind<'_>, near: &Near, max_chars: usize) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## CHARACTER LIMIT FOR rule\n{max_chars}\n");
    let _ = writeln!(out, "## THE NEW FIND");
    write_find(&mut out, new.left_out, new.rule);
    let _ = writeln!(out, "## FINDS OF OTHER SESSIONS");
    if near.finds.is_empty() {
        out.push_str("(none)\n\n");
    }
    for (index, find) in near.finds.iter().enumerate() {
        let _ = writeln!(out, "F{}", index + 1);
        write_find(&mut out, &find.left_out, &find.rule);
    }
    let _ = writeln!(out, "## LESSONS THAT EXIST");
    if near.lessons.is_empty() {
        out.push_str("(none)\n");
    }
    for (index, lesson) in near.lessons.iter().enumerate() {
        let _ = writeln!(out, "L{}\n{}\n", index + 1, lesson.text);
    }
    out
}

fn answered(answer: &CompareAnswer, id: &str) -> (bool, String) {
    answer
        .answers
        .iter()
        .find(|given| given.id.trim().eq_ignore_ascii_case(id))
        .map_or((false, NOT_ANSWERED.to_owned()), |given| {
            (given.same, given.reason.trim().to_owned())
        })
}

fn compared(near: &Near, answer: &CompareAnswer) -> Vec<Compared> {
    let finds = near.finds.iter().enumerate().map(|(index, find)| {
        let (same, reason) = answered(answer, &format!("F{}", index + 1));
        Compared {
            candidate: Candidate::Find(find.find_id),
            distance: find.distance,
            same,
            reason,
            text: find.rule.clone(),
        }
    });
    let lessons = near.lessons.iter().enumerate().map(|(index, lesson)| {
        let (same, reason) = answered(answer, &format!("L{}", index + 1));
        Compared {
            candidate: lesson.candidate(),
            distance: lesson.distance,
            same,
            reason,
            text: lesson.text.clone(),
        }
    });
    finds.chain(lessons).collect()
}

fn covering_rule(rule: &str, answer: &CompareAnswer, max_chars: usize) -> String {
    let covering = answer.rule.trim();
    if covering.is_empty() || !assess(covering, None, max_chars).is_rule() {
        return rule.to_owned();
    }
    covering.to_owned()
}

pub fn settle(
    new: NewFind<'_>,
    near: &Near,
    answer: &CompareAnswer,
    max_chars: usize,
) -> (Decision, Vec<Compared>) {
    let compared = compared(near, answer);
    let is_same = |candidate: Candidate| {
        compared
            .iter()
            .any(|entry| entry.candidate == candidate && entry.same)
    };
    let alike: Vec<&NearFind> = near
        .finds
        .iter()
        .filter(|find| is_same(Candidate::Find(find.find_id)))
        .collect();
    let told = near
        .lessons
        .iter()
        .find(|lesson| is_same(lesson.candidate()));
    let decision = match told {
        Some(lesson) => Decision::Evidence {
            lesson_id: lesson.lesson_id,
            finds: alike
                .iter()
                .filter(|find| lesson.can_reach(find.project_id))
                .map(|find| find.find_id)
                .collect(),
        },
        None if alike.is_empty() => Decision::Wait,
        None => Decision::NewLesson {
            rule: covering_rule(new.rule, answer, max_chars),
            finds: alike.iter().map(|find| find.find_id).collect(),
        },
    };
    (decision, compared)
}

pub async fn call(
    llm: &OpenRouterClient,
    system: &str,
    new: NewFind<'_>,
    near: &Near,
    max_chars: usize,
) -> Result<Comparison, LlmError> {
    let (answer, usage) = llm
        .verdict_with_usage::<CompareAnswer>(system, &build_input(new, near, max_chars), schema())
        .await?;
    let (decision, compared) = settle(new, near, &answer, max_chars);
    Ok(Comparison {
        decision,
        compared,
        cost_usd: usage.cost_usd,
    })
}

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;
