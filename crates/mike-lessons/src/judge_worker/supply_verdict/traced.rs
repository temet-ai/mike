use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::jev::{ACTED, CORRECTS, NO_AT, SITUATION, YES_AT, has_next_message};
use crate::lesson_situation::MET_AT;
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, SourceRef, Trace};
use crate::store::persistence::supplied_items::PendingVerdict;

pub const CONSUMER: &str = "supply_verdict";

fn item_key(item: &PendingVerdict) -> String {
    format!("supplied_item:{}", item.item_id)
}

fn read_from(item: &PendingVerdict) -> Vec<SourceRef> {
    let written_as = [("lesson", item.lesson_id), ("thread", item.thread_id)];
    let turns = std::iter::once(item.turn_id).chain(item.span.iter().map(|turn| turn.turn_id));
    let next = item.next_request_id.filter(|_| has_next_message(item));
    written_as
        .into_iter()
        .filter_map(|(kind, id)| Some((kind, id?)))
        .chain(turns.map(|turn| ("turn", turn)))
        .chain(next.map(|request| ("request", request)))
        .map(|(kind, id)| SourceRef {
            kind,
            id: id.to_string(),
            revision: None,
            happened_at: None,
            available_at: None,
        })
        .collect()
}

pub(super) fn subject(item: &PendingVerdict) -> DecisionSubject {
    let of_item = ItemTrace {
        session_id: Some(item.session_id),
        operator_turn_id: Some(item.turn_id),
        ..ItemTrace::of(item_key(item))
    };
    DecisionSubject {
        session_id: Some(item.session_id),
        operator_turn_id: Some(item.turn_id),
        trace: Trace {
            subject_key: Some(item_key(item)),
            items: [SITUATION, ACTED, CORRECTS]
                .into_iter()
                .map(|question| (question.to_owned(), of_item.clone()))
                .collect(),
            sources: read_from(item),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

pub fn stored_as(item_id: i64, attempt: Uuid) -> String {
    format!("supplied_item_verdict:{item_id}@{attempt}")
}

fn said(
    verdict: Option<&str>,
    question: &str,
    answers: &BTreeMap<String, Answer>,
) -> Option<Value> {
    verdict?;
    effective(question, answers).map(|answer| json!(answer))
}

pub(super) fn effects(
    item: &PendingVerdict,
    asked: &Asked,
    verdict: Option<&str>,
) -> Vec<ItemEffect> {
    let destination = verdict
        .and(asked.attempt_id)
        .map(|attempt| stored_as(item.item_id, attempt));
    asked
        .answers
        .keys()
        .map(|question| ItemEffect {
            effective: said(verdict, question, &asked.answers),
            destination: destination.clone(),
            ..ItemEffect::new(
                question.as_str(),
                CONSUMER,
                if verdict.is_some() {
                    "labelled"
                } else {
                    "none"
                },
            )
        })
        .collect()
}

pub fn effective(axis: &str, answers: &BTreeMap<String, Answer>) -> Option<bool> {
    let met = answers.get(SITUATION)?.noul()? >= MET_AT;
    if axis == SITUATION {
        return Some(met);
    }
    let said = answers
        .get(axis)
        .filter(|_| met && [ACTED, CORRECTS].contains(&axis))?
        .noul()?;
    if said >= YES_AT {
        Some(true)
    } else if said <= NO_AT {
        Some(false)
    } else {
        None
    }
}

pub(super) fn answers_shown_by(verdict: &str) -> BTreeMap<String, Answer> {
    let shown: &[(&str, f64)] = match verdict {
        "used" => &[(SITUATION, 1.0), (ACTED, 1.0)],
        "ignored" => &[(SITUATION, 1.0), (ACTED, 0.0)],
        "not_applicable" => &[(SITUATION, 0.0)],
        _ => &[],
    };
    shown
        .iter()
        .map(|(question, noul)| {
            let answer = Answer::Noul {
                noul: *noul,
                confidence: None,
            };
            ((*question).to_owned(), answer)
        })
        .collect()
}

pub(super) fn rule_named(decided_by: &str) -> Option<&'static str> {
    ["lesson_receipt", "card_thread_call", "recall_tag"]
        .into_iter()
        .find(|rule| *rule == decided_by)
}

#[cfg(test)]
#[path = "traced_tests.rs"]
mod tests;
