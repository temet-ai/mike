pub mod compose;
pub mod effects;
pub mod program_questions;
pub mod questions;
pub mod state;
mod unjudged;

#[cfg(test)]
mod receipt_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::analysis::exchange::{sources, turns_around, turns_before};
use crate::analysis::judge::cues::{Fact, with_numbers};
use crate::dossier::turn_receipts::EXTRACTOR;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect, NotAsked, Trace};
use crate::llm::decisions::{Answer, Question};
use crate::steerer::correction_classifier;
use crate::wire::genuine::PromptAuthor;
pub use compose::{
    ANSWERS, Axes, CORRECTED, Composed, FactAxis, READ_WITH, Seen, UNCERTAIN_BELOW, YES, acted_on,
    acted_on_together, axes_answered, compose, with_correction_from,
};
pub use questions::{Open, POINT, QUESTION_SET, Shape};
pub use state::{NextPrompt, Stop, TurnFacts};
pub use unjudged::{Unjudged, decide};

const ANSWERS_STAY_GOOD_FOR: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct JevVerdict {
    pub turn_id: i64,
    pub composed: Composed,
    pub asked: Asked,
    pub stop: Option<Asked>,
    pub by_receipts: Option<Uuid>,
    pub read_with: BTreeMap<String, Answer>,
    pub local: Option<LocalCorrection>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalCorrection {
    pub model: String,
    pub corrected: f64,
    pub composed: Composed,
}

impl JevVerdict {
    pub fn live(&self) -> &Composed {
        self.local
            .as_ref()
            .map_or(&self.composed, |local| &local.composed)
    }

    pub fn attempts(&self) -> Vec<Uuid> {
        let stop = self.stop.as_ref().and_then(|stop| stop.attempt_id);
        [self.asked.attempt_id, stop, self.by_receipts]
            .into_iter()
            .flatten()
            .collect()
    }

    pub fn cost_usd(&self) -> Option<f64> {
        [
            self.asked.cost_usd,
            self.stop.as_ref().and_then(|s| s.cost_usd),
        ]
        .into_iter()
        .flatten()
        .reduce(|a, b| a + b)
    }

    fn json(&self, threshold: f32) -> Value {
        let mut all = self.asked.composed(self.composed.json(threshold));
        if let Some(local) = &self.local {
            all["live"] = local.composed.json(threshold);
            all["live"]["corrected_by"] = Value::from(local.model.as_str());
        }
        if self.local.is_some() || !self.read_with.is_empty() {
            all[READ_WITH] = json!({
                ANSWERS: self.read_with,
                CORRECTED: self.local.as_ref().map(|local| local.corrected),
            });
        }
        all
    }
}

pub const OLDER_TURN: &str = "older_turn";
const NEW_FOR: chrono::Duration = chrono::Duration::days(1);

fn is_older(facts: &TurnFacts<'_>) -> bool {
    let closed_at = facts.stop.closed_at;
    closed_at.is_some_and(|at| at + NEW_FOR < Utc::now())
}

fn subject(facts: &TurnFacts<'_>, beside: Vec<i64>) -> DecisionSubject {
    DecisionSubject {
        session_id: facts.session_id,
        operator_turn_id: Some(facts.turn_id),
        trace: Trace {
            trigger: is_older(facts).then_some(OLDER_TURN),
            sources: sources(std::iter::once(facts.turn_id).chain(beside)),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn stop_subject(facts: &TurnFacts<'_>) -> DecisionSubject {
    subject(facts, turns_before(&facts.turn()))
}

fn reply_subject(facts: &TurnFacts<'_>) -> DecisionSubject {
    DecisionSubject {
        request_id: facts.stop.reply_request_id,
        ..subject(facts, turns_around(&facts.turn()))
    }
}

pub(crate) fn askable(facts: &TurnFacts<'_>) -> bool {
    facts.closing.final_answer().is_some() || facts.next_prompt().is_some()
}

pub fn seen<'a>(facts: &TurnFacts<'a>) -> Seen<'a> {
    Seen {
        receipts: facts.receipts(),
        is_answered: facts.closing.final_answer().is_some(),
    }
}

pub fn open(facts: &TurnFacts<'_>) -> Open {
    Open {
        shipped: facts.receipts().shipped.known().is_none(),
        checked: facts.receipts().checked.known().is_none(),
    }
}

pub fn stop_set(facts: &TurnFacts<'_>) -> &'static str {
    if facts.asked_by_a_program() {
        program_questions::PROGRAM_STOP_SET
    } else {
        questions::STOP_SET
    }
}

pub fn stop_questions(facts: &TurnFacts<'_>, open: Open) -> BTreeMap<String, Question> {
    if facts.asked_by_a_program() {
        program_questions::program_stop_questions(open)
    } else {
        questions::stop_questions(open)
    }
}

pub fn reply_set(next: &NextPrompt) -> &'static str {
    match next.by {
        PromptAuthor::Launcher => program_questions::PROGRAM_QUESTION_SET,
        _ => QUESTION_SET,
    }
}

pub fn reply_questions(next: &NextPrompt) -> BTreeMap<String, Question> {
    match next.by {
        PromptAuthor::Launcher => program_questions::program_reply_questions(),
        _ => questions::reply_questions(),
    }
}

fn thresholds(threshold: f32) -> Value {
    json!({
        "yes": YES,
        "fault_at": compose::FAULT_AT,
        "checked_at": compose::CHECKED_AT,
        "uncertain_below": UNCERTAIN_BELOW,
        "confidence_threshold": threshold,
    })
}

struct ReadBeside {
    classifier: Decider,
    asked: Asked,
    answer: Answer,
}

impl ReadBeside {
    async fn was_used(&self) {
        let corrects = self.asked.noul(correction_classifier::questions::CORRECTS);
        let finds_fault = corrects.is_some_and(|share| share >= compose::FAULT_AT);
        let effect = ItemEffect {
            effective: Some(json!(finds_fault)),
            ..ItemEffect::new(correction_classifier::questions::CORRECTS, POINT, "read")
        };
        self.classifier
            .mark_items(&self.asked, Value::Null, "sent", &[effect])
            .await;
    }
}

struct Call<'a> {
    decider: &'a Decider,
    facts: &'a TurnFacts<'a>,
    threshold: f32,
}

impl Call<'_> {
    async fn ask(
        &self,
        set: &'static str,
        state: Value,
        questions: BTreeMap<String, Question>,
    ) -> Asked {
        let mut about = if set == stop_set(self.facts) {
            stop_subject(self.facts)
        } else {
            reply_subject(self.facts)
        };
        about.trace.known_until = self.known_until(set);
        self.decider
            .ask(set, state, questions, about, thresholds(self.threshold))
            .await
    }

    fn known_until(&self, set: &str) -> Option<DateTime<Utc>> {
        let stop = &self.facts.stop;
        if set == stop_set(self.facts) {
            stop.closed_at
        } else {
            stop.replied_at.or(stop.closed_at)
        }
    }

    async fn stop(&self) -> (Asked, Option<Uuid>) {
        let set = stop_set(self.facts);
        let open = open(self.facts);
        let state = state::stop_state(self.facts, self.facts.receipts());
        let questions = stop_questions(self.facts, open);
        let about = stop_subject(self.facts);
        let by_receipts = self.settled_by_receipts(set, &state).await;
        let kept = self
            .decider
            .reuse(set, &state, &questions, &about, ANSWERS_STAY_GOOD_FOR)
            .await;
        if let Some(asked) = kept {
            return (asked, by_receipts);
        }
        let numbered = with_numbers(state, &open.facts());
        (self.ask(set, numbered, questions).await, by_receipts)
    }

    async fn settled_by_receipts(&self, set: &'static str, state: &Value) -> Option<Uuid> {
        let receipts = self.facts.receipts();
        let settled = [
            (Fact::Shipment, receipts.shipped.known()),
            (Fact::Check, receipts.checked.known()),
        ];
        let answers: BTreeMap<String, Answer> = settled
            .into_iter()
            .filter_map(|(fact, happened)| {
                let answer = Answer::Noul {
                    noul: f64::from(u8::from(happened?)),
                    confidence: None,
                };
                Some((fact.question().to_owned(), answer))
            })
            .collect();
        if answers.is_empty() {
            return None;
        }
        let mut questions = questions::fact_questions();
        questions.retain(|key, _| answers.contains_key(key));
        let by = ByRule {
            rule: EXTRACTOR,
            answers,
        };
        let asked =
            self.decider
                .settled_by_rule(set, state, &questions, &stop_subject(self.facts), by);
        let effects: Vec<ItemEffect> = settled
            .into_iter()
            .filter_map(|(fact, happened)| {
                let turn = self.facts.turn_id;
                Some(effects::settled_by_receipt(
                    fact.question(),
                    happened?,
                    turn,
                ))
            })
            .collect();
        self.decider
            .mark_items(&asked, asked.composed(receipts.json()), "sent", &effects)
            .await;
        asked.attempt_id
    }

    async fn reply(&self, next: &NextPrompt) -> (Asked, BTreeMap<String, Answer>) {
        let state = state::reply_state(self.facts, next);
        let mut questions = reply_questions(next);
        let fault = self.read_from_the_classifier(&state).await;
        let elsewhere: BTreeMap<String, Answer> = fault
            .iter()
            .map(|fault| (questions::FINDS_FAULT.to_owned(), fault.answer.clone()))
            .collect();
        questions.retain(|key, _| !elsewhere.contains_key(key));
        let mut asked = self.ask(reply_set(next), state, questions).await;
        if let Some(fault) = fault.filter(|_| !asked.failed()) {
            fault.was_used().await;
            asked.answers.extend(elsewhere.clone());
        }
        (asked, elsewhere)
    }

    async fn read_from_the_classifier(&self, state: &Value) -> Option<ReadBeside> {
        let classifier = self.decider.beside(correction_classifier::POINT)?;
        let asked = classifier
            .reuse(
                correction_classifier::QUESTION_SET,
                state,
                &correction_classifier::questions::questions(),
                &reply_subject(self.facts),
                ANSWERS_STAY_GOOD_FOR,
            )
            .await?;
        let answer = asked
            .answers
            .get(correction_classifier::questions::CORRECTS)?
            .clone();
        Some(ReadBeside {
            classifier,
            asked,
            answer,
        })
    }

    async fn none(&self, asked: &Asked, composed: Option<&Composed>) {
        let score = composed.map_or(0.0, |c| c.confidence);
        self.decider
            .mark(asked, asked.composed(json!({ "score": score })), "none")
            .await;
    }

    fn nothing_to_say_about_the_stop(&self) {
        self.decider.not_asked(
            stop_set(self.facts),
            &state::stop_state(self.facts, self.facts.receipts()),
            &stop_subject(self.facts),
            NotAsked::EvidenceMissing("the turn has no final answer"),
        );
    }

    async fn two_axis(&self) -> Result<JevVerdict, Unjudged> {
        let (stop, by_receipts) = if self.facts.closing.final_answer().is_some() {
            let (asked, by_receipts) = self.stop().await;
            (Some(asked), by_receipts)
        } else {
            self.nothing_to_say_about_the_stop();
            (None, None)
        };
        if let Some(stop) = stop.as_ref().filter(|stop| stop.failed()) {
            self.none(stop, None).await;
            return Err(Unjudged::after(stop));
        }
        let mut read_with = BTreeMap::new();
        let verdict = match self.facts.next_prompt() {
            None => {
                let stop = stop.ok_or(Unjudged::NoAnswer)?;
                self.settled(stop, None, Shape::TwoAxis { has_next: false })
                    .await
            }
            Some(next) => {
                let (reply, elsewhere) = self.reply(&next).await;
                read_with = elsewhere;
                self.settled(reply, stop, Shape::TwoAxis { has_next: true })
                    .await
            }
        };
        verdict.map(|verdict| JevVerdict {
            by_receipts,
            read_with,
            ..verdict
        })
    }

    async fn settled(
        &self,
        asked: Asked,
        stop: Option<Asked>,
        shape: Shape,
    ) -> Result<JevVerdict, Unjudged> {
        let together = merged(&asked, stop.as_ref());
        match compose(&together, shape, &seen(self.facts)) {
            Some(composed) if self.decider.applies() => Ok(JevVerdict {
                turn_id: self.facts.turn_id,
                composed,
                asked: together,
                stop,
                by_receipts: None,
                read_with: BTreeMap::new(),
                local: None,
            }),
            other => {
                self.none(&asked, other.as_ref()).await;
                if let Some(stop) = &stop {
                    self.none(stop, other.as_ref()).await;
                }
                Err(Unjudged::after(&asked))
            }
        }
    }

    async fn legacy(&self) -> Result<JevVerdict, Unjudged> {
        let asked = self
            .ask(
                questions::LEGACY_SET,
                state::legacy_state(self.facts),
                questions::legacy_questions(),
            )
            .await;
        self.settled(asked, None, Shape::Legacy).await
    }
}

