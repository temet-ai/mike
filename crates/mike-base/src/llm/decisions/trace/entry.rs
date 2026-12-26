use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{ItemTrace, LEARNING, keys, take_features};
use crate::llm::decisions::learning::Learned;
use crate::llm::decisions::learning::features::features_of;
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::llm::decisions::{Answer, Question};

const READ_FROM_THE_FACTS: &str = "read_from_the_facts_1";

pub struct Asking<'a> {
    pub point: &'a str,
    pub variant: &'a str,
    pub state: &'a Value,
    pub questions: &'a BTreeMap<String, Question>,
    pub subject: &'a DecisionSubject,
    pub mode: DecisionMode,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Eligibility {
    Eligible,
    PolicySkip,
    SettledByRule,
    NoCandidates,
    EvidenceMissing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Fresh,
    Reused,
    Kept,
    Rule,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub question_key: String,
    pub axis: String,
    pub item_key: String,
    pub item_revision: Option<String>,
    pub position: usize,
    pub target_type: &'static str,
    pub options: Option<Value>,
    pub question_hash: Option<String>,
    pub left_out_by: Option<&'static str>,
    pub score: Option<f64>,
    pub session_id: Option<i64>,
    pub operator_turn_id: Option<i64>,
    pub request_id: Option<i64>,
    pub group_key: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Opportunity {
    pub id: Uuid,
    pub point: String,
    pub variant: String,
    pub subject_key: String,
    pub group_key: String,
    pub mode: &'static str,
    pub eligibility: Eligibility,
    pub reason: Option<String>,
    pub subject: DecisionSubject,
    pub first_asked_at: DateTime<Utc>,
    pub known_until: DateTime<Utc>,
    pub captured: &'static str,
    pub machine_uuid: Option<Uuid>,
    pub state_hash: String,
    pub state: Option<Value>,
    pub questions: Option<Value>,
    pub features: Value,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Attempt {
    pub id: Uuid,
    pub role: &'static str,
    pub origin: Origin,
    pub outcome: &'static str,
    pub error: Option<String>,
    pub answerer: String,
    pub answerer_revision: String,
    pub record_id: Option<i64>,
    pub reused_record_id: Option<i64>,
    pub thresholds: Value,
    pub asked_at: DateTime<Utc>,
    pub took_ms: Option<u64>,
    pub deadline_ms: Option<u64>,
    pub timing: Option<Value>,
    pub answers: Vec<AnswerRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnswerRow {
    pub question_key: String,
    pub method: &'static str,
    pub decides: bool,
    pub artifact_id: Option<i64>,
    pub digest: Option<String>,
    pub answer: Option<String>,
    pub probability: Option<f64>,
    pub shares: Option<Value>,
    pub set_aside_by: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub opportunity: Opportunity,
    pub attempt: Option<Attempt>,
}

pub fn is_captured(mode: DecisionMode) -> bool {
    matches!(mode, DecisionMode::On | DecisionMode::Shadow)
}

pub fn role_of(mode: DecisionMode) -> &'static str {
    match mode {
        DecisionMode::On => "active",
        DecisionMode::Shadow | DecisionMode::Replay | DecisionMode::Cli => "comparison",
    }
}

fn target_type(question: &Question) -> (&'static str, Option<Value>) {
    match question {
        Question::Noul { .. } => ("yes_no", None),
        Question::Choice { criteria, .. } => {
            ("choice", Some(json!(criteria.keys().collect::<Vec<_>>())))
        }
        Question::Score { criteria, .. } => ("score", Some(json!(criteria.len()))),
    }
}

fn items(asking: &Asking<'_>, subject_key: &str) -> Vec<Item> {
    let trace = &asking.subject.trace;
    let item = |question_key: &str, given: Option<&ItemTrace>, position: usize| Item {
        question_key: question_key.to_owned(),
        axis: keys::axis(question_key),
        item_key: given
            .map(|item| item.item_key.clone())
            .filter(|key| !key.is_empty())
            .unwrap_or_else(|| keys::item_key(asking.point, subject_key, question_key)),
        item_revision: given.and_then(|item| item.revision.clone()),
        position,
        target_type: "yes_no",
        options: None,
        question_hash: None,
        left_out_by: None,
        score: None,
        session_id: given.and_then(|item| item.session_id),
        operator_turn_id: given.and_then(|item| item.operator_turn_id),
        request_id: given.and_then(|item| item.request_id),
        group_key: given.and_then(|item| item.group_key.clone()),
    };
    let asked = asking
        .questions
        .iter()
        .enumerate()
        .map(|(at, (key, question))| {
            let (target_type, options) = target_type(question);
            Item {
                target_type,
                options,
                question_hash: serde_json::to_value(question)
                    .ok()
                    .map(|q| keys::hash_of(&q)),
                ..item(key, trace.items.get(key), at)
            }
        });
    let left_out = trace
        .left_out
        .iter()
        .filter(|left| !asking.questions.contains_key(&left.question_key))
        .enumerate()
        .map(|(at, left)| Item {
            left_out_by: Some(left.by),
            score: left.score,
            ..item(
                &left.question_key,
                Some(&left.item),
                asking.questions.len() + at,
            )
        });
    asked.chain(left_out).collect()
}

pub struct Decided {
    pub opportunity_id: Uuid,
    pub subject_key: String,
    pub facts_hash: String,
}

impl Opportunity {
    pub fn facts_are_kept_elsewhere(&mut self) {
        self.state = None;
        self.questions = None;
    }

    pub fn joins(&mut self, earlier: &Decided) {
        let own = keys::subject_key(&self.subject, &earlier.facts_hash);
        if keys::is_the_same_decision(&own, &earlier.subject_key) {
            self.id = earlier.opportunity_id;
        }
    }

    pub fn of(asking: &Asking<'_>, machine_uuid: Option<Uuid>) -> Self {
        let state_hash = keys::hash_of(asking.state);
        let mut state = asking.state.clone();
        let features = take_features(&mut state);
        let subject_key = keys::subject_key(asking.subject, &state_hash);
        Self {
            id: keys::opportunity_id(asking.point, asking.variant, &subject_key, &state_hash),
            point: asking.point.to_owned(),
            variant: asking.variant.to_owned(),
            group_key: keys::group_key(asking.subject, &subject_key),
            items: items(asking, &subject_key),
            subject_key,
            mode: asking.mode.as_str(),
            eligibility: Eligibility::Eligible,
            reason: None,
            subject: asking.subject.clone(),
            first_asked_at: asking.at,
            known_until: asking
                .subject
                .trace
                .known_until
                .map_or(asking.at, |until| until.min(asking.at)),
            captured: "live",
            machine_uuid,
            state_hash,
            state: Some(state),
            questions: (!asking.questions.is_empty()).then(|| json!(asking.questions)),
            features,
        }
    }

    pub fn with_the_numbers_a_fit_reads(mut self, asking: &Asking<'_>) -> Self {
        if asking.state.get(LEARNING).is_some() {
            return self;
        }
        let read: Map<String, Value> = asking
            .questions
            .keys()
            .map(|key| (key.clone(), features_of(key, asking.state)))
            .filter(|(_, numbers)| numbers.as_object().is_some_and(|named| !named.is_empty()))
            .collect();
        if !read.is_empty() {
            self.features = Value::Object(read);
            self.subject.trace.feature_version = Some(READ_FROM_THE_FACTS.to_owned());
        }
        self
    }

    pub fn not_eligible(mut self, eligibility: Eligibility, reason: &str) -> Self {
        self.eligibility = eligibility;
        self.reason = Some(reason.to_owned());
        self
    }
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

pub fn answer_row(question_key: &str, method: &'static str, answer: &Answer) -> AnswerRow {
    let (answer, probability, shares) = match answer {
        Answer::Noul { noul, .. } => {
            let yes = *noul >= 0.5;
            let sure = if yes { *noul } else { 1.0 - noul };
            let shares = json!({ "true": noul, "false": 1.0 - noul });
            (Some(yes.to_string()), Some(sure), Some(shares))
        }
        Answer::Choice {
            choice,
            probabilities,
            confidence,
        } => (
            Some(choice.clone()),
            probabilities.get(choice).copied().or(*confidence),
            Some(json!(probabilities)),
        ),
        Answer::Score {
            score,
            probabilities,
            confidence,
        } => (
            Some(number(*score)),
            *confidence,
            Some(json!(probabilities)),
        ),
        Answer::Refusal => (None, None, None),
    };
    AnswerRow {
        question_key: question_key.to_owned(),
        method,
        decides: true,
        artifact_id: None,
        digest: None,
        answer,
        probability: probability.map(|p| p.clamp(0.0, 1.0)),
        shares,
        set_aside_by: None,
    }
}

impl AnswerRow {
    pub fn learned(question_key: &str, fit: &Learned) -> Self {
        Self {
            decides: fit.decides,
            artifact_id: Some(fit.artifact_id),
            digest: Some(fit.digest.clone()),
            answer: Some(fit.text.clone()),
            probability: Some(fit.confidence.clamp(0.0, 1.0)),
            set_aside_by: fit.set_aside_by,
            ..answer_row(question_key, "learned", &fit.answer)
        }
    }

    pub fn made_by(self, maker: Option<&Maker>) -> Self {
        match maker {
            None => self,
            Some(maker) => Self {
                method: if maker.artifact_id.is_some() {
                    "learned"
                } else {
                    self.method
                },
                artifact_id: maker.artifact_id,
                digest: maker.digest.clone(),
                probability: maker.probability,
                shares: maker.shares.clone(),
                ..self
            },
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Maker {
    pub artifact_id: Option<i64>,
    pub digest: Option<String>,
    pub probability: Option<f64>,
    pub shares: Option<Value>,
}

pub fn answer_rows(method: &'static str, answers: &BTreeMap<String, Answer>) -> Vec<AnswerRow> {
    answers
        .iter()
        .map(|(key, answer)| answer_row(key, method, answer))
        .collect()
}
