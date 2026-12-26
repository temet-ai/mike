use std::collections::BTreeMap;

use serde_json::Value;

use super::case::Inputs;
use super::example::axis_of;
use super::features::features_of;
use super::model::{Chances, Kind, Model, Told};
use super::served::{CALL_NOT_WHOLE, Served, served};
use crate::llm::decisions::{Answer, Question};

#[derive(Debug, Clone, PartialEq)]
pub struct Learned {
    pub answer: Answer,
    pub text: String,
    pub confidence: f64,
    pub decides: bool,
    pub set_aside_by: Option<&'static str>,
    pub chances: Chances,
    pub artifact_id: i64,
    pub digest: String,
}

fn told(point: &str, variant: &str, axis: &str, features: &Value) -> Option<(Told, bool)> {
    let served = served(point, variant, axis)?;
    let told = served.model.tell(&Inputs::of(features)?)?;
    let decides = served.set_aside_by(&told).is_none();
    Some((told, decides))
}

#[cfg(test)]
pub(super) fn predict(
    point: &str,
    variant: &str,
    axis: &str,
    features: &Value,
) -> Option<(String, f64)> {
    let (told, decides) = told(point, variant, axis, features)?;
    decides.then_some((told.answer, told.confidence))
}

pub fn chances(point: &str, variant: &str, axis: &str, features: &Value) -> Option<Chances> {
    told(point, variant, axis, features).map(|(told, _)| told.chances)
}

pub fn fits_the_question(model: &Model, question: &Question, told: &Told) -> bool {
    match (question, model.kind) {
        (Question::Noul { .. }, Kind::YesNo) => true,
        (Question::Choice { criteria, .. }, Kind::Ranked) => {
            criteria.keys().eq(told.chances.keys())
        }
        (Question::Choice { criteria, .. }, Kind::Fixed) => told
            .chances
            .keys()
            .all(|answer| criteria.contains_key(answer)),
        (Question::Score { .. }, Kind::Fixed) => told
            .chances
            .keys()
            .all(|answer| answer.parse::<f64>().is_ok()),
        _ => false,
    }
}

pub fn as_answer(question: &Question, told: &Told) -> Answer {
    let confidence = Some(told.confidence);
    match question {
        Question::Noul { .. } => Answer::Noul {
            noul: told.chances.get("true").copied().unwrap_or(0.0),
            confidence,
        },
        Question::Choice { .. } => Answer::Choice {
            choice: told.answer.clone(),
            probabilities: with_the_unseen(question, told),
            confidence,
        },
        Question::Score { .. } => Answer::Score {
            score: told
                .chances
                .iter()
                .filter_map(|(answer, chance)| Some(answer.parse::<f64>().ok()? * chance))
                .sum(),
            probabilities: told.chances.clone(),
            confidence,
        },
    }
}

fn with_the_unseen(question: &Question, told: &Told) -> Chances {
    let mut chances = told.chances.clone();
    if let Question::Choice { criteria, .. } = question {
        for option in criteria.keys() {
            chances.entry(option.clone()).or_insert(0.0);
        }
    }
    chances
}

fn learned(served: &Served, key: &str, question: &Question, state: &Value) -> Option<Learned> {
    let told = served.model.tell(&Inputs::of(&features_of(key, state))?)?;
    let set_aside_by = served.set_aside_by(&told);
    fits_the_question(&served.model, question, &told).then(|| Learned {
        answer: as_answer(question, &told),
        text: told.answer.clone(),
        confidence: told.confidence,
        decides: set_aside_by.is_none(),
        set_aside_by,
        chances: told.chances,
        artifact_id: served.artifact_id,
        digest: served.digest.clone(),
    })
}

pub fn answer(
    point: &str,
    variant: &str,
    state: &Value,
    questions: &BTreeMap<String, Question>,
) -> BTreeMap<String, Learned> {
    with_candidate(point, variant, state, questions, None)
}

pub(crate) fn with_candidate(
    point: &str,
    variant: &str,
    state: &Value,
    questions: &BTreeMap<String, Question>,
    candidate: Option<&std::sync::Arc<Served>>,
) -> BTreeMap<String, Learned> {
    let mut needs_the_whole_call = false;
    let mut answers: BTreeMap<String, Learned> = questions
        .iter()
        .filter_map(|(key, question)| {
            let axis = axis_of(key);
            let active = served(point, variant, &axis);
            let served = candidate
                .filter(|fit| fit.axis == axis && fit.point == point && fit.variant == variant)
                .cloned()
                .or(active)?;
            needs_the_whole_call |= served.whole_call;
            Some((key.clone(), learned(&served, key, question, state)?))
        })
        .collect();
    let is_whole = answers.len() == questions.len() && answers.values().all(|one| one.decides);
    if needs_the_whole_call && !is_whole {
        for one in answers.values_mut() {
            one.decides = false;
            one.set_aside_by = one.set_aside_by.or(Some(CALL_NOT_WHOLE));
        }
    }
    answers
}

pub fn answers_all<'a>(
    point: &str,
    variant: &str,
    mut calls: impl Iterator<Item = (&'a Value, &'a BTreeMap<String, Question>)>,
) -> bool {
    calls.all(|(state, questions)| {
        let answers = answer(point, variant, state, questions);
        answers.len() == questions.len() && answers.values().all(|one| one.decides)
    })
}