fn merged(asked: &Asked, stop: Option<&Asked>) -> Asked {
    let mut together = asked.clone();
    if let Some(stop) = stop.filter(|_| !asked.failed()) {
        together.expected += stop.expected;
        together.answers.extend(
            stop.answers
                .iter()
                .map(|(key, answer)| (key.clone(), answer.clone())),
        );
    }
    together
}

pub async fn try_decide(
    decider: &Decider,
    facts: &TurnFacts<'_>,
    shape: Shape,
    threshold: f32,
) -> Result<JevVerdict, Unjudged> {
    if !askable(facts) {
        decider.not_asked(
            stop_set(facts),
            &state::stop_state(facts, facts.receipts()),
            &stop_subject(facts),
            NotAsked::EvidenceMissing("the turn has no final answer and nobody replied to it"),
        );
        return Err(Unjudged::NoAnswer);
    }
    let call = Call {
        decider,
        facts,
        threshold,
    };
    match shape {
        Shape::Legacy => call.legacy().await,
        Shape::TwoAxis { .. } => call.two_axis().await,
    }
}

fn stop_json(verdict: &JevVerdict, stop: &Asked) -> Value {
    let composed = &verdict.composed;
    stop.composed(json!({
        "score": composed.axes.delivery_confidence,
        "delivery": composed.delivery.code(),
        "evidence_quality": composed.evidence.as_db_code(),
        "axes": composed.json(0.0)["axes"],
    }))
}

pub async fn mark_stored(decider: &Decider, verdict: &JevVerdict, threshold: f32) {
    let live = verdict.live();
    let mut own = verdict.asked.clone();
    if let Some(stop) = &verdict.stop {
        own.answers.retain(|key, _| !stop.answers.contains_key(key));
        let effects = effects::of(live, stop, verdict.turn_id);
        decider
            .mark_items(stop, stop_json(verdict, stop), "sent", &effects)
            .await;
    }
    let mut effects = effects::of(live, &own, verdict.turn_id);
    if verdict.local.is_some() {
        effects = effects::decided_by_another_model(effects);
    }
    decider
        .mark_items(&verdict.asked, verdict.json(threshold), "sent", &effects)
        .await;
}
