use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

use super::ProposerDeps;
use super::heard::{FAILURES_BEFORE_STOP, Heard, heard};
use crate::lesson_evidence::asking::{Item, NOTHING_DONE, about, lesson_source, with_features};
use crate::lesson_evidence::{keys, wording};
use crate::lesson_shape::{Assessment, Shape, opens_with_status_word};
use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::trace::ItemEffect;
use crate::llm::decisions::{Question, record::DecisionSubject};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::shape::UncheckedLesson;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const POINT: &str = "lesson_shape";
pub const QUESTION_SET: &str = "lesson_shape_v1";
pub const MIN_RULE: f64 = 0.7;
pub const MAX_STATUS: f64 = 0.3;
const GROUP: usize = 5;
const MAX_CALLS: usize = 4;
const TEXT_CHARS: usize = 700;
const VERIFIER_TOPIC_PREFIX: &str = "verifier:";

fn question_key(id: i64) -> String {
    format!("lesson_{id}")
}

pub fn may_state_a_rule(rule_probability: Option<f64>) -> bool {
    rule_probability.is_some_and(|p| p > MAX_STATUS)
}

pub fn states_a_rule(p: f64) -> Option<bool> {
    if p >= MIN_RULE {
        Some(true)
    } else {
        (!may_state_a_rule(Some(p))).then_some(false)
    }
}

pub fn is_worded_like_a_status(topic: Option<&str>, shape: Shape) -> bool {
    let verifier = topic.is_some_and(|t| t.starts_with(VERIFIER_TOPIC_PREFIX));
    shape == Shape::Status && !verifier
}

pub fn waits_for_an_answer(
    decisions: Option<&DecisionEnv>,
    topic: Option<&str>,
    assessment: &Assessment,
) -> bool {
    is_worded_like_a_status(topic, assessment.shape)
        && decisions
            .and_then(|env| env.decider(POINT))
            .is_some_and(|decider| decider.applies())
}

pub fn candidates<'a>(
    rows: &'a [UncheckedLesson],
    findings: &[(i64, Assessment)],
) -> Vec<&'a UncheckedLesson> {
    rows.iter()
        .filter(|row| {
            findings.iter().any(|(id, a)| {
                *id == row.id && is_worded_like_a_status(row.topic.as_deref(), a.shape)
            })
        })
        .collect()
}

pub fn questions(group: &[&UncheckedLesson]) -> BTreeMap<String, Question> {
    group
        .iter()
        .map(|row| {
            (
                question_key(row.id),
                noul(
                    &format!(
                        "Does lesson {} state a rule or instruction a later session can act on, as opposed to reporting what was done or what state something is in?",
                        row.id
                    ),
                    "the text states a rule, a definition or an instruction a later session can follow",
                    "the text only reports an outcome or a status",
                ),
            )
        })
        .collect()
}

pub fn state(group: &[&UncheckedLesson]) -> Value {
    json!({
        "lessons": group
            .iter()
            .map(|row| json!({
                "id": row.id,
                "topic": row.topic,
                "text": head_chars(&row.text, TEXT_CHARS),
                "opens_with_status_word": opens_with_status_word(&row.text),
            }))
            .collect::<Vec<_>>(),
    })
}

pub fn items(group: &[&UncheckedLesson]) -> Vec<Item> {
    group
        .iter()
        .map(|row| {
            let mut features = wording::features(&row.text);
            features.insert(
                "opens_with_status_word".to_owned(),
                json!(f64::from(u8::from(opens_with_status_word(&row.text)))),
            );
            Item::new(question_key(row.id), keys::lesson(row.id, row.revision))
                .revision(row.revision)
                .group(keys::family(row.id))
                .features(features)
        })
        .collect()
}

pub fn compose(asked: &Asked, group: &[&UncheckedLesson]) -> Vec<(i64, f64)> {
    group
        .iter()
        .filter_map(|row| {
            let p = asked.noul(&question_key(row.id))?;
            (p >= MIN_RULE).then_some((row.id, p))
        })
        .collect()
}

pub fn answered<'a>(
    asked: &'a Asked,
    group: &'a [&UncheckedLesson],
) -> impl std::iter::Iterator<Item = (i64, f64)> + 'a {
    group
        .iter()
        .filter_map(|row| Some((row.id, asked.noul(&question_key(row.id))?)))
}

fn effects(asked: &Asked, group: &[&UncheckedLesson], in_force: bool) -> Vec<ItemEffect> {
    answered(asked, group)
        .map(|(id, p)| {
            let read = states_a_rule(p);
            let action = match read {
                _ if !in_force => NOTHING_DONE,
                Some(true) => "kept_as_rule",
                None => "rewrite_or_keep",
                Some(false) => "rewrite_or_retire",
            };
            let mut effect = ItemEffect::new(question_key(id), "lesson_shape_findings", action);
            effect.effective = read.filter(|_| in_force).map(Value::from);
            effect.destination = Some(format!("lesson:{id}"));
            effect
        })
        .collect()
}

