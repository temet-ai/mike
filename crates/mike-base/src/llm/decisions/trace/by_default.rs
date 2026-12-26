use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio::time::Instant;
use uuid::Uuid;

use super::ByRule;
use super::entry::{Asking, Attempt, Entry, Opportunity, Origin, answer_rows, role_of};
use super::writer::{self, Work};
use crate::llm::decisions::fitted::{Fitted, LEARNED};
use crate::llm::decisions::learning::{self, Learned, axis_of};
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::{Answer, Question};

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
    let rule = format!("rule/default@{version}");
    Some(match learning::version(point, variant) {
        Some(fitted) => format!("{rule}+{fitted}"),
        None => rule,
    })
}

type Facts<'a> = (&'a Value, &'a BTreeMap<String, Question>);

#[derive(Debug, Clone)]
pub struct AnsweredHere {
    at: DateTime<Utc>,
    fitted: Fitted,
    by: Option<ByRule>,
    revision: Option<String>,
    elapsed_us: u64,
    timing: Value,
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

impl AnsweredHere {
    pub fn fit(&self, question_key: &str) -> Option<&Learned> {
        self.fitted.looked_up().0.get(question_key)
    }

    pub fn is_by_default(&self) -> bool {
        self.by.is_some()
    }

    fn answers(&self) -> BTreeMap<String, Answer> {
        let mut answers = self
            .by
            .as_ref()
            .map_or_else(BTreeMap::new, |by| by.answers.clone());
        answers.extend(self.fitted.answers());
        answers
    }

    fn answerer(&self) -> String {
        let digests = || {
            let fits = self.fitted.looked_up().0.values();
            let digests: Vec<&str> = fits.map(|fit| fit.digest.as_str()).collect();
            digests.join("+")
        };
        self.by.as_ref().map_or_else(
            || format!("{LEARNED}+{}", digests()),
            |by| format!("rule/{}", by.rule),
        )
    }
}

impl Decider {
    pub fn answer_here(
        &self,
        question_set: &str,
        (state, questions): Facts<'_>,
        rule: impl FnOnce() -> ByRule,
    ) -> AnsweredHere {
        let (at, started) = (Utc::now(), Instant::now());
        let fitted = Fitted::of(self.point, question_set, state, questions);
        let decided = questions.keys().filter(|key| fitted.decides(key)).count();
        let ruled = Instant::now();
        let by = (!fitted.answers_all(questions)).then(rule);
        let fallback_us = by.as_ref().map_or(0, |_| micros(ruled.elapsed()).max(1));
        let elapsed_us = micros(started.elapsed()).max(1);
        let timing = json!({
            "elapsed_us": elapsed_us, "lookup_us": fitted.looked_up().1, "fallback_us": fallback_us,
            "remaining": questions.len() - decided, "decided": decided,
        });
        AnsweredHere {
            at,
            revision: revision_of(self.point, question_set, questions),
            fitted,
            by,
            elapsed_us,
            timing,
        }
    }

    pub fn record_here(
        &self,
        question_set: &str,
        (state, questions): Facts<'_>,
        subject: &DecisionSubject,
        answered: &AnsweredHere,
    ) -> Asked {
        let asking = Asking {
            point: self.point,
            variant: question_set,
            state,
            questions,
            subject,
            mode: self.mode,
            at: answered.at,
        };
        let by_rule = answered
            .by
            .iter()
            .flat_map(|by| answer_rows("rule", &by.answers));
        let answers = by_rule
            .filter(|row| !answered.fitted.decides(&row.question_key))
            .chain(answered.fitted.rows())
            .collect();
        let answerer = answered.answerer();
        let attempt = Attempt {
            id: Uuid::new_v4(),
            role: role_of(self.mode),
            origin: if answered.is_by_default() {
                Origin::Rule
            } else {
                Origin::Fresh
            },
            outcome: "answered",
            error: None,
            answerer_revision: answered
                .revision
                .clone()
                .unwrap_or_else(|| answerer.clone()),
            answerer,
            record_id: None,
            reused_record_id: None,
            thresholds: json!({}),
            asked_at: answered.at,
            took_ms: Some(answered.elapsed_us / 1_000),
            deadline_ms: None,
            timing: Some(answered.timing.clone()),
            answers,
        };
        let attempt_id = attempt.id;
        let entry = Entry {
            opportunity: Opportunity::of(&asking, self.persist().host_machine())
                .with_the_numbers_a_fit_reads(&asking),
            attempt: Some(attempt),
        };
        writer::put(self.persist(), Work::Attempt(Box::new(entry)));
        Asked {
            attempt_id: Some(attempt_id),
            ..Asked::answered(answered.answers())
        }
    }
}
