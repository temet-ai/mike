use std::collections::BTreeMap;
use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};
use tokio::time::Instant;
use uuid::Uuid;

use super::ByRule;
use super::entry::{Asking, Attempt, Entry, Opportunity, Origin, answer_rows, role_of};
use super::writer::{self, Work};
use crate::llm::decisions::Question;
use crate::llm::decisions::learning::axis_of;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;

const RULES: [(&str, &str, &str, u32); 3] = [
    ("log_group", "log_group_template_v1", "same", 1),
    (
        "correction_classifier",
        "correction_link_v1",
        "answers_turn",
        1,
    ),
    ("search_grade", "search_grade_v1", "used_result", 1),
];

pub fn revision(point: &str, variant: &str, axis: &str) -> Option<String> {
    let (.., version) = RULES
        .iter()
        .find(|(p, v, a, _)| (*p, *v, *a) == (point, variant, axis))?;
    Some(format!("rule/default@{version}"))
}

fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_nanos().div_ceil(1_000)).unwrap_or(u64::MAX)
}

fn revision_of(
    point: &str,
    variant: &str,
    questions: &BTreeMap<String, Question>,
) -> Option<String> {
    let mut asked = questions.keys().map(|key| axis_of(key));
    let only = asked.next().filter(|_| asked.next().is_none())?;
    revision(point, variant, &only)
}

impl Decider {
    pub fn answer_by_default(
        &self,
        question_set: &str,
        (state, questions): (&Value, &BTreeMap<String, Question>),
        subject: &DecisionSubject,
        rule: impl FnOnce() -> ByRule,
    ) -> Asked {
        let (at, started) = (Utc::now(), Instant::now());
        let by = rule();
        let elapsed_us = micros(started.elapsed()).max(1);
        let asking = Asking {
            point: self.point,
            variant: question_set,
            state,
            questions,
            subject,
            mode: self.mode,
            at,
        };
        let answerer = format!("rule/{}", by.rule);
        let attempt = Attempt {
            id: Uuid::new_v4(),
            role: role_of(self.mode),
            origin: Origin::Rule,
            outcome: "answered",
            error: None,
            answerer_revision: revision_of(self.point, question_set, questions)
                .unwrap_or_else(|| answerer.clone()),
            answerer,
            record_id: None,
            reused_record_id: None,
            thresholds: json!({}),
            asked_at: at,
            took_ms: Some(elapsed_us / 1_000),
            deadline_ms: None,
            timing: Some(json!({ "elapsed_us": elapsed_us })),
            answers: answer_rows("rule", &by.answers),
        };
        let attempt_id = attempt.id;
        let entry = Entry {
            opportunity: Opportunity::of(&asking, self.persist().host_machine())
                .with_its_numbers(&asking),
            attempt: Some(attempt),
        };
        writer::put(self.persist(), Work::Attempt(Box::new(entry)));
        Asked {
            attempt_id: Some(attempt_id),
            ..Asked::answered(by.answers)
        }
    }
}