pub fn applied_score(asked: &Asked, group: &[&UncheckedLesson]) -> f64 {
    let scores: Vec<f64> = group
        .iter()
        .filter_map(|row| asked.noul(&question_key(row.id)))
        .map(|p| if p >= MIN_RULE { p } else { 1.0 - p })
        .collect();
    if scores.is_empty() {
        return 0.0;
    }
    scores.iter().sum::<f64>() / scores.len() as f64
}

fn cleared(assessment: &Assessment, p: f64) -> Assessment {
    Assessment {
        shape: Shape::Rule,
        detail: format!(
            "a rule; the decision model judged that it states one (probability {p:.2})"
        ),
        chars: assessment.chars,
    }
}

struct Gate<'a> {
    decider: &'a Decider,
    findings: &'a mut [(i64, Assessment)],
    open: HashSet<i64>,
    probabilities: Vec<(i64, f64)>,
    answers_left: usize,
    failures_in_a_row: usize,
}

impl Gate<'_> {
    fn may_ask(&self) -> bool {
        self.answers_left > 0 && self.failures_in_a_row < FAILURES_BEFORE_STOP
    }

    async fn ask_together(&mut self, group: &[&UncheckedLesson]) {
        if self.ask(group).await.is_the_calls_own_failure() && group.len() > 1 {
            self.failures_in_a_row -= 1;
            for lesson in group {
                if self.may_ask() {
                    self.ask(std::slice::from_ref(lesson)).await;
                }
            }
        }
    }

    async fn ask(&mut self, group: &[&UncheckedLesson]) -> Heard {
        let items = items(group);
        let sources = group
            .iter()
            .map(|row| lesson_source(row.id, Some(row.revision)))
            .collect();
        let asked = self
            .decider
            .ask(
                QUESTION_SET,
                with_features(state(group), &items),
                questions(group),
                about(DecisionSubject::default(), None, &items, sources),
                json!({ "min_rule": MIN_RULE }),
            )
            .await;
        let rules = compose(&asked, group);
        let applied = if rules.is_empty() { "none" } else { "chosen" };
        let lesson_ids: Vec<i64> = rules.iter().map(|(id, _)| *id).collect();
        let score = applied_score(&asked, group);
        self.decider
            .mark_items(
                &asked,
                asked.composed(json!({ "score": score, "lesson_ids": lesson_ids })),
                applied,
                &effects(&asked, group, self.decider.applies()),
            )
            .await;
        self.take_in(answered(&asked, group).collect(), rules);
        heard(&asked)
    }

    fn take_in(&mut self, settled: Vec<(i64, f64)>, rules: Vec<(i64, f64)>) {
        if settled.is_empty() {
            self.failures_in_a_row += 1;
            return;
        }
        self.answers_left -= 1;
        self.failures_in_a_row = 0;
        if !self.decider.applies() {
            return;
        }
        for (id, _) in &settled {
            self.open.remove(id);
        }
        self.probabilities.extend(settled);
        for (id, p) in rules {
            if let Some((_, assessment)) = self.findings.iter_mut().find(|(fid, _)| *fid == id) {
                *assessment = cleared(assessment, p);
            }
        }
    }
}

async fn waiting_lessons(persist: &PersistHandle) -> Vec<i64> {
    persist
        .lessons()
        .lessons_waiting_after_unusable_answers(POINT)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "lesson_proposer: earlier unusable shape answers could not be read");
            Vec::new()
        })
}

pub async fn clear_false_status(
    deps: &ProposerDeps<'_>,
    rows: &[UncheckedLesson],
    findings: &mut Vec<(i64, Assessment)>,
) -> Vec<(i64, f64)> {
    let Some(decider) = deps.decisions.and_then(|e| e.decider(POINT)) else {
        return Vec::new();
    };
    let mut wanted = candidates(rows, findings);
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut gate = Gate {
        decider: &decider,
        open: wanted.iter().map(|row| row.id).collect(),
        findings,
        answers_left: MAX_CALLS,
        failures_in_a_row: 0,
        probabilities: Vec::new(),
    };
    let waiting = waiting_lessons(deps.persist).await;
    wanted.retain(|row| !waiting.contains(&row.id));
    for group in wanted.chunks(GROUP) {
        if !gate.may_ask() {
            break;
        }
        gate.ask_together(group).await;
    }
    let Gate {
        open,
        probabilities,
        ..
    } = gate;
    if decider.applies() {
        findings.retain(|(id, _)| !open.contains(id));
    }
    probabilities
}

#[cfg(test)]
#[path = "shape_gate_tests.rs"]
mod tests;
